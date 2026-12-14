//! Minimal `libobjc.A.dylib` runtime shim with real selector dispatch for core macOS bootstrap classes.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};

use crate::{cf, menubar};

#[repr(C)]
pub struct ObjcClass {
    pub isa: *const ObjcClass,
    pub superclass: *const ObjcClass,
    pub cache: *const c_void,
    pub vtable: *const c_void,
    /// Mirrors `MachOObjcClass::data` (`class_data_bits_t`) at offset 32.
    /// Kept 0 (low 2 bits == 0) so real `libswiftCore.dylib` recognizes built-in
    /// classes as pure Objective-C classes rather than Swift classes.
    pub data: usize,
    pub name: *const c_char,
}

unsafe impl Sync for ObjcClass {}
unsafe impl Send for ObjcClass {}

pub(crate) const OBJC_CLASS_MAGIC: usize = 0x4d41_4352_4f43_4c53; // "MACROCLS"

#[unsafe(no_mangle)]
pub static OBJC_EMPTY_CACHE: [usize; 2] = [0, 0];

macro_rules! define_objc_class {
    ($cls:ident, $meta:ident, $name:literal) => {
        define_objc_class!(
            $cls,
            $meta,
            $name,
            OBJC_CLASS_NSOBJECT,
            OBJC_METACLASS_NSOBJECT
        );
    };
    ($cls:ident, $meta:ident, $name:literal, $super_cls:path, $super_meta:path) => {
        pub static $meta: ObjcClass = ObjcClass {
            isa: &raw const OBJC_METACLASS_NSOBJECT,
            superclass: &raw const $super_meta,
            cache: (&raw const OBJC_EMPTY_CACHE) as *const c_void,
            vtable: OBJC_CLASS_MAGIC as *const c_void,
            data: 0,
            name: $name.as_ptr(),
        };
        pub static $cls: ObjcClass = ObjcClass {
            isa: &raw const $meta,
            superclass: &raw const $super_cls,
            cache: (&raw const OBJC_EMPTY_CACHE) as *const c_void,
            vtable: OBJC_CLASS_MAGIC as *const c_void,
            data: 0,
            name: $name.as_ptr(),
        };
    };
}

#[unsafe(no_mangle)]
pub static OBJC_METACLASS_NSOBJECT: ObjcClass = ObjcClass {
    isa: &raw const OBJC_METACLASS_NSOBJECT,
    superclass: &raw const OBJC_CLASS_NSOBJECT,
    cache: (&raw const OBJC_EMPTY_CACHE) as *const c_void,
    vtable: OBJC_CLASS_MAGIC as *const c_void,
    data: 0,
    name: c"NSObject".as_ptr(),
};

#[unsafe(no_mangle)]
pub static OBJC_CLASS_NSOBJECT: ObjcClass = ObjcClass {
    isa: &raw const OBJC_METACLASS_NSOBJECT,
    superclass: core::ptr::null(),
    cache: (&raw const OBJC_EMPTY_CACHE) as *const c_void,
    vtable: OBJC_CLASS_MAGIC as *const c_void,
    data: 0,
    name: c"NSObject".as_ptr(),
};

define_objc_class!(OBJC_CLASS_NSPROCESSINFO, OBJC_META_NSPROCESSINFO, c"NSProcessInfo");
define_objc_class!(OBJC_CLASS_NSBUNDLE, OBJC_META_NSBUNDLE, c"NSBundle");
define_objc_class!(OBJC_CLASS_NSSTRING, OBJC_META_NSSTRING, c"NSString");
define_objc_class!(OBJC_CLASS_NSAUTORELEASEPOOL, OBJC_META_NSAUTORELEASEPOOL, c"NSAutoreleasePool");
define_objc_class!(OBJC_CLASS_NSNOTIFICATION, OBJC_META_NSNOTIFICATION, c"NSNotification");
define_objc_class!(OBJC_CLASS_NSNOTIFICATIONCENTER, OBJC_META_NSNOTIFICATIONCENTER, c"NSNotificationCenter");
define_objc_class!(OBJC_CLASS_NSLOCALE, OBJC_META_NSLOCALE, c"NSLocale");
define_objc_class!(OBJC_CLASS_NSUSERDEFAULTS, OBJC_META_NSUSERDEFAULTS, c"NSUserDefaults");
define_objc_class!(OBJC_CLASS_NSFILEMANAGER, OBJC_META_NSFILEMANAGER, c"NSFileManager");
define_objc_class!(OBJC_CLASS_NSTHREAD, OBJC_META_NSTHREAD, c"NSThread");
define_objc_class!(OBJC_CLASS_NSRUNLOOP, OBJC_META_NSRUNLOOP, c"NSRunLoop");
define_objc_class!(OBJC_CLASS_NSAPPLICATION, OBJC_META_NSAPPLICATION, c"NSApplication");
define_objc_class!(OBJC_CLASS_NSSCREEN, OBJC_META_NSSCREEN, c"NSScreen");
define_objc_class!(OBJC_CLASS_NSWINDOW, OBJC_META_NSWINDOW, c"NSWindow");
pub static OBJC_META_NSPANEL: ObjcClass = ObjcClass {
    isa: &raw const OBJC_METACLASS_NSOBJECT,
    superclass: &raw const OBJC_META_NSWINDOW,
    cache: (&raw const OBJC_EMPTY_CACHE) as *const c_void,
    vtable: OBJC_CLASS_MAGIC as *const c_void,
    data: 0,
    name: c"NSPanel".as_ptr(),
};
pub static OBJC_CLASS_NSPANEL: ObjcClass = ObjcClass {
    isa: &raw const OBJC_META_NSPANEL,
    superclass: &raw const OBJC_CLASS_NSWINDOW,
    cache: (&raw const OBJC_EMPTY_CACHE) as *const c_void,
    vtable: OBJC_CLASS_MAGIC as *const c_void,
    data: 0,
    name: c"NSPanel".as_ptr(),
};
define_objc_class!(OBJC_CLASS_NSVIEW, OBJC_META_NSVIEW, c"NSView");
define_objc_class!(OBJC_CLASS_NSMENU, OBJC_META_NSMENU, c"NSMenu");
define_objc_class!(OBJC_CLASS_NSMENUITEM, OBJC_META_NSMENUITEM, c"NSMenuItem");
define_objc_class!(OBJC_CLASS_NSCOLOR, OBJC_META_NSCOLOR, c"NSColor");
define_objc_class!(OBJC_CLASS_NSFONT, OBJC_META_NSFONT, c"NSFont");
define_objc_class!(OBJC_CLASS_NSIMAGE, OBJC_META_NSIMAGE, c"NSImage");
define_objc_class!(OBJC_CLASS_NSAPPEARANCE, OBJC_META_NSAPPEARANCE, c"NSAppearance");
define_objc_class!(OBJC_CLASS_NSCURSOR, OBJC_META_NSCURSOR, c"NSCursor");
define_objc_class!(OBJC_CLASS_NSWORKSPACE, OBJC_META_NSWORKSPACE, c"NSWorkspace");
define_objc_class!(OBJC_CLASS_NSPASTEBOARD, OBJC_META_NSPASTEBOARD, c"NSPasteboard");
define_objc_class!(OBJC_CLASS_NSEVENT, OBJC_META_NSEVENT, c"NSEvent");
define_objc_class!(OBJC_CLASS_CALAYER, OBJC_META_CALAYER, c"CALayer");
define_objc_class!(OBJC_CLASS_CACONTEXT, OBJC_META_CACONTEXT, c"CAContext");
define_objc_class!(OBJC_CLASS_CAEDRMETADATA, OBJC_META_CAEDRMETADATA, c"CAEDRMetadata");
define_objc_class!(OBJC_CLASS_CALAYERHOST, OBJC_META_CALAYERHOST, c"CALayerHost");
define_objc_class!(OBJC_CLASS_CAOPENGLLAYER, OBJC_META_CAOPENGLLAYER, c"CAOpenGLLayer");
define_objc_class!(OBJC_CLASS_CATRANSACTION, OBJC_META_CATRANSACTION, c"CATransaction");
define_objc_class!(OBJC_CLASS_CATRANSFORMLAYER, OBJC_META_CATRANSFORMLAYER, c"CATransformLayer");
define_objc_class!(OBJC_CLASS_CAMETALLAYER, OBJC_META_CAMETALLAYER, c"CAMetalLayer");
define_objc_class!(OBJC_CLASS_CASHAPELAYER, OBJC_META_CASHAPELAYER, c"CAShapeLayer");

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
define_objc_class!(OBJC_CLASS_NSCOLORSPACE, OBJC_META_NSCOLORSPACE, c"NSColorSpace");
define_objc_class!(OBJC_CLASS_NSDATE, OBJC_META_NSDATE, c"NSDate");
define_objc_class!(OBJC_CLASS_NSRUNNINGAPPLICATION, OBJC_META_NSRUNNINGAPPLICATION, c"NSRunningApplication");
define_objc_class!(OBJC_CLASS_NSTRACKINGAREA, OBJC_META_NSTRACKINGAREA, c"NSTrackingArea");
define_objc_class!(OBJC_CLASS_NSNULL, OBJC_META_NSNULL, c"NSNull");
define_objc_class!(OBJC_CLASS_NSARRAY, OBJC_META_NSARRAY, c"NSArray");
define_objc_class!(OBJC_CLASS_NSMUTABLEARRAY, OBJC_META_NSMUTABLEARRAY, c"NSMutableArray");
define_objc_class!(OBJC_CLASS_NSDICTIONARY, OBJC_META_NSDICTIONARY, c"NSDictionary");
define_objc_class!(OBJC_CLASS_NSNUMBER, OBJC_META_NSNUMBER, c"NSNumber");
define_objc_class!(OBJC_CLASS_NSCONSTANTINTNUM, OBJC_META_NSCONSTANTINTNUM, c"NSConstantIntegerNumber");
define_objc_class!(OBJC_CLASS_NSVALUE, OBJC_META_NSVALUE, c"NSValue");
define_objc_class!(OBJC_CLASS_NSURL, OBJC_META_NSURL, c"NSURL");
define_objc_class!(OBJC_CLASS_NSMUTABLESTRING, OBJC_META_NSMUTABLESTRING, c"NSMutableString");
define_objc_class!(OBJC_CLASS_NSATTRIBUTEDSTRING, OBJC_META_NSATTRIBUTEDSTRING, c"NSAttributedString");
define_objc_class!(OBJC_CLASS_NSALERT, OBJC_META_NSALERT, c"NSAlert");
define_objc_class!(OBJC_CLASS_NSAPPLEEVENTMANAGER, OBJC_META_NSAPPLEEVENTMANAGER, c"NSAppleEventManager");
define_objc_class!(
    OBJC_CLASS_NSBUTTON,
    OBJC_META_NSBUTTON,
    c"NSButton",
    crate::objc_extra::OBJC_CLASS_NSCONTROL,
    crate::objc_extra::OBJC_META_NSCONTROL
);
define_objc_class!(OBJC_CLASS_NSCOLORPANEL, OBJC_META_NSCOLORPANEL, c"NSColorPanel");
define_objc_class!(OBJC_CLASS_NSCOLORSAMPLER, OBJC_META_NSCOLORSAMPLER, c"NSColorSampler");
define_objc_class!(OBJC_CLASS_NSDRAGGINGITEM, OBJC_META_NSDRAGGINGITEM, c"NSDraggingItem");
define_objc_class!(OBJC_CLASS_NSDRAGGINGSESSION, OBJC_META_NSDRAGGINGSESSION, c"NSDraggingSession");
define_objc_class!(OBJC_CLASS_NSFONTMANAGER, OBJC_META_NSFONTMANAGER, c"NSFontManager");
define_objc_class!(OBJC_CLASS_NSFONTPANEL, OBJC_META_NSFONTPANEL, c"NSFontPanel");
define_objc_class!(OBJC_CLASS_NSMUTABLESET, OBJC_META_NSMUTABLESET, c"NSMutableSet");
define_objc_class!(OBJC_CLASS_NSOPENGLCONTEXT, OBJC_META_NSOPENGLCONTEXT, c"NSOpenGLContext");
define_objc_class!(OBJC_CLASS_NSOPENGLPIXELFORMAT, OBJC_META_NSOPENGLPIXELFORMAT, c"NSOpenGLPixelFormat");
define_objc_class!(
    OBJC_CLASS_NSOPENPANEL,
    OBJC_META_NSOPENPANEL,
    c"NSOpenPanel",
    OBJC_CLASS_NSSAVEPANEL,
    OBJC_META_NSSAVEPANEL
);
define_objc_class!(
    OBJC_CLASS_NSPOPUPBUTTON,
    OBJC_META_NSPOPUPBUTTON,
    c"NSPopUpButton",
    crate::objc_extra::OBJC_CLASS_NSCONTROL,
    crate::objc_extra::OBJC_META_NSCONTROL
);
define_objc_class!(
    OBJC_CLASS_NSPOPUPBUTTONCELL,
    OBJC_META_NSPOPUPBUTTONCELL,
    c"NSPopUpButtonCell",
    crate::objc_extra::OBJC_CLASS_NSBUTTONCELL,
    crate::objc_extra::OBJC_META_NSBUTTONCELL
);
define_objc_class!(
    OBJC_CLASS_NSSAVEPANEL,
    OBJC_META_NSSAVEPANEL,
    c"NSSavePanel",
    OBJC_CLASS_NSPANEL,
    OBJC_META_NSPANEL
);
define_objc_class!(OBJC_CLASS_NSSTATUSBAR, OBJC_META_NSSTATUSBAR, c"NSStatusBar");
define_objc_class!(
    OBJC_CLASS_NSTEXTFIELD,
    OBJC_META_NSTEXTFIELD,
    c"NSTextField",
    crate::objc_extra::OBJC_CLASS_NSCONTROL,
    crate::objc_extra::OBJC_META_NSCONTROL
);
define_objc_class!(OBJC_CLASS_NSTEXTINPUTCONTEXT, OBJC_META_NSTEXTINPUTCONTEXT, c"NSTextInputContext");
define_objc_class!(OBJC_CLASS_NSTEXTVIEW, OBJC_META_NSTEXTVIEW, c"NSTextView");
define_objc_class!(OBJC_CLASS_NSUSERNOTIFICATION, OBJC_META_NSUSERNOTIFICATION, c"NSUserNotification");
define_objc_class!(OBJC_CLASS_NSUSERNOTIFICATIONCENTER, OBJC_META_NSUSERNOTIFICATIONCENTER, c"NSUserNotificationCenter");
define_objc_class!(OBJC_CLASS_NSBITMAPIMAGEREP, OBJC_META_NSBITMAPIMAGEREP, c"NSBitmapImageRep");
define_objc_class!(OBJC_CLASS_NSGRAPHICSCONTEXT, OBJC_META_NSGRAPHICSCONTEXT, c"NSGraphicsContext");
pub static OBJC_META_NSCONSTANTARRAY: ObjcClass = ObjcClass {
    isa: &raw const OBJC_METACLASS_NSOBJECT,
    superclass: &raw const OBJC_META_NSARRAY,
    cache: (&raw const OBJC_EMPTY_CACHE) as *const c_void,
    vtable: OBJC_CLASS_MAGIC as *const c_void,
    data: 0,
    name: c"NSConstantArray".as_ptr(),
};
pub static OBJC_CLASS_NSCONSTANTARRAY: ObjcClass = ObjcClass {
    isa: &raw const OBJC_META_NSCONSTANTARRAY,
    superclass: &raw const OBJC_CLASS_NSARRAY,
    cache: (&raw const OBJC_EMPTY_CACHE) as *const c_void,
    vtable: OBJC_CLASS_MAGIC as *const c_void,
    data: 0,
    name: c"NSConstantArray".as_ptr(),
};
define_objc_class!(OBJC_CLASS_NSDATA, OBJC_META_NSDATA, c"NSData");
define_objc_class!(OBJC_CLASS_NSTIMEZONE, OBJC_META_NSTIMEZONE, c"NSTimeZone");
define_objc_class!(OBJC_CLASS_NSHOST, OBJC_META_NSHOST, c"NSHost");
define_objc_class!(OBJC_CLASS_NSUUID, OBJC_META_NSUUID, c"NSUUID");
define_objc_class!(OBJC_CLASS_MTLCAPTUREMANAGER, OBJC_META_MTLCAPTUREMANAGER, c"MTLCaptureManager");
define_objc_class!(OBJC_CLASS_MTLCOMPILEOPTIONS, OBJC_META_MTLCOMPILEOPTIONS, c"MTLCompileOptions");
define_objc_class!(OBJC_CLASS_MTLCOMPUTEPIPELINEDESCRIPTOR, OBJC_META_MTLCOMPUTEPIPELINEDESCRIPTOR, c"MTLComputePipelineDescriptor");
define_objc_class!(OBJC_CLASS_MTLDEPTHSTENCILDESCRIPTOR, OBJC_META_MTLDEPTHSTENCILDESCRIPTOR, c"MTLDepthStencilDescriptor");
define_objc_class!(OBJC_CLASS_MTLRENDERPASSDESCRIPTOR, OBJC_META_MTLRENDERPASSDESCRIPTOR, c"MTLRenderPassDescriptor");
define_objc_class!(OBJC_CLASS_MTLRENDERPIPELINEDESCRIPTOR, OBJC_META_MTLRENDERPIPELINEDESCRIPTOR, c"MTLRenderPipelineDescriptor");
define_objc_class!(OBJC_CLASS_MTLSAMPLERDESCRIPTOR, OBJC_META_MTLSAMPLERDESCRIPTOR, c"MTLSamplerDescriptor");
define_objc_class!(OBJC_CLASS_MTLSTAGEINPUTOUTPUTDESCRIPTOR, OBJC_META_MTLSTAGEINPUTOUTPUTDESCRIPTOR, c"MTLStageInputOutputDescriptor");
define_objc_class!(OBJC_CLASS_MTLSTENCILDESCRIPTOR, OBJC_META_MTLSTENCILDESCRIPTOR, c"MTLStencilDescriptor");
define_objc_class!(OBJC_CLASS_MTLTEXTUREDESCRIPTOR, OBJC_META_MTLTEXTUREDESCRIPTOR, c"MTLTextureDescriptor");
define_objc_class!(OBJC_CLASS_MTLVERTEXDESCRIPTOR, OBJC_META_MTLVERTEXDESCRIPTOR, c"MTLVertexDescriptor");

static NS_FONT_WEIGHT_ULTRA_LIGHT: f64 = -0.8;
static NS_FONT_WEIGHT_THIN: f64 = -0.6;
static NS_FONT_WEIGHT_LIGHT: f64 = -0.4;
static NS_FONT_WEIGHT_REGULAR: f64 = 0.0;
static NS_FONT_WEIGHT_MEDIUM: f64 = 0.23;
static NS_FONT_WEIGHT_SEMIBOLD: f64 = 0.3;
static NS_FONT_WEIGHT_BOLD: f64 = 0.4;
static NS_FONT_WEIGHT_HEAVY: f64 = 0.56;
static NS_FONT_WEIGHT_BLACK: f64 = 0.62;

static NSAPP_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSAPPLICATION,
};
static NSSCREEN_MAIN_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSSCREEN,
};
static NSCURSOR_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSCURSOR,
};
static NSFONTMANAGER_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSFONTMANAGER,
};

#[inline]
fn ensure_nsfont_class() {
    darwin_gui::coretext::set_nsfont_class((&raw const OBJC_CLASS_NSFONT) as *const c_void);
}

extern "C" fn objc_nsfont_system(_self_obj: *mut c_void, _sel: *const c_char, size: f64) -> *mut c_void {
    ensure_nsfont_class();
    let sz = if size > 0.0 && size.is_finite() { size } else { 13.0 };
    darwin_gui::coretext::create_nsfont("Adwaita Sans", sz, false, false)
}

extern "C" fn objc_nsfont_system_weight(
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

extern "C" fn objc_nsfont_bold_system(
    _self_obj: *mut c_void,
    _sel: *const c_char,
    size: f64,
) -> *mut c_void {
    ensure_nsfont_class();
    let sz = if size > 0.0 && size.is_finite() { size } else { 13.0 };
    darwin_gui::coretext::create_nsfont("Adwaita Sans", sz, true, false)
}

extern "C" fn objc_nsfont_mono(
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

extern "C" fn objc_nsfont_mono_simple(
    _self_obj: *mut c_void,
    _sel: *const c_char,
    size: f64,
) -> *mut c_void {
    ensure_nsfont_class();
    let sz = if size > 0.0 && size.is_finite() { size } else { 13.0 };
    darwin_gui::coretext::create_nsfont("Liberation Mono", sz, false, false)
}

extern "C" fn objc_nsfont_with_name_size(
    _self_obj: *mut c_void,
    _sel: *const c_char,
    name: *const c_void,
    size: f64,
) -> *mut c_void {
    ensure_nsfont_class();
    darwin_gui::coretext::ct_font_create_with_name(name, size, core::ptr::null())
}

extern "C" fn objc_nsfont_with_desc_size(
    _self_obj: *mut c_void,
    _sel: *const c_char,
    desc: *const c_void,
    size: f64,
) -> *mut c_void {
    ensure_nsfont_class();
    darwin_gui::coretext::ct_font_create_with_font_descriptor(desc, size, core::ptr::null())
}

extern "C" fn objc_nsfont_copy_with_size(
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

extern "C" fn objc_nsfont_system_size(_self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    13.0
}

extern "C" fn objc_nsfont_small_size(_self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    11.0
}

extern "C" fn objc_nsfont_label_size(_self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    10.0
}

extern "C" fn objc_nsfont_point_size(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    darwin_gui::coretext::ct_font_get_size(self_obj)
}

extern "C" fn objc_nsfont_ascender(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    darwin_gui::coretext::ct_font_get_ascent(self_obj)
}

extern "C" fn objc_nsfont_descender(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    -darwin_gui::coretext::ct_font_get_descent(self_obj)
}

extern "C" fn objc_nsfont_leading(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    darwin_gui::coretext::ct_font_get_leading(self_obj)
}

extern "C" fn objc_nsfont_cap_height(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    darwin_gui::coretext::ct_font_get_cap_height(self_obj)
}

extern "C" fn objc_nsfont_x_height(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    darwin_gui::coretext::ct_font_get_x_height(self_obj)
}

extern "C" fn objc_nsfont_underline_pos(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    darwin_gui::coretext::ct_font_get_underline_pos(self_obj)
}

extern "C" fn objc_nsfont_underline_thick(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    darwin_gui::coretext::ct_font_get_underline_thick(self_obj)
}

extern "C" fn objc_nsfont_italic_angle(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    darwin_gui::coretext::ct_font_get_slant_angle(self_obj)
}

#[unsafe(no_mangle)]
pub static mut DARWIN_NSAPP: *mut c_void = core::ptr::null_mut();

/// The live `NSApp` object: the guest `NSPrincipalClass` instance once `+sharedApplication` ran on a
/// guest `NSApplication` subclass (e.g. `@interface QLab : NSApplication`), otherwise the built-in
/// `NSApplication` singleton.
pub(crate) fn nsapp_ptr() -> *mut c_void {
    let p = unsafe { *(&raw const DARWIN_NSAPP) };
    if p.is_null() {
        (&raw const NSAPP_SINGLETON) as *mut c_void
    } else {
        p
    }
}

#[inline]
pub(crate) fn is_nsapp(obj: *const c_void) -> bool {
    !obj.is_null()
        && (obj == nsapp_ptr() as *const c_void
            || obj == (&raw const NSAPP_SINGLETON) as *const c_void)
}

#[unsafe(no_mangle)]
pub static NS_CONCRETE_GLOBAL_BLOCK: [usize; 8] = [0; 8];
#[unsafe(no_mangle)]
pub static NS_CONCRETE_STACK_BLOCK: [usize; 8] = [0; 8];

#[repr(C)]
struct SingletonInstance {
    isa: *const ObjcClass,
}
unsafe impl Sync for SingletonInstance {}

static NSPROCESSINFO_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSPROCESSINFO,
};
static NSBUNDLE_MAIN_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSBUNDLE,
};
static NSNOTIFICATIONCENTER_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSNOTIFICATIONCENTER,
};
static NSUSERDEFAULTS_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSUSERDEFAULTS,
};
static NSFILEMANAGER_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSFILEMANAGER,
};
static NSTHREAD_MAIN_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSTHREAD,
};
static NSWORKSPACE_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSWORKSPACE,
};
static NSPASTEBOARD_DRAG_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSPASTEBOARD,
};
static NSPASTEBOARD_GENERAL_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSPASTEBOARD,
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NsOperatingSystemVersion {
    pub major: i64,
    pub minor: i64,
    pub patch: i64,
}

static SELECTORS: Mutex<Option<HashMap<String, usize>>> = Mutex::new(None);
static CLASSES: Mutex<Option<HashMap<String, usize>>> = Mutex::new(None);
pub(crate) static DYNAMIC_METHODS: Mutex<Option<HashMap<(usize, String), usize>>> = Mutex::new(None);
static ASSOC_OBJECTS: Mutex<Option<HashMap<(usize, usize), usize>>> = Mutex::new(None);
static WINDOW_IDS: Mutex<Option<HashMap<usize, u64>>> = Mutex::new(None);
static WINDOW_FRAMES: Mutex<Option<HashMap<usize, darwin_gui::coregraphics::CGRect>>> =
    Mutex::new(None);
static WINDOW_STYLE_MASKS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static WINDOW_LEVELS: Mutex<Option<HashMap<usize, isize>>> = Mutex::new(None);
static MUTABLE_SETS: Mutex<Option<HashMap<usize, Vec<usize>>>> = Mutex::new(None);
/// `NSEnumerator` backing store: enumerator_ptr -> (items, next_index).
static ENUMERATORS: Mutex<Option<HashMap<usize, (Vec<usize>, usize)>>> = Mutex::new(None);
/// `NSValue +valueWithNonretainedObject:` backing store: value_ptr -> wrapped_ptr.
static NONRETAINED_VALUES: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
/// `NSIndexSet` / `NSMutableIndexSet` backing store: ptr -> sorted unique indices.
static INDEX_SETS: Mutex<Option<HashMap<usize, Vec<usize>>>> = Mutex::new(None);
/// `NSTableView`/`NSOutlineView` selected row index sets: table_ptr -> index_set_ptr.
static TABLE_SELECTED_INDEX_SETS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
/// `NSTextField` placeholder strings: view_ptr -> placeholder text.
static TEXT_PLACEHOLDERS: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);
/// `NSPopUpButton` items: popup_ptr -> Vec<(title, tag)>.
static POPUP_ITEMS: Mutex<Option<HashMap<usize, Vec<(String, isize)>>>> = Mutex::new(None);
/// `NSPopUpButton` selected index: popup_ptr -> index.
static POPUP_SELECTED: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static VIEW_MENUS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
/// Per-window first responder (focused NSTextField / NSTextView / NSTableView).
static WINDOW_FIRST_RESPONDER: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
/// `NSButton` state (0 = Off, 1 = On, -1 = Mixed).
static BUTTON_STATES: Mutex<Option<HashMap<usize, isize>>> = Mutex::new(None);
/// `NSSegmentedControl` selected segment index.
static SEGMENTED_SELECTED: Mutex<Option<HashMap<usize, isize>>> = Mutex::new(None);

#[derive(Clone, Default)]
struct FilePanelState {
    is_save: bool,
    can_choose_files: bool,
    can_choose_dirs: bool,
    allows_multiple: bool,
    title: String,
    name_field: String,
    urls: Vec<String>,
}

static FILE_PANELS: Mutex<Option<HashMap<usize, FilePanelState>>> = Mutex::new(None);

#[derive(Clone)]
struct KvoObserver {
    observer: usize,
    key_path: String,
    context: usize,
}
/// KVO observer table: observed_object_ptr -> Vec<KvoObserver>.
static KVO_OBSERVERS: Mutex<Option<HashMap<usize, Vec<KvoObserver>>>> = Mutex::new(None);
/// `NSPredicate +predicateWithBlock:` backing store: predicate_ptr -> block_ptr.
static PREDICATE_BLOCKS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);

#[derive(Clone)]
struct UndoAction {
    target: usize,
    selector: usize,
    arg: usize,
    name: String,
}
#[derive(Default)]
struct UndoManagerState {
    undo_stack: Vec<UndoAction>,
    redo_stack: Vec<UndoAction>,
    grouping_level: usize,
    groups_by_event: bool,
    pending_name: String,
}
static UNDO_MANAGERS: Mutex<Option<HashMap<usize, UndoManagerState>>> = Mutex::new(None);

#[derive(Clone, Default)]
struct CaLayerState {
    bg_rgba: Option<[u8; 4]>,
    border_rgba: Option<[u8; 4]>,
    border_width: f64,
    corner_radius: f64,
    opacity: f64,
    sublayers: Vec<usize>,
}
static CA_LAYERS: Mutex<Option<HashMap<usize, CaLayerState>>> = Mutex::new(None);

#[derive(Clone, Copy)]
struct LayoutConstraintSpec {
    first_item: usize,
    first_attr: isize,
    relation: isize,
    second_item: usize,
    second_attr: isize,
    multiplier: f64,
    constant: f64,
    active: bool,
}
static LAYOUT_CONSTRAINTS: Mutex<Option<HashMap<usize, LayoutConstraintSpec>>> = Mutex::new(None);

#[derive(Clone)]
struct UrlSessionTaskSpec {
    url: String,
    completion_block: usize,
}
static URL_SESSION_TASKS: Mutex<Option<HashMap<usize, UrlSessionTaskSpec>>> = Mutex::new(None);
static NSIMAGE_CGIMAGES: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static TAB_VIEW_ITEMS: Mutex<Option<HashMap<usize, Vec<usize>>>> = Mutex::new(None);
static TAB_VIEW_SELECTED: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
// AVFoundation state is managed in crate::avfoundation.
static MTL_DEVICE_NAMES: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);

/// Create a Vulkan-backed `MTLDevice` ObjC object exposing the real host GPU name.
pub fn create_vulkan_mtl_device(gpu_name: &str) -> *mut c_void {
    let dev = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    MTL_DEVICE_NAMES
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(dev as usize, gpu_name.to_string());
    dev
}
static WK_WEBVIEW_HTML: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);


/// Apply active `NSLayoutConstraint`s to `WINDOW_FRAMES` (iterative relaxation solver).
fn apply_active_layout_constraints(constraint_ptrs: &[usize]) {
    let specs: Vec<LayoutConstraintSpec> = {
        let g = LAYOUT_CONSTRAINTS.lock().unwrap();
        let Some(map) = g.as_ref() else { return };
        constraint_ptrs.iter().filter_map(|p| map.get(p).copied()).filter(|c| c.active).collect()
    };
    if specs.is_empty() {
        return;
    }
    let mut frames = WINDOW_FRAMES.lock().unwrap();
    let map = frames.get_or_insert_with(HashMap::new);
    // NSLayoutAttribute: Left=1, Right=2, Top=3, Bottom=4, Leading=5, Trailing=6, Width=7, Height=8, CenterX=9, CenterY=10
    for _pass in 0..3 {
        for c in &specs {
            if c.first_item == 0 {
                continue;
            }
            let r2 = if c.second_item != 0 {
                map.get(&c.second_item).copied().unwrap_or(darwin_gui::coregraphics::CGRect {
                    origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                    size: darwin_gui::coregraphics::CGSize { width: 0.0, height: 0.0 },
                })
            } else {
                darwin_gui::coregraphics::CGRect {
                    origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                    size: darwin_gui::coregraphics::CGSize { width: 0.0, height: 0.0 },
                }
            };
            let rhs_val = match c.second_attr {
                1 | 5 => r2.origin.x,
                2 | 6 => r2.origin.x + r2.size.width,
                3 => r2.origin.y + r2.size.height,
                4 => r2.origin.y,
                7 => r2.size.width,
                8 => r2.size.height,
                9 => r2.origin.x + r2.size.width * 0.5,
                10 => r2.origin.y + r2.size.height * 0.5,
                _ => 0.0,
            } * c.multiplier
                + c.constant;
            let r1 = map.entry(c.first_item).or_insert(darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                size: darwin_gui::coregraphics::CGSize { width: 0.0, height: 0.0 },
            });
            let apply_val = |cur: f64, target: f64| -> f64 {
                match c.relation {
                    -1 => cur.min(target), // NSLayoutRelationLessThanOrEqual
                    1 => cur.max(target),  // NSLayoutRelationGreaterThanOrEqual
                    _ => target,           // NSLayoutRelationEqual
                }
            };
            match c.first_attr {
                1 | 5 => r1.origin.x = apply_val(r1.origin.x, rhs_val),
                2 | 6 => r1.size.width = apply_val(r1.size.width, (rhs_val - r1.origin.x).max(0.0)).max(0.0),
                4 => r1.origin.y = apply_val(r1.origin.y, rhs_val),
                3 => r1.size.height = apply_val(r1.size.height, (rhs_val - r1.origin.y).max(0.0)).max(0.0),
                7 => r1.size.width = apply_val(r1.size.width, rhs_val.max(0.0)).max(0.0),
                8 => r1.size.height = apply_val(r1.size.height, rhs_val.max(0.0)).max(0.0),
                9 => r1.origin.x = apply_val(r1.origin.x, rhs_val - r1.size.width * 0.5),
                10 => r1.origin.y = apply_val(r1.origin.y, rhs_val - r1.size.height * 0.5),
                _ => {}
            }
        }
    }
}

thread_local! {
    static KVO_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn dispatch_kvo_notify(target: *mut c_void, key_path: &str, observers: &[KvoObserver]) {
    let depth = KVO_DEPTH.with(|d| d.get());
    if depth >= 8 || observers.is_empty() {
        return;
    }
    KVO_DEPTH.with(|d| d.set(depth + 1));
    let obs_sel = sel_register_name(c"observeValueForKeyPath:ofObject:change:context:".as_ptr());
    let kp_cf = cf::create_cf_string_from_str(key_path);
    let change = cf::cf_dictionary_create_mutable(core::ptr::null(), 0, core::ptr::null(), core::ptr::null());
    for obs in observers {
        if !is_valid_ptr(obs.observer) {
            continue;
        }
        let imp = resolve_macho_imp(obs.observer as *mut c_void, obs_sel);
        if imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void, *mut c_void, *mut c_void) =
                unsafe { core::mem::transmute(imp) };
            f(
                obs.observer as *mut c_void,
                obs_sel,
                kp_cf,
                target,
                change,
                obs.context as *mut c_void,
            );
        }
    }
    KVO_DEPTH.with(|d| d.set(depth));
}

fn run_linux_file_panel(st: &FilePanelState) -> Vec<String> {
    if let Ok(preset) = std::env::var("MACRUN_FILE_DIALOG_RESPONSE") {
        return preset
            .split(';')
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect();
    }
    // Try zenity first, then kdialog.
    let mut zargs: Vec<String> = vec!["--file-selection".into()];
    if st.is_save {
        zargs.push("--save".into());
        zargs.push("--confirm-overwrite".into());
        if !st.name_field.is_empty() {
            zargs.push(format!("--filename={}", st.name_field));
        }
    } else {
        if st.can_choose_dirs && !st.can_choose_files {
            zargs.push("--directory".into());
        }
        if st.allows_multiple {
            zargs.push("--multiple".into());
            zargs.push("--separator=\n".into());
        }
    }
    if !st.title.is_empty() {
        zargs.push(format!("--title={}", st.title));
    }
    if let Ok(out) = std::process::Command::new("zenity").args(&zargs).output() {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout);
            return txt
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
        }
        return Vec::new();
    }
    let kflag = if st.is_save {
        "--getsavefilename"
    } else if st.can_choose_dirs && !st.can_choose_files {
        "--getexistingdirectory"
    } else {
        "--getopenfilename"
    };
    if let Ok(out) = std::process::Command::new("kdialog").arg(kflag).arg(".").output() {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout);
            return txt
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
        }
    }
    // Fallback to python3 + tkinter filedialog (works on Linux hosts without zenity/kdialog).
    let py_script = if st.is_save {
        r#"import tkinter as tk, tkinter.filedialog as fd; r=tk.Tk(); r.withdraw(); p=fd.asksaveasfilename(); print(p or "")"#
    } else if st.can_choose_dirs && !st.can_choose_files {
        r#"import tkinter as tk, tkinter.filedialog as fd; r=tk.Tk(); r.withdraw(); p=fd.askdirectory(); print(p or "")"#
    } else if st.allows_multiple {
        r#"import tkinter as tk, tkinter.filedialog as fd; r=tk.Tk(); r.withdraw(); ps=fd.askopenfilenames(); print("
".join(ps or []))"#
    } else {
        r#"import tkinter as tk, tkinter.filedialog as fd; r=tk.Tk(); r.withdraw(); p=fd.askopenfilename(); print(p or "")"#
    };
    if let Ok(out) = std::process::Command::new("python3").args(["-c", py_script]).output() {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout);
            return txt
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();
        }
    }
    Vec::new()
}

#[derive(Clone, Debug)]
enum ArchivedVal {
    Obj(usize),
    Bool(bool),
    Int(i64),
    Double(f64),
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug)]
enum ArchivedNode {
    Null,
    String(String),
    Int(i64),
    Double(f64),
    Bool(bool),
    Data(Vec<u8>),
    Array(Vec<usize>),
    Set(Vec<usize>),
    Dict(Vec<(usize, usize)>),
    Custom {
        class_ptr: usize,
        fields: HashMap<String, ArchivedVal>,
    },
}

#[derive(Clone, Debug)]
struct KeyedArchive {
    root: usize,
    nodes: Vec<ArchivedNode>,
}

struct ActiveArchiver {
    nodes: Vec<ArchivedNode>,
    /// Stack of node indices currently being encoded by `encodeWithCoder:`.
    stack: Vec<usize>,
    /// Memo map: guest_ptr -> node_id (prevents cycles and preserves shared refs).
    seen: HashMap<usize, usize>,
}

struct ActiveUnarchiver {
    archive: KeyedArchive,
    /// Stack of node indices currently being decoded by `initWithCoder:`.
    stack: Vec<usize>,
    /// Memo map: node_id -> decoded guest_ptr.
    decoded: HashMap<usize, usize>,
}

static KEYED_ARCHIVES: Mutex<Option<HashMap<u64, KeyedArchive>>> = Mutex::new(None);
static NEXT_ARCHIVE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
static ACTIVE_ARCHIVERS: Mutex<Option<HashMap<usize, ActiveArchiver>>> = Mutex::new(None);
static ACTIVE_UNARCHIVERS: Mutex<Option<HashMap<usize, ActiveUnarchiver>>> = Mutex::new(None);
const KEYED_ARCHIVE_MAGIC: &[u8; 8] = b"MKAR\x00\x01\x00\x00";

fn keyed_archiver_encode_node(archiver_ptr: usize, obj: *mut c_void) -> usize {
    if obj.is_null() {
        let mut g = ACTIVE_ARCHIVERS.lock().unwrap();
        let st = g.as_mut().unwrap().get_mut(&archiver_ptr).unwrap();
        let id = st.nodes.len();
        st.nodes.push(ArchivedNode::Null);
        return id;
    }
    let ptr = obj as usize;
    {
        let g = ACTIVE_ARCHIVERS.lock().unwrap();
        if let Some(st) = g.as_ref().and_then(|m| m.get(&archiver_ptr)) {
            if let Some(&existing) = st.seen.get(&ptr) {
                return existing;
            }
        }
    }
    // Check built-in CF/Foundation value types first.
    if let Some(s) = cf::read_cf_string(obj) {
        let mut g = ACTIVE_ARCHIVERS.lock().unwrap();
        let st = g.as_mut().unwrap().get_mut(&archiver_ptr).unwrap();
        let id = st.nodes.len();
        st.nodes.push(ArchivedNode::String(s));
        st.seen.insert(ptr, id);
        return id;
    }
    let tid = cf::cf_get_type_id(obj);
    if tid == cf::cf_boolean_get_type_id() {
        let b = cf::cf_boolean_get_value(obj) != 0;
        let mut g = ACTIVE_ARCHIVERS.lock().unwrap();
        let st = g.as_mut().unwrap().get_mut(&archiver_ptr).unwrap();
        let id = st.nodes.len();
        st.nodes.push(ArchivedNode::Bool(b));
        st.seen.insert(ptr, id);
        return id;
    }
    if tid == cf::cf_number_get_type_id() {
        let mut f: f64 = 0.0;
        let mut i: i64 = 0;
        let is_float = cf::cf_number_is_float_type(obj) != 0;
        let node = if is_float {
            let _ = cf::cf_number_get_value(obj, 13, (&raw mut f) as *mut c_void);
            ArchivedNode::Double(f)
        } else {
            let _ = cf::cf_number_get_value(obj, 4, (&raw mut i) as *mut c_void);
            ArchivedNode::Int(i)
        };
        let mut g = ACTIVE_ARCHIVERS.lock().unwrap();
        let st = g.as_mut().unwrap().get_mut(&archiver_ptr).unwrap();
        let id = st.nodes.len();
        st.nodes.push(node);
        st.seen.insert(ptr, id);
        return id;
    }
    if tid == cf::cf_data_get_type_id() {
        let len = cf::cf_data_get_length(obj).max(0) as usize;
        let bytes = if len > 0 {
            let p = cf::cf_data_get_byte_ptr(obj);
            if p.is_null() { Vec::new() } else { unsafe { core::slice::from_raw_parts(p, len).to_vec() } }
        } else {
            Vec::new()
        };
        let mut g = ACTIVE_ARCHIVERS.lock().unwrap();
        let st = g.as_mut().unwrap().get_mut(&archiver_ptr).unwrap();
        let id = st.nodes.len();
        st.nodes.push(ArchivedNode::Data(bytes));
        st.seen.insert(ptr, id);
        return id;
    }
    if tid == cf::cf_array_get_type_id() {
        let id = {
            let mut g = ACTIVE_ARCHIVERS.lock().unwrap();
            let st = g.as_mut().unwrap().get_mut(&archiver_ptr).unwrap();
            let id = st.nodes.len();
            st.nodes.push(ArchivedNode::Array(Vec::new()));
            st.seen.insert(ptr, id);
            id
        };
        let n = cf::cf_array_get_count(obj).max(0);
        let mut elem_ids = Vec::with_capacity(n as usize);
        for i in 0..n {
            let v = cf::cf_array_get_value_at_index(obj, i) as *mut c_void;
            elem_ids.push(keyed_archiver_encode_node(archiver_ptr, v));
        }
        let mut g = ACTIVE_ARCHIVERS.lock().unwrap();
        let st = g.as_mut().unwrap().get_mut(&archiver_ptr).unwrap();
        st.nodes[id] = ArchivedNode::Array(elem_ids);
        return id;
    }
    if tid == cf::cf_dictionary_get_type_id() {
        let id = {
            let mut g = ACTIVE_ARCHIVERS.lock().unwrap();
            let st = g.as_mut().unwrap().get_mut(&archiver_ptr).unwrap();
            let id = st.nodes.len();
            st.nodes.push(ArchivedNode::Dict(Vec::new()));
            st.seen.insert(ptr, id);
            id
        };
        let n = cf::cf_dictionary_get_count(obj).max(0) as usize;
        let mut pairs = Vec::with_capacity(n);
        if n > 0 {
            let mut keys = vec![core::ptr::null::<c_void>(); n];
            let mut vals = vec![core::ptr::null::<c_void>(); n];
            cf::cf_dictionary_get_keys_and_values(obj, keys.as_mut_ptr(), vals.as_mut_ptr());
            for i in 0..n {
                let kid = keyed_archiver_encode_node(archiver_ptr, keys[i] as *mut c_void);
                let vid = keyed_archiver_encode_node(archiver_ptr, vals[i] as *mut c_void);
                pairs.push((kid, vid));
            }
        }
        let mut g = ACTIVE_ARCHIVERS.lock().unwrap();
        let st = g.as_mut().unwrap().get_mut(&archiver_ptr).unwrap();
        st.nodes[id] = ArchivedNode::Dict(pairs);
        return id;
    }
    let set_items = MUTABLE_SETS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&ptr).cloned());
    if let Some(items) = set_items {
        let id = {
            let mut g = ACTIVE_ARCHIVERS.lock().unwrap();
            let st = g.as_mut().unwrap().get_mut(&archiver_ptr).unwrap();
            let id = st.nodes.len();
            st.nodes.push(ArchivedNode::Set(Vec::new()));
            st.seen.insert(ptr, id);
            id
        };
        let mut elem_ids = Vec::with_capacity(items.len());
        for item in items {
            elem_ids.push(keyed_archiver_encode_node(archiver_ptr, item as *mut c_void));
        }
        let mut g = ACTIVE_ARCHIVERS.lock().unwrap();
        let st = g.as_mut().unwrap().get_mut(&archiver_ptr).unwrap();
        st.nodes[id] = ArchivedNode::Set(elem_ids);
        return id;
    }
    // NSConstantDoubleNumber / Float / Int
    if let Some(v) = read_ns_number_f64(obj) {
        let mut g = ACTIVE_ARCHIVERS.lock().unwrap();
        let st = g.as_mut().unwrap().get_mut(&archiver_ptr).unwrap();
        let id = st.nodes.len();
        st.nodes.push(ArchivedNode::Double(v));
        st.seen.insert(ptr, id);
        return id;
    }
    // Custom ObjC object: invoke -[obj encodeWithCoder:archiver].
    let class_ptr = objc_class_of(obj as *const c_void) as usize;
    let id = {
        let mut g = ACTIVE_ARCHIVERS.lock().unwrap();
        let st = g.as_mut().unwrap().get_mut(&archiver_ptr).unwrap();
        let id = st.nodes.len();
        st.nodes.push(ArchivedNode::Custom {
            class_ptr,
            fields: HashMap::new(),
        });
        st.seen.insert(ptr, id);
        st.stack.push(id);
        id
    };
    let enc_sel = sel_register_name(c"encodeWithCoder:".as_ptr());
    let _ = msg_send1(obj, enc_sel, archiver_ptr as *mut c_void);
    {
        let mut g = ACTIVE_ARCHIVERS.lock().unwrap();
        if let Some(st) = g.as_mut().and_then(|m| m.get_mut(&archiver_ptr)) {
            st.stack.pop();
        }
    }
    id
}

fn keyed_unarchiver_decode_node(unarchiver_ptr: usize, node_id: usize) -> *mut c_void {
    let node = {
        let g = ACTIVE_UNARCHIVERS.lock().unwrap();
        let Some(st) = g.as_ref().and_then(|m| m.get(&unarchiver_ptr)) else {
            return core::ptr::null_mut();
        };
        if let Some(&cached) = st.decoded.get(&node_id) {
            return cached as *mut c_void;
        }
        st.archive.nodes.get(node_id).cloned()
    };
    let Some(node) = node else {
        return core::ptr::null_mut();
    };
    match node {
        ArchivedNode::Null => core::ptr::null_mut(),
        ArchivedNode::String(s) => {
            let p = cf::create_cf_string_from_str(&s);
            if let Some(st) = ACTIVE_UNARCHIVERS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&unarchiver_ptr)) {
                st.decoded.insert(node_id, p as usize);
            }
            p
        }
        ArchivedNode::Int(v) => {
            let p = cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void);
            if let Some(st) = ACTIVE_UNARCHIVERS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&unarchiver_ptr)) {
                st.decoded.insert(node_id, p as usize);
            }
            p
        }
        ArchivedNode::Double(v) => {
            let p = cf::cf_number_create(core::ptr::null(), 13, (&raw const v) as *const c_void);
            if let Some(st) = ACTIVE_UNARCHIVERS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&unarchiver_ptr)) {
                st.decoded.insert(node_id, p as usize);
            }
            p
        }
        ArchivedNode::Bool(b) => {
            let p = if b { cf::K_CF_BOOLEAN_TRUE.0 } else { cf::K_CF_BOOLEAN_FALSE.0 } as *mut c_void;
            if let Some(st) = ACTIVE_UNARCHIVERS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&unarchiver_ptr)) {
                st.decoded.insert(node_id, p as usize);
            }
            p
        }
        ArchivedNode::Data(bytes) => {
            let p = cf::cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize);
            if let Some(st) = ACTIVE_UNARCHIVERS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&unarchiver_ptr)) {
                st.decoded.insert(node_id, p as usize);
            }
            p
        }
        ArchivedNode::Array(elem_ids) => {
            let arr = cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null());
            if let Some(st) = ACTIVE_UNARCHIVERS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&unarchiver_ptr)) {
                st.decoded.insert(node_id, arr as usize);
            }
            for eid in elem_ids {
                let v = keyed_unarchiver_decode_node(unarchiver_ptr, eid);
                cf::cf_array_append_value(arr, v as *const c_void);
            }
            arr
        }
        ArchivedNode::Set(elem_ids) => {
            let obj = objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void);
            if let Some(st) = ACTIVE_UNARCHIVERS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&unarchiver_ptr)) {
                st.decoded.insert(node_id, obj as usize);
            }
            let mut items = Vec::with_capacity(elem_ids.len());
            for eid in elem_ids {
                items.push(keyed_unarchiver_decode_node(unarchiver_ptr, eid) as usize);
            }
            MUTABLE_SETS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(obj as usize, items);
            obj
        }
        ArchivedNode::Dict(pairs) => {
            let dict = cf::cf_dictionary_create_mutable(core::ptr::null(), 0, core::ptr::null(), core::ptr::null());
            if let Some(st) = ACTIVE_UNARCHIVERS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&unarchiver_ptr)) {
                st.decoded.insert(node_id, dict as usize);
            }
            for (kid, vid) in pairs {
                let k = keyed_unarchiver_decode_node(unarchiver_ptr, kid);
                let v = keyed_unarchiver_decode_node(unarchiver_ptr, vid);
                cf::cf_dictionary_set_value(dict, k as *const c_void, v as *const c_void);
            }
            dict
        }
        ArchivedNode::Custom { class_ptr, .. } => {
            if class_ptr == 0 {
                return core::ptr::null_mut();
            }
            let obj = objc_alloc(class_ptr as *mut c_void);
            if obj.is_null() {
                return core::ptr::null_mut();
            }
            {
                let mut g = ACTIVE_UNARCHIVERS.lock().unwrap();
                if let Some(st) = g.as_mut().and_then(|m| m.get_mut(&unarchiver_ptr)) {
                    st.decoded.insert(node_id, obj as usize);
                    st.stack.push(node_id);
                }
            }
            let init_sel = sel_register_name(c"initWithCoder:".as_ptr());
            let res = msg_send1(obj, init_sel, unarchiver_ptr as *mut c_void);
            {
                let mut g = ACTIVE_UNARCHIVERS.lock().unwrap();
                if let Some(st) = g.as_mut().and_then(|m| m.get_mut(&unarchiver_ptr)) {
                    st.stack.pop();
                    if !res.is_null() {
                        st.decoded.insert(node_id, res as usize);
                    }
                }
            }
            res
        }
    }
}

fn keyed_unarchiver_get_field(unarchiver_ptr: usize, key: *mut c_void) -> Option<ArchivedVal> {
    let k = cf::read_cf_string(key)?;
    let g = ACTIVE_UNARCHIVERS.lock().unwrap();
    let st = g.as_ref()?.get(&unarchiver_ptr)?;
    let &node_id = st.stack.last()?;
    if let Some(ArchivedNode::Custom { fields, .. }) = st.archive.nodes.get(node_id) {
        fields.get(&k).cloned()
    } else {
        None
    }
}

fn keyed_archiver_set_field(archiver_ptr: usize, key: *mut c_void, val: ArchivedVal) {
    let Some(k) = cf::read_cf_string(key) else {
        return;
    };
    let mut g = ACTIVE_ARCHIVERS.lock().unwrap();
    if let Some(st) = g.as_mut().and_then(|m| m.get_mut(&archiver_ptr)) {
        if let Some(&node_id) = st.stack.last() {
            if let Some(ArchivedNode::Custom { fields, .. }) = st.nodes.get_mut(node_id) {
                fields.insert(k, val);
            }
        }
    }
}

extern "C" fn objc_decode_double_for_key(
    self_obj: *mut c_void,
    _sel: *const c_char,
    key: *mut c_void,
) -> f64 {
    match keyed_unarchiver_get_field(self_obj as usize, key) {
        Some(ArchivedVal::Double(d)) => d,
        Some(ArchivedVal::Int(i)) => i as f64,
        Some(ArchivedVal::Bool(b)) => if b { 1.0 } else { 0.0 },
        _ => 0.0,
    }
}

extern "C" fn objc_decode_float_for_key(
    self_obj: *mut c_void,
    _sel: *const c_char,
    key: *mut c_void,
) -> f32 {
    objc_decode_double_for_key(self_obj, _sel, key) as f32
}
static WINDOW_VIEWS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static VIEW_TO_WINDOW: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static VIEW_TO_SUPER: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static VIEW_SUBVIEWS: Mutex<Option<HashMap<usize, Vec<usize>>>> = Mutex::new(None);
static VIEW_BEST_RES_GL: Mutex<Option<HashMap<usize, bool>>> = Mutex::new(None);
static VIEW_GL_CONTEXTS: Mutex<Option<HashMap<usize, Vec<usize>>>> = Mutex::new(None);
static VIEW_LAYERS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static LAYER_TO_VIEW: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static LAYER_DELEGATES: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static VIEW_HIDDEN: Mutex<Option<HashMap<usize, bool>>> = Mutex::new(None);

#[derive(Clone, Copy)]
struct OpenGLPixelFormatState {
    cgl_pixfmt: usize,
    objc_refcount: usize,
}

#[derive(Clone, Copy)]
struct OpenGLContextState {
    cgl_ctx: usize,
    pixel_format_obj: usize,
    view_obj: usize,
    objc_refcount: usize,
}

static OPENGL_PIXEL_FORMATS: Mutex<Option<HashMap<usize, OpenGLPixelFormatState>>> =
    Mutex::new(None);
static OPENGL_CONTEXTS: Mutex<Option<HashMap<usize, OpenGLContextState>>> = Mutex::new(None);
static ACTIVE_NSGL_OBJECTS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    static CURRENT_NSGL_CONTEXT: Cell<usize> = const { Cell::new(0) };
    static THREAD_NSRUNLOOP: Cell<usize> = const { Cell::new(0) };
}
const NSDATE_EPOCH_OFFSET: f64 = 978_307_200.0;
const NSDATE_DISTANT_FUTURE: f64 = 63_113_904_000.0;
const NSDATE_DISTANT_PAST: f64 = -63_114_076_800.0;
static NSDATE_DISTANT_FUTURE_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSDATE,
};
static NSDATE_DISTANT_PAST_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSDATE,
};
static NSDATES: Mutex<Option<HashMap<usize, f64>>> = Mutex::new(None);
static NSRUNLOOPS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static MAIN_NSRUNLOOP: AtomicUsize = AtomicUsize::new(0);
static WINDOW_VISIBLE: Mutex<Option<HashMap<usize, bool>>> = Mutex::new(None);
static WINDOW_DELEGATES: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static DIRTY_LAYERS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static FLUSHING_LAYERS: AtomicBool = AtomicBool::new(false);
static MODAL_SESSIONS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
static NEXT_MODAL_SESSION: AtomicUsize = AtomicUsize::new(0x100);
static MODAL_STOPPED: AtomicBool = AtomicBool::new(false);
static MODAL_STOP_CODE: AtomicIsize = AtomicIsize::new(0);
static APP_IS_RUNNING: AtomicBool = AtomicBool::new(false);
static APP_ACTIVATED: AtomicBool = AtomicBool::new(false);
static APP_STOPPED: AtomicBool = AtomicBool::new(false);
/// Set once `NSApplicationMain` takes over the process (native AppKit apps, as opposed to Qt/SDL apps
/// that drive `NSApp` through their own event dispatchers).
static APP_MAIN_MODE: AtomicBool = AtomicBool::new(false);
static APP_LAUNCHED: AtomicBool = AtomicBool::new(false);
static KEY_WINDOW: AtomicUsize = AtomicUsize::new(0);
static IMAGE_SIZES: Mutex<Option<HashMap<usize, darwin_gui::coregraphics::CGSize>>> =
    Mutex::new(None);
static NEXT_DRAG_SEQ: AtomicUsize = AtomicUsize::new(1);

#[derive(Clone)]
struct ActiveDragState {
    source_view: usize,
    session_obj: usize,
    pasteboard: usize,
    source_op_mask: usize,
    current_dest_view: usize,
    current_dest_win: usize,
    last_op: usize,
    location_in_window: darwin_gui::coregraphics::CGPoint,
    last_screen_pt: darwin_gui::coregraphics::CGPoint,
    sequence_number: usize,
}

static ACTIVE_DRAG: Mutex<Option<ActiveDragState>> = Mutex::new(None);
// (win_id, button, x, y, timestamp_secs, click_count)
static LAST_CLICK: Mutex<Option<(u64, u32, i32, i32, f64, isize)>> = Mutex::new(None);

fn next_click_count(win_id: u64, button: u32, x: i32, y: i32, now: f64) -> isize {
    let mut guard = LAST_CLICK.lock().unwrap();
    let count = match *guard {
        Some((prev_win, prev_btn, prev_x, prev_y, prev_t, prev_cnt))
            if prev_win == win_id
                && prev_btn == button
                && (now - prev_t) >= 0.0
                && (now - prev_t) <= 0.5
                && (x - prev_x).abs() <= 6
                && (y - prev_y).abs() <= 6 =>
        {
            (prev_cnt + 1).min(3)
        }
        _ => 1,
    };
    *guard = Some((win_id, button, x, y, now, count));
    count
}

fn current_click_count(win_id: u64, button: u32) -> isize {
    match *LAST_CLICK.lock().unwrap() {
        Some((prev_win, prev_btn, _, _, _, cnt)) if prev_win == win_id && prev_btn == button => cnt,
        _ => 1,
    }
}

#[repr(C)]
struct NsNotificationObj {
    isa: *const ObjcClass,
    name: *mut c_void,
    object: *mut c_void,
    user_info: *mut c_void,
}

#[derive(Clone)]
struct NotificationObserver {
    token: usize,
    name: Option<String>,
    object: usize,
    block: usize,
    target: usize,
    selector: usize,
}

static NOTIFICATION_OBSERVERS: Mutex<Vec<NotificationObserver>> = Mutex::new(Vec::new());
static NEXT_OBSERVER_TOKEN: AtomicUsize = AtomicUsize::new(0x1000);

fn is_ns_notification(obj: *const c_void) -> bool {
    if !is_valid_ptr(obj as usize) {
        return false;
    }
    let cls = unsafe { *(obj as *const *const ObjcClass) };
    cls == (&raw const OBJC_CLASS_NSNOTIFICATION) as *const ObjcClass
}

fn post_ns_notification(name_str: &str, object: *mut c_void) {
    let matches: Vec<NotificationObserver> = {
        let obs = NOTIFICATION_OBSERVERS.lock().unwrap();
        obs.iter()
            .filter(|o| {
                o.name.as_ref().is_none_or(|n| n == name_str)
                    && (o.object == 0 || o.object == object as usize)
            })
            .cloned()
            .collect()
    };
    if matches.is_empty() {
        return;
    }
    let notif = NsNotificationObj {
        isa: &raw const OBJC_CLASS_NSNOTIFICATION,
        name: cf::create_cf_string_from_str(name_str),
        object,
        user_info: core::ptr::null_mut(),
    };
    let notif_ptr = (&raw const notif) as *mut c_void;
    for obs in matches {
        if obs.block != 0 {
            let invoke = unsafe { *((obs.block + 16) as *const usize) };
            if invoke != 0 {
                let f: extern "C" fn(*mut c_void, *mut c_void) =
                    unsafe { core::mem::transmute(invoke) };
                f(obs.block as *mut c_void, notif_ptr);
            }
        } else if obs.target != 0 && obs.selector != 0 {
            let imp = resolve_macho_imp(obs.target as *mut c_void, obs.selector as *const c_char);
            if imp != 0 {
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                    unsafe { core::mem::transmute(imp) };
                f(obs.target as *mut c_void, obs.selector as *const c_char, notif_ptr);
            }
        }
    }
}

fn activate_app_if_needed() {
    if APP_ACTIVATED.swap(true, Ordering::AcqRel) {
        return;
    }
    let app_ptr = nsapp_ptr();
    post_ns_notification("NSApplicationWillBecomeActiveNotification", app_ptr);
    let del = WINDOW_DELEGATES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(app_ptr as usize)).copied());
    if let Some(d) = del {
        let sel = sel_register_name(c"applicationDidBecomeActive:".as_ptr());
        let imp = resolve_macho_imp(d as *mut c_void, sel);
        if imp != 0 {
            let notif = NsNotificationObj {
                isa: &raw const OBJC_CLASS_NSNOTIFICATION,
                name: cf::create_cf_string_from_str("NSApplicationDidBecomeActiveNotification"),
                object: app_ptr,
                user_info: core::ptr::null_mut(),
            };
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                unsafe { core::mem::transmute(imp) };
            f(d as *mut c_void, sel, (&raw const notif) as *mut c_void);
        }
    }
    post_ns_notification("NSApplicationDidBecomeActiveNotification", app_ptr);
}

fn notify_window_delegate(nswin: usize, sel_name: &CStr, notif_name: &str) {
    let del = WINDOW_DELEGATES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&nswin).copied())
        .unwrap_or(0);
    if std::env::var_os("MACRUN_TRACE_MENUS").is_some() {
        eprintln!(
            "[macrun-menus] notify_window_delegate win={:#x} del={:#x} sel={:?}",
            nswin, del, sel_name
        );
    }
    if del != 0 {
        let sel = sel_register_name(sel_name.as_ptr());
        let imp = resolve_macho_imp(del as *mut c_void, sel);
        if imp != 0 {
            let notif = NsNotificationObj {
                isa: &raw const OBJC_CLASS_NSNOTIFICATION,
                name: cf::create_cf_string_from_str(notif_name),
                object: nswin as *mut c_void,
                user_info: core::ptr::null_mut(),
            };
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                unsafe { core::mem::transmute(imp) };
            f(del as *mut c_void, sel, (&raw const notif) as *mut c_void);
        }
    }
    post_ns_notification(notif_name, nswin as *mut c_void);
}

fn set_key_window(nswin: usize) {
    if nswin != 0 {
        activate_app_if_needed();
    }
    let prev = KEY_WINDOW.swap(nswin, Ordering::AcqRel);
    if prev != nswin {
        if prev != 0 {
            notify_window_delegate(prev, c"windowDidResignKey:", "NSWindowDidResignKeyNotification");
            notify_window_delegate(prev, c"windowDidResignMain:", "NSWindowDidResignMainNotification");
        }
        if nswin != 0 {
            notify_window_delegate(nswin, c"windowDidBecomeKey:", "NSWindowDidBecomeKeyNotification");
            notify_window_delegate(nswin, c"windowDidBecomeMain:", "NSWindowDidBecomeMainNotification");
        }
    }
}
static LAST_SCREEN_MOUSE: Mutex<darwin_gui::coregraphics::CGPoint> =
    Mutex::new(darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 });
static CURRENT_EVENT: AtomicUsize = AtomicUsize::new(0);
static CURRENT_MODIFIER_FLAGS: AtomicUsize = AtomicUsize::new(0);
static CURRENT_PRESSED_BUTTONS: AtomicUsize = AtomicUsize::new(0);

#[repr(C)]
#[derive(Clone, Copy)]
struct NsEventObj {
    isa: *const ObjcClass,
    event_type: usize,
    window: *mut c_void,
    location_in_window: darwin_gui::coregraphics::CGPoint,
    button_number: isize,
    click_count: isize,
    modifier_flags: usize,
    key_code: u16,
    chars_cf: *mut c_void,
    delta_y: f64,
    timestamp: f64,
}

unsafe impl Send for NsEventObj {}

struct EventPool {
    slots: Vec<usize>,
    cursor: usize,
}

static EVENT_POOL: Mutex<Option<EventPool>> = Mutex::new(None);
static EMPTY_CF_STR: AtomicUsize = AtomicUsize::new(0);

fn empty_cf_string() -> *mut c_void {
    let cached = EMPTY_CF_STR.load(Ordering::Acquire);
    if cached != 0 {
        return cached as *mut c_void;
    }
    let s = cf::create_cf_string_from_str("");
    EMPTY_CF_STR.store(s as usize, Ordering::Release);
    s
}

fn alloc_ns_event(ev: NsEventObj) -> *mut c_void {
    let mut guard = EVENT_POOL.lock().unwrap();
    let pool = guard.get_or_insert_with(|| {
        let mut slots = Vec::with_capacity(64);
        let template = NsEventObj {
            isa: &raw const OBJC_CLASS_NSEVENT,
            event_type: 0,
            window: core::ptr::null_mut(),
            location_in_window: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
            button_number: 0,
            click_count: 1,
            modifier_flags: 0,
            key_code: 0,
            chars_cf: core::ptr::null_mut(),
            delta_y: 0.0,
            timestamp: 0.0,
        };
        for _ in 0..64 {
            slots.push(Box::into_raw(Box::new(template)) as usize);
        }
        EventPool { slots, cursor: 0 }
    });
    let idx = pool.cursor;
    pool.cursor = (idx + 1) % pool.slots.len();
    let ptr = pool.slots[idx] as *mut NsEventObj;
    unsafe { *ptr = ev };
    ptr as *mut c_void
}

#[inline]
fn is_ns_event(obj: *const c_void) -> bool {
    if !is_valid_ptr(obj as usize) {
        return false;
    }
    let cls = unsafe { *(obj as *const *const ObjcClass) };
    cls == &raw const OBJC_CLASS_NSEVENT
}

fn event_timestamp_secs() -> f64 {
    static START: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut g = START.lock().unwrap();
    let t0 = *g.get_or_insert_with(std::time::Instant::now);
    t0.elapsed().as_secs_f64()
}

fn map_x11_modifiers(state: u32) -> usize {
    let mut flags = 0usize;
    if (state & (1 << 0)) != 0 {
        flags |= 1 << 17; // Shift
    }
    if (state & (1 << 2)) != 0 {
        flags |= 1 << 18; // Control
    }
    if (state & (1 << 3)) != 0 {
        flags |= 1 << 19; // Option/Alt
    }
    if (state & (1 << 6)) != 0 {
        flags |= 1 << 20; // Command/Super
    }
    flags
}

fn mac_ansi_keycode(ch: char) -> Option<u16> {
    Some(match ch.to_ascii_lowercase() {
        'a' => 0x00,
        's' => 0x01,
        'd' => 0x02,
        'f' => 0x03,
        'h' => 0x04,
        'g' => 0x05,
        'z' => 0x06,
        'x' => 0x07,
        'c' => 0x08,
        'v' => 0x09,
        'b' => 0x0b,
        'q' => 0x0c,
        'w' => 0x0d,
        'e' => 0x0e,
        'r' => 0x0f,
        'y' => 0x10,
        't' => 0x11,
        '1' => 0x12,
        '2' => 0x13,
        '3' => 0x14,
        '4' => 0x15,
        '6' => 0x16,
        '5' => 0x17,
        '=' => 0x18,
        '9' => 0x19,
        '7' => 0x1a,
        '-' => 0x1b,
        '8' => 0x1c,
        '0' => 0x1d,
        ']' => 0x1e,
        'o' => 0x1f,
        'u' => 0x20,
        '[' => 0x21,
        'i' => 0x22,
        'p' => 0x23,
        'l' => 0x25,
        'j' => 0x26,
        '\'' => 0x27,
        'k' => 0x28,
        ';' => 0x29,
        '\\' => 0x2a,
        ',' => 0x2b,
        '/' => 0x2c,
        'n' => 0x2d,
        'm' => 0x2e,
        '.' => 0x2f,
        '`' => 0x32,
        ' ' => 0x31,
        _ => return None,
    })
}

fn map_x11_keycode_and_chars(keycode: u32, keysym: u64, raw_chars: &str) -> (u16, String) {
    // Special / control / navigation / keypad keysyms take precedence over raw XLookupString bytes
    // (for example, XLookupString maps BackSpace to "\x08" whereas AppKit/Qt expect "\x7f").
    match keysym {
        0xff0d | 0xff8d => return (0x24u16, "\r".to_string()),          // Return / KP_Enter
        0xff1b => return (0x35u16, "\x1b".to_string()),                 // Escape
        0xff09 => return (0x30u16, "\t".to_string()),                   // Tab
        0xff08 => return (0x33u16, "\x7f".to_string()),                 // BackSpace
        0xffff => return (0x75u16, "\u{f728}".to_string()),             // Delete
        0xff51 => return (0x7bu16, "\u{f702}".to_string()),             // Left
        0xff53 => return (0x7cu16, "\u{f703}".to_string()),             // Right
        0xff54 => return (0x7du16, "\u{f701}".to_string()),             // Down
        0xff52 => return (0x7eu16, "\u{f700}".to_string()),             // Up
        0xff50 => return (0x73u16, "\u{f729}".to_string()),             // Home
        0xff57 => return (0x77u16, "\u{f72b}".to_string()),             // End
        0xff55 => return (0x74u16, "\u{f72c}".to_string()),             // PageUp
        0xff56 => return (0x79u16, "\u{f72d}".to_string()),             // PageDown
        0xffb0 => return (0x52u16, "0".to_string()),                    // KP_0
        0xffb1 => return (0x53u16, "1".to_string()),                    // KP_1
        0xffb2 => return (0x54u16, "2".to_string()),                    // KP_2
        0xffb3 => return (0x55u16, "3".to_string()),                    // KP_3
        0xffb4 => return (0x56u16, "4".to_string()),                    // KP_4
        0xffb5 => return (0x57u16, "5".to_string()),                    // KP_5
        0xffb6 => return (0x58u16, "6".to_string()),                    // KP_6
        0xffb7 => return (0x59u16, "7".to_string()),                    // KP_7
        0xffb8 => return (0x5bu16, "8".to_string()),                    // KP_8
        0xffb9 => return (0x5cu16, "9".to_string()),                    // KP_9
        0xffae => return (0x41u16, ".".to_string()),                    // KP_Decimal
        0xffaa => return (0x43u16, "*".to_string()),                    // KP_Multiply
        0xffab => return (0x45u16, "+".to_string()),                    // KP_Add
        0xffad => return (0x4eu16, "-".to_string()),                    // KP_Subtract
        0xffaf => return (0x4bu16, "/".to_string()),                    // KP_Divide
        _ => {}
    }

    let text = if !raw_chars.is_empty() {
        raw_chars.to_string()
    } else if (0x20..=0x7e).contains(&keysym) {
        ((keysym as u8) as char).to_string()
    } else {
        String::new()
    };

    let mac_code = text
        .chars()
        .next()
        .and_then(mac_ansi_keycode)
        .or_else(|| {
            if (0x20..=0x7e).contains(&keysym) {
                mac_ansi_keycode((keysym as u8) as char)
            } else {
                None
            }
        })
        .unwrap_or_else(|| keycode.saturating_sub(8) as u16);

    (mac_code, text)
}

fn sanitize_rect(r: darwin_gui::coregraphics::CGRect) -> darwin_gui::coregraphics::CGRect {
    let ok = r.origin.x.is_finite()
        && r.origin.y.is_finite()
        && r.size.width.is_finite()
        && r.size.height.is_finite()
        && r.size.width >= 1.0
        && r.size.width <= 7680.0
        && r.size.height >= 1.0
        && r.size.height <= 4320.0;
    if ok {
        r
    } else {
        darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 80.0, y: 80.0 },
            size: darwin_gui::coregraphics::CGSize {
                width: 1280.0,
                height: 800.0,
            },
        }
    }
}

fn sanitize_view_rect(r: darwin_gui::coregraphics::CGRect) -> darwin_gui::coregraphics::CGRect {
    darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint {
            x: if r.origin.x.is_finite() { r.origin.x } else { 0.0 },
            y: if r.origin.y.is_finite() { r.origin.y } else { 0.0 },
        },
        size: darwin_gui::coregraphics::CGSize {
            width: if r.size.width.is_finite() {
                r.size.width.clamp(0.0, 16384.0)
            } else {
                0.0
            },
            height: if r.size.height.is_finite() {
                r.size.height.clamp(0.0, 16384.0)
            } else {
                0.0
            },
        },
    }
}

#[inline]
fn is_valid_ptr(addr: usize) -> bool {
    addr >= 0x10000 && addr < 0x0000_7fff_ffff_ffff && (addr & 7) == 0
}

#[repr(C)]
struct MachOObjcClass {
    isa: *const MachOObjcClass,
    superclass: *const MachOObjcClass,
    cache: *const c_void,
    vtable: *const c_void,
    data: usize,
}

#[repr(C)]
struct MachOClassRo {
    flags: u32,
    instance_start: u32,
    instance_size: u32,
    reserved: u32,
    ivar_layout: *const c_void,
    name: *const c_char,
    base_methods: *const c_void,
    base_protocols: *const c_void,
    ivars: *const c_void,
}

#[repr(C)]
struct MachOCategory {
    _name: *const c_char,
    cls: *const MachOObjcClass,
    instance_methods: *const c_void,
    class_methods: *const c_void,
    _protocols: *const c_void,
    _instance_properties: *const c_void,
}

#[repr(C)]
struct MachOObjcSuper {
    receiver: *mut c_void,
    current_class: *const MachOObjcClass,
}

/// `(messageText, informativeText, buttonTitles)` per live `NSAlert`.
static NS_ALERTS: Mutex<Option<HashMap<usize, (String, String, Vec<String>)>>> = Mutex::new(None);

fn is_class_named_obj(obj: *mut c_void, name: &str) -> bool {
    if obj.is_null() || is_objc_class(obj) {
        return false;
    }
    let target = match name {
        "NSAlert" => (&raw const OBJC_CLASS_NSALERT) as *const c_void,
        _ => return false,
    };
    objc_opt_is_kind_of_class(obj as *const c_void, target) != 0
}

static BITMAP_IMAGE_REPS: Mutex<Option<HashMap<usize, (usize, usize, usize, usize)>>> = Mutex::new(None);
static RECONCILED_IVAR_CLASSES: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);

/// Reconcile Objective-C 2.0 non-fragile ivar offsets for `cls` and its superclass chain.
/// When a Mach-O subclass was compiled with `ro.instance_start < superclass.instance_size`
/// (e.g. QLab's `Cue -> VideoCue -> TextCue`), Apple's `libobjc` slides the subclass's
/// `__objc_ivar` offsets upward so subclass ivars never overwrite superclass ivars such as
/// `os_unfair_lock` fields.
fn reconcile_nonfragile_ivars(cls: *const c_void) -> usize {
    let cls_addr = cls as usize;
    if !is_valid_ptr(cls_addr) {
        return 8;
    }
    if let Some(&sz) = RECONCILED_IVAR_CLASSES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&cls_addr))
    {
        return sz;
    }

    // Walk up to build [topmost_macho_super, ..., cls].
    let mut chain: Vec<usize> = Vec::with_capacity(8);
    let mut cur = cls as *const MachOObjcClass;
    for _ in 0..64 {
        let addr = cur as usize;
        if !is_valid_ptr(addr) {
            break;
        }
        let mc = unsafe { &*cur };
        if mc.vtable as usize == OBJC_CLASS_MAGIC {
            break;
        }
        chain.push(addr);
        if mc.superclass == cur {
            break;
        }
        cur = mc.superclass;
    }
    chain.reverse();

    let mut guard = RECONCILED_IVAR_CLASSES.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    let mut super_size: usize = 8; // built-in root classes only occupy `isa` in guest memory
    for addr in chain {
        if let Some(&existing) = map.get(&addr) {
            super_size = existing;
            continue;
        }
        let mc = unsafe { &*(addr as *const MachOObjcClass) };
        if (mc.data & 3) != 0 {
            let swift_sz = unsafe { *((addr + 56) as *const u32) } as usize;
            let sz = if swift_sz <= 65536 {
                swift_sz.max(super_size)
            } else {
                super_size
            };
            map.insert(addr, sz);
            super_size = sz;
            continue;
        }
        let ro_addr = mc.data & !7usize;
        if !is_valid_ptr(ro_addr) {
            map.insert(addr, super_size);
            continue;
        }
        let ro = unsafe { &*(ro_addr as *const MachOClassRo) };
        let inst_start = ro.instance_start as usize;
        let inst_size = ro.instance_size as usize;
        if inst_start > inst_size || inst_size > 65536 {
            map.insert(addr, super_size);
            continue;
        }
        let reconciled = if inst_start < super_size {
            // Round delta up to 16 bytes so any 16-byte SIMD/GLKMatrix4 ivars preserve alignment.
            let delta = ((super_size - inst_start) + 15) & !15;
            let ivars = unsafe { *((ro_addr + CLASS_RO_IVARS_OFFSET) as *const usize) };
            if is_valid_ptr(ivars) {
                let entsize = (unsafe { *(ivars as *const u32) } & 0xffff) as usize;
                let count = unsafe { *((ivars + 4) as *const u32) } as usize;
                if entsize >= 32 && count <= 65536 {
                    for i in 0..count {
                        let ent = ivars + 8 + i * entsize;
                        let off_ptr = unsafe { *(ent as *const usize) };
                        if (0x10000..0x0000_7fff_ffff_ffff).contains(&off_ptr) {
                            let cur_off = unsafe { *(off_ptr as *const u32) };
                            unsafe { *(off_ptr as *mut u32) = cur_off.wrapping_add(delta as u32) };
                        }
                    }
                }
            }
            (inst_size + delta).min(65536)
        } else {
            inst_size.max(super_size)
        };
        map.insert(addr, reconciled);
        super_size = reconciled;
    }
    super_size
}

fn macho_instance_size(cls: *const c_void) -> usize {
    let mut max_sz: usize = reconcile_nonfragile_ivars(cls).max(64);
    let mut cur = cls as *const MachOObjcClass;
    for _ in 0..64 {
        let addr = cur as usize;
        if !is_valid_ptr(addr) {
            break;
        }
        let mc = unsafe { &*cur };
        if mc.vtable as usize == OBJC_CLASS_MAGIC {
            break;
        }
        // Swift class metadata (`(data & 3) != 0`) stores `instanceSize: u32` at offset 56.
        if (mc.data & 3) != 0 {
            let swift_sz = unsafe { *((addr + 56) as *const u32) } as usize;
            if swift_sz <= 65536 {
                max_sz = max_sz.max(swift_sz);
            }
        }
        let ro_addr = mc.data & !7usize;
        if is_valid_ptr(ro_addr) {
            let ro = unsafe { &*(ro_addr as *const MachOClassRo) };
            let sz = ro.instance_size as usize;
            if sz <= 65536 {
                max_sz = max_sz.max(sz);
            }
            // Also scan ivar offsets in case runtime ivar sliding or subclassing placed an ivar past `ro.instance_size`.
            let ivars = unsafe { *((ro_addr + CLASS_RO_IVARS_OFFSET) as *const usize) };
            if is_valid_ptr(ivars) {
                let entsize = (unsafe { *(ivars as *const u32) } & 0xffff) as usize;
                let count = unsafe { *((ivars + 4) as *const u32) } as usize;
                if entsize >= 32 && count <= 65536 {
                    for i in 0..count {
                        let ent = ivars + 8 + i * entsize;
                        let off_ptr = unsafe { *(ent as *const usize) };
                        let ivar_sz = unsafe { *((ent + 28) as *const u32) } as usize;
                        if (0x10000..0x0000_7fff_ffff_ffff).contains(&off_ptr) {
                            let off = unsafe { *(off_ptr as *const u32) } as usize;
                            let end = off.saturating_add(ivar_sz.max(8));
                            if end <= 65536 {
                                max_sz = max_sz.max(end);
                            }
                        }
                    }
                }
            }
        }
        if mc.superclass == cur {
            break;
        }
        cur = mc.superclass;
    }
    max_sz.saturating_add(64).clamp(64, 65536)
}

fn for_each_method_in_list(list_ptr: *const c_void, mut f: impl FnMut(&str, usize)) {
    let addr = list_ptr as usize;
    if addr < 0x10000 || addr >= 0x0000_7fff_ffff_ffff || (addr & 3) != 0 {
        return;
    }
    let entsize_and_flags = unsafe { *(list_ptr as *const u32) };
    let count = unsafe { *((list_ptr as *const u32).add(1)) } as usize;
    if count == 0 || count > 65536 {
        return;
    }
    let is_small = (entsize_and_flags & 0x8000_0000) != 0;
    let is_direct_sel = (entsize_and_flags & 0x4000_0000) != 0;
    let entsize = (entsize_and_flags & 0x0000_ffff) as usize;
    let entries_base = addr + 8;

    if is_small {
        if entsize < 12 {
            return;
        }
        for i in 0..count {
            let entry = entries_base + i * entsize;
            let name_off = unsafe { *(entry as *const i32) };
            let imp_off = unsafe { *((entry + 8) as *const i32) };
            let name_target = entry.wrapping_add(name_off as isize as usize);
            let sel_ptr: *const c_char = if is_direct_sel {
                name_target as *const c_char
            } else {
                if !is_valid_ptr(name_target) {
                    continue;
                }
                unsafe { *(name_target as *const *const c_char) }
            };
            if (sel_ptr as usize) < 0x10000 || (sel_ptr as usize) >= 0x0000_7fff_ffff_ffff {
                continue;
            }
            let imp = (entry + 8).wrapping_add(imp_off as isize as usize);
            if !(0x10000..0x0000_7fff_ffff_ffff).contains(&imp) {
                continue;
            }
            if let Ok(sel_name) = unsafe { CStr::from_ptr(sel_ptr) }.to_str() {
                f(sel_name, imp);
            }
        }
    } else if entsize >= 24 {
        for i in 0..count {
            let entry = entries_base + i * entsize;
            let sel_ptr = unsafe { *(entry as *const *const c_char) };
            let imp = unsafe { *((entry + 16) as *const usize) };
            if (sel_ptr as usize) < 0x10000 || (sel_ptr as usize) >= 0x0000_7fff_ffff_ffff {
                continue;
            }
            if !(0x10000..0x0000_7fff_ffff_ffff).contains(&imp) {
                continue;
            }
            if let Ok(sel_name) = unsafe { CStr::from_ptr(sel_ptr) }.to_str() {
                f(sel_name, imp);
            }
        }
    }
}

fn lookup_method_in_list(list_ptr: *const c_void, target_sel: &str) -> usize {
    let mut found = 0usize;
    for_each_method_in_list(list_ptr, |sel_name, imp| {
        if found == 0 && sel_name == target_sel {
            found = imp;
        }
    });
    found
}

/// Attach methods from Mach-O `__objc_catlist` categories (for both startup and `dlopen` images)
/// into `DYNAMIC_METHODS` so categories on built-in or guest classes resolve via `objc_msgSend`.
pub fn register_objc_categories(cat_ptrs: &[usize]) {
    if cat_ptrs.is_empty() {
        return;
    }
    let mut guard = DYNAMIC_METHODS.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    for &cat_addr in cat_ptrs {
        if !is_valid_ptr(cat_addr) {
            continue;
        }
        let cat = unsafe { &*(cat_addr as *const MachOCategory) };
        if !is_valid_ptr(cat.cls as usize) {
            continue;
        }
        if !cat.instance_methods.is_null() {
            for_each_method_in_list(cat.instance_methods, |sel_name, imp| {
                map.insert((cat.cls as usize, sel_name.to_string()), imp);
            });
        }
        if !cat.class_methods.is_null() {
            let meta_cls = unsafe { (*cat.cls).isa };
            if is_valid_ptr(meta_cls as usize) {
                for_each_method_in_list(cat.class_methods, |sel_name, imp| {
                    map.insert((meta_cls as usize, sel_name.to_string()), imp);
                });
            }
        }
    }
}

fn lookup_imp_from_class(start_cls: *const MachOObjcClass, target_sel: &str) -> usize {
    let mut cur = start_cls;
    for _ in 0..16 {
        let caddr = cur as usize;
        if !is_valid_ptr(caddr) {
            break;
        }
        if let Ok(guard) = DYNAMIC_METHODS.lock() {
            if let Some(map) = guard.as_ref() {
                if let Some(&imp) = map.get(&(caddr, target_sel.to_string())) {
                    return imp;
                }
            }
        }
        let mc = unsafe { &*cur };
        if mc.vtable as usize != OBJC_CLASS_MAGIC {
            let ro_addr = mc.data & !7usize;
            if is_valid_ptr(ro_addr) {
                let ro = unsafe { &*(ro_addr as *const MachOClassRo) };
                let imp = lookup_method_in_list(ro.base_methods, target_sel);
                if imp != 0 {
                    return imp;
                }
            }
        }
        if mc.superclass == cur {
            break;
        }
        cur = mc.superclass;
    }
    0
}

extern "C" fn objc_return_one_f64() -> f64 {
    1.0
}

extern "C" fn objc_identity_cgsize(
    _self_obj: *mut c_void,
    _sel: *const c_char,
    s: darwin_gui::coregraphics::CGSize,
) -> darwin_gui::coregraphics::CGSize {
    s
}

extern "C" fn objc_event_location_in_window(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> darwin_gui::coregraphics::CGPoint {
    if is_ns_event(self_obj) {
        unsafe { (*(self_obj as *const NsEventObj)).location_in_window }
    } else {
        darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 }
    }
}

extern "C" fn objc_event_delta_y(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    if is_ns_event(self_obj) {
        unsafe { (*(self_obj as *const NsEventObj)).delta_y }
    } else {
        0.0
    }
}

extern "C" fn objc_event_delta_zero(_self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    0.0
}

extern "C" fn objc_event_timestamp(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    if is_ns_event(self_obj) {
        unsafe { (*(self_obj as *const NsEventObj)).timestamp }
    } else {
        event_timestamp_secs()
    }
}

fn view_is_flipped(view: *mut c_void) -> bool {
    if view.is_null() || is_objc_class(view) {
        return false;
    }
    let sel = sel_register_name(c"isFlipped".as_ptr());
    let imp = resolve_macho_imp(view, sel);
    if imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char) -> u8 =
            unsafe { core::mem::transmute(imp) };
        f(view, sel) != 0
    } else {
        false
    }
}

fn height_for_view(view: *mut c_void) -> Option<f64> {
    let win = VIEW_TO_WINDOW
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(view as usize)).copied());
    let frames = WINDOW_FRAMES.lock().unwrap();
    if let Some(map) = frames.as_ref() {
        // Prefer owning window height first so stale initWithFrame fallbacks never shift Y coords
        if let Some(w) = win {
            if let Some(r) = map.get(&w) {
                return Some(r.size.height);
            }
        }
        if let Some(r) = map.get(&(view as usize)) {
            return Some(r.size.height);
        }
    }
    None
}

fn view_owning_window(view: usize) -> Option<usize> {
    if view == 0 {
        return None;
    }
    if let Some(w) = VIEW_TO_WINDOW
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&view).copied())
    {
        return Some(w);
    }
    let chain: Vec<usize> = {
        let guard = VIEW_TO_SUPER.lock().unwrap();
        let mut list = Vec::new();
        let mut seen = HashSet::new();
        let mut cur = view;
        for _ in 0..64 {
            if !seen.insert(cur) {
                break;
            }
            list.push(cur);
            if let Some(sup) = guard.as_ref().and_then(|m| m.get(&cur).copied()) {
                if sup == 0 {
                    break;
                }
                cur = sup;
            } else {
                break;
            }
        }
        list
    };
    {
        let vw = VIEW_TO_WINDOW.lock().unwrap();
        if let Some(map) = vw.as_ref() {
            for &v in &chain {
                if let Some(&w) = map.get(&v) {
                    return Some(w);
                }
            }
        }
    }
    let root = *chain.last()?;
    WINDOW_VIEWS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.iter().find_map(|(&w, &cv)| if cv == root { Some(w) } else { None }))
}

fn collect_view_subtree(root: usize) -> Vec<usize> {
    if root == 0 {
        return Vec::new();
    }
    let guard = VIEW_SUBVIEWS.lock().unwrap();
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut stack = vec![root];
    while let Some(v) = stack.pop() {
        if !seen.insert(v) {
            continue;
        }
        out.push(v);
        if let Some(children) = guard.as_ref().and_then(|m| m.get(&v)) {
            for &c in children.iter().rev() {
                if !seen.contains(&c) {
                    stack.push(c);
                }
            }
        }
    }
    out
}

fn is_view_or_ancestor_hidden(view: usize) -> bool {
    if view == 0 {
        return false;
    }
    let chain: Vec<usize> = {
        let guard = VIEW_TO_SUPER.lock().unwrap();
        let mut list = Vec::new();
        let mut seen = HashSet::new();
        let mut cur = view;
        for _ in 0..64 {
            if !seen.insert(cur) {
                break;
            }
            list.push(cur);
            if let Some(sup) = guard.as_ref().and_then(|m| m.get(&cur).copied()) {
                if sup == 0 {
                    break;
                }
                cur = sup;
            } else {
                break;
            }
        }
        list
    };
    let hidden = VIEW_HIDDEN.lock().unwrap();
    if let Some(map) = hidden.as_ref() {
        for v in chain {
            if map.get(&v).copied() == Some(true) {
                return true;
            }
        }
    }
    false
}

fn view_has_superview(view: usize) -> bool {
    VIEW_TO_SUPER
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&view).copied())
        .is_some_and(|s| s != 0)
}

fn view_content_top_down_rect(view: usize) -> Option<(usize, f64, f64, f64, f64)> {
    let owning_win = view_owning_window(view)?;
    let content_view = view_for_window(owning_win);
    let chain: Vec<usize> = {
        let guard = VIEW_TO_SUPER.lock().unwrap();
        let mut list = Vec::new();
        let mut seen = HashSet::new();
        let mut cur = view;
        for _ in 0..64 {
            if !seen.insert(cur) {
                break;
            }
            list.push(cur);
            if Some(cur) == content_view {
                break;
            }
            if let Some(sup) = guard.as_ref().and_then(|m| m.get(&cur).copied()) {
                if sup == 0 {
                    break;
                }
                cur = sup;
            } else {
                break;
            }
        }
        list
    };

    let frames: HashMap<usize, darwin_gui::coregraphics::CGRect> = {
        let guard = WINDOW_FRAMES.lock().unwrap();
        let mut snap = HashMap::new();
        if let Some(map) = guard.as_ref() {
            for &v in &chain {
                if let Some(&r) = map.get(&v) {
                    snap.insert(v, r);
                }
            }
            if let Some(cv) = content_view {
                if let Some(&r) = map.get(&cv) {
                    snap.insert(cv, r);
                }
            }
            if let Some(&r) = map.get(&owning_win) {
                snap.insert(owning_win, r);
            }
        }
        snap
    };

    if chain.len() == 1 {
        let r = if Some(view) == content_view {
            frames
                .get(&view)
                .copied()
                .or_else(|| frames.get(&owning_win).copied())
                .unwrap_or_else(|| window_frame_or_default(owning_win))
        } else {
            frames
                .get(&view)
                .copied()
                .or_else(|| frames.get(&owning_win).copied())
                .unwrap_or_else(|| window_frame_or_default(owning_win))
        };
        return Some((owning_win, 0.0, 0.0, r.size.width, r.size.height));
    }

    let vf = frames.get(&view).copied().unwrap_or_default();
    let mut x = 0.0f64;
    let mut y = 0.0f64;
    for i in 0..(chain.len() - 1) {
        let child = chain[i];
        let sup = chain[i + 1];
        let cf = frames.get(&child).copied().unwrap_or_default();
        let sf = frames
            .get(&sup)
            .copied()
            .or_else(|| {
                if Some(sup) == content_view {
                    frames.get(&owning_win).copied()
                } else {
                    None
                }
            })
            .unwrap_or_else(|| window_frame_or_default(owning_win));
        let flipped = view_is_flipped(sup as *mut c_void);
        x += cf.origin.x;
        y += if flipped {
            cf.origin.y
        } else {
            sf.size.height - (cf.origin.y + cf.size.height)
        };
    }
    Some((owning_win, x, y, vf.size.width, vf.size.height))
}

fn view_window_and_x11_rect(view: usize) -> Option<(u64, i32, i32, u32, u32)> {
    let (owning_win, x, y, w, h) = view_content_top_down_rect(view)?;
    let win_id = win_id_for_window(owning_win)?;
    Some((
        win_id,
        x.round() as i32,
        y.round() as i32,
        w.max(1.0).round() as u32,
        h.max(1.0).round() as u32,
    ))
}

fn gl_contexts_for_view(view: usize) -> Vec<usize> {
    let nsgl_ctxs: Vec<usize> = VIEW_GL_CONTEXTS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&view).cloned())
        .unwrap_or_default();
    if nsgl_ctxs.is_empty() {
        return Vec::new();
    }
    let guard = OPENGL_CONTEXTS.lock().unwrap();
    let Some(map) = guard.as_ref() else {
        return Vec::new();
    };
    nsgl_ctxs
        .into_iter()
        .filter_map(|ns| map.get(&ns).map(|st| st.cgl_ctx))
        .filter(|&c| c != 0)
        .collect()
}

fn sync_view_subtree_gl_rects(root_view: usize) {
    let views = collect_view_subtree(root_view);
    for v in views {
        let cgl_ctxs = gl_contexts_for_view(v);
        if cgl_ctxs.is_empty() {
            continue;
        }
        if let Some((_win_id, x, y, w, h)) = view_window_and_x11_rect(v) {
            for cgl_ctx in cgl_ctxs {
                darwin_gui::opengl::cgl_update_view_rect(cgl_ctx as *mut c_void, x, y, w, h);
            }
        }
    }
}

fn sync_subtree_gl_hidden(root_view: usize) {
    let views = collect_view_subtree(root_view);
    for v in views {
        let cgl_ctxs = gl_contexts_for_view(v);
        if cgl_ctxs.is_empty() {
            continue;
        }
        let hidden = is_view_or_ancestor_hidden(v);
        for cgl_ctx in cgl_ctxs {
            darwin_gui::opengl::cgl_set_view_hidden(cgl_ctx as *mut c_void, hidden);
        }
    }
}

fn attach_subtree_to_window(root_view: usize, nswin: usize) {
    let views = collect_view_subtree(root_view);
    if views.is_empty() {
        return;
    }
    {
        let mut guard = VIEW_TO_WINDOW.lock().unwrap();
        let map = guard.get_or_insert_with(HashMap::new);
        for &v in &views {
            map.insert(v, nswin);
        }
    }
    let did_move_sel = sel_register_name(c"viewDidMoveToWindow".as_ptr());
    for &v in &views {
        let imp = resolve_macho_imp(v as *mut c_void, did_move_sel);
        if imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char) =
                unsafe { core::mem::transmute(imp) };
            f(v as *mut c_void, did_move_sel);
        }
    }
    for &v in &views {
        let cgl_ctxs = gl_contexts_for_view(v);
        if cgl_ctxs.is_empty() {
            continue;
        }
        if let Some((win_id, x, y, w, h)) = view_window_and_x11_rect(v) {
            let hidden = is_view_or_ancestor_hidden(v);
            for cgl_ctx in cgl_ctxs {
                darwin_gui::opengl::cgl_set_view_window(cgl_ctx as *mut c_void, win_id, x, y, w, h);
                darwin_gui::opengl::cgl_set_view_hidden(cgl_ctx as *mut c_void, hidden);
            }
        }
    }
}

fn detach_subtree_from_window(root_view: usize) {
    let views = collect_view_subtree(root_view);
    if views.is_empty() {
        return;
    }
    let had_win = {
        let mut guard = VIEW_TO_WINDOW.lock().unwrap();
        let mut any = false;
        if let Some(map) = guard.as_mut() {
            for &v in &views {
                if map.remove(&v).is_some() {
                    any = true;
                }
            }
        }
        any
    };
    for &v in &views {
        let cgl_ctxs = gl_contexts_for_view(v);
        for cgl_ctx in cgl_ctxs {
            darwin_gui::opengl::cgl_clear_drawable(cgl_ctx as *mut c_void);
        }
    }
    if had_win {
        let did_move_sel = sel_register_name(c"viewDidMoveToWindow".as_ptr());
        for &v in &views {
            let imp = resolve_macho_imp(v as *mut c_void, did_move_sel);
            if imp != 0 {
                let f: extern "C" fn(*mut c_void, *const c_char) =
                    unsafe { core::mem::transmute(imp) };
                f(v as *mut c_void, did_move_sel);
            }
        }
    }
}

fn add_subview_impl(superview: usize, subview: usize, positioning: Option<(isize, usize)>) {
    if superview == 0
        || subview == 0
        || superview == subview
        || is_objc_class(superview as *const c_void)
        || is_objc_class(subview as *const c_void)
    {
        return;
    }
    let old_super = {
        let mut guard = VIEW_TO_SUPER.lock().unwrap();
        let map = guard.get_or_insert_with(HashMap::new);
        let prev = map.get(&subview).copied();
        map.insert(subview, superview);
        prev
    };
    if let Some(prev) = old_super {
        if prev != 0 && prev != superview {
            if let Some(vec) = VIEW_SUBVIEWS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.get_mut(&prev))
            {
                vec.retain(|&v| v != subview);
            }
        }
    }
    {
        let mut guard = VIEW_SUBVIEWS.lock().unwrap();
        let map = guard.get_or_insert_with(HashMap::new);
        let vec = map.entry(superview).or_insert_with(Vec::new);
        vec.retain(|&v| v != subview);
        match positioning {
            Some((place, other_view)) => {
                if other_view != 0 {
                    if let Some(pos) = vec.iter().position(|&v| v == other_view) {
                        let insert_idx = if place < 0 { pos } else { pos + 1 };
                        vec.insert(insert_idx, subview);
                    } else {
                        vec.push(subview);
                    }
                } else if place < 0 {
                    vec.insert(0, subview);
                } else {
                    vec.push(subview);
                }
            }
            None => vec.push(subview),
        }
    }
    if let Some(win) = view_owning_window(superview) {
        attach_subtree_to_window(subview, win);
    } else {
        detach_subtree_from_window(subview);
    }
}

fn remove_from_superview_impl(view: usize) {
    if view == 0 || is_objc_class(view as *const c_void) {
        return;
    }
    let old_super = VIEW_TO_SUPER
        .lock()
        .unwrap()
        .as_mut()
        .and_then(|m| m.remove(&view));
    if let Some(sup) = old_super {
        if let Some(vec) = VIEW_SUBVIEWS
            .lock()
            .unwrap()
            .as_mut()
            .and_then(|m| m.get_mut(&sup))
        {
            vec.retain(|&v| v != view);
        }
    }
    detach_subtree_from_window(view);
}

fn retain_nsgl_object(obj: *mut c_void) -> bool {
    let addr = obj as usize;
    if !is_valid_ptr(addr) || ACTIVE_NSGL_OBJECTS.load(Ordering::Acquire) == 0 {
        return false;
    }
    {
        let mut guard = OPENGL_PIXEL_FORMATS.lock().unwrap();
        if let Some(st) = guard.as_mut().and_then(|m| m.get_mut(&addr)) {
            st.objc_refcount = st.objc_refcount.saturating_add(1);
            return true;
        }
    }
    {
        let mut guard = OPENGL_CONTEXTS.lock().unwrap();
        if let Some(st) = guard.as_mut().and_then(|m| m.get_mut(&addr)) {
            st.objc_refcount = st.objc_refcount.saturating_add(1);
            return true;
        }
    }
    false
}

fn release_nsgl_object(obj: *mut c_void) -> bool {
    let addr = obj as usize;
    if !is_valid_ptr(addr) || ACTIVE_NSGL_OBJECTS.load(Ordering::Acquire) == 0 {
        return false;
    }
    {
        let mut found = false;
        let mut should_dealloc = false;
        {
            let mut guard = OPENGL_PIXEL_FORMATS.lock().unwrap();
            if let Some(st) = guard.as_mut().and_then(|m| m.get_mut(&addr)) {
                found = true;
                if st.objc_refcount > 1 {
                    st.objc_refcount -= 1;
                } else if st.objc_refcount == 1 {
                    st.objc_refcount = 0;
                    should_dealloc = true;
                }
            }
        }
        if found {
            if should_dealloc {
                let send_fn: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
                    unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                send_fn(obj, sel_register_name(c"dealloc".as_ptr()));
            }
            return true;
        }
    }
    {
        let mut found = false;
        let mut should_dealloc = false;
        {
            let mut guard = OPENGL_CONTEXTS.lock().unwrap();
            if let Some(st) = guard.as_mut().and_then(|m| m.get_mut(&addr)) {
                found = true;
                if st.objc_refcount > 1 {
                    st.objc_refcount -= 1;
                } else if st.objc_refcount == 1 {
                    st.objc_refcount = 0;
                    should_dealloc = true;
                }
            }
        }
        if found {
            if should_dealloc {
                let send_fn: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
                    unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                send_fn(obj, sel_register_name(c"dealloc".as_ptr()));
            }
            return true;
        }
    }
    false
}

fn dealloc_nsgl_object(obj: *mut c_void) -> bool {
    let addr = obj as usize;
    if !is_valid_ptr(addr) || ACTIVE_NSGL_OBJECTS.load(Ordering::Acquire) == 0 {
        return false;
    }
    let ctx_st = OPENGL_CONTEXTS
        .lock()
        .unwrap()
        .as_mut()
        .and_then(|m| m.remove(&addr));
    if let Some(st) = ctx_st {
        ACTIVE_NSGL_OBJECTS.fetch_sub(1, Ordering::AcqRel);
        if st.view_obj != 0 {
            if let Some(vec) = VIEW_GL_CONTEXTS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.get_mut(&st.view_obj))
            {
                vec.retain(|&c| c != addr);
            }
        }
        CURRENT_NSGL_CONTEXT.with(|c| {
            if c.get() == addr {
                c.set(0);
            }
        });
        if st.cgl_ctx != 0 {
            if darwin_gui::opengl::cgl_get_current_context() as usize == st.cgl_ctx {
                darwin_gui::opengl::cgl_set_current_context(core::ptr::null_mut());
            }
            darwin_gui::opengl::cgl_clear_drawable(st.cgl_ctx as *mut c_void);
            darwin_gui::opengl::cgl_release_context(st.cgl_ctx as *mut c_void);
        }
        if st.pixel_format_obj != 0 {
            release_nsgl_object(st.pixel_format_obj as *mut c_void);
        }
        return true;
    }

    let pf_st = OPENGL_PIXEL_FORMATS
        .lock()
        .unwrap()
        .as_mut()
        .and_then(|m| m.remove(&addr));
    if let Some(st) = pf_st {
        ACTIVE_NSGL_OBJECTS.fetch_sub(1, Ordering::AcqRel);
        if st.cgl_pixfmt != 0 {
            darwin_gui::opengl::cgl_release_pixel_format(st.cgl_pixfmt as *mut c_void);
        }
        return true;
    }
    false
}

fn is_nsgl_context_receiver(obj: *const c_void) -> bool {
    if !is_valid_ptr(obj as usize) {
        return false;
    }
    let target = (&raw const OBJC_CLASS_NSOPENGLCONTEXT) as *const c_void;
    if obj == target {
        return true;
    }
    if OPENGL_CONTEXTS
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|m| m.contains_key(&(obj as usize)))
    {
        return true;
    }
    if objc_opt_is_kind_of_class(obj, target) != 0 {
        return true;
    }
    let mut cur = obj as *const MachOObjcClass;
    for _ in 0..16 {
        if !is_valid_ptr(cur as usize) {
            break;
        }
        if cur as *const c_void == target {
            return true;
        }
        let next = unsafe { (*cur).superclass };
        if next == cur {
            break;
        }
        cur = next;
    }
    false
}

fn is_nsgl_pixfmt_receiver(obj: *const c_void) -> bool {
    if !is_valid_ptr(obj as usize) {
        return false;
    }
    let target = (&raw const OBJC_CLASS_NSOPENGLPIXELFORMAT) as *const c_void;
    if obj == target {
        return true;
    }
    if OPENGL_PIXEL_FORMATS
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|m| m.contains_key(&(obj as usize)))
    {
        return true;
    }
    objc_opt_is_kind_of_class(obj, target) != 0
}

extern "C" fn objc_event_mouse_location(
    _self_obj: *mut c_void,
    _sel: *const c_char,
) -> darwin_gui::coregraphics::CGPoint {
    *LAST_SCREEN_MOUSE.lock().unwrap()
}

fn convert_point_impl(
    self_obj: *mut c_void,
    pt: darwin_gui::coregraphics::CGPoint,
    other_view: *mut c_void,
    to_other: bool,
) -> darwin_gui::coregraphics::CGPoint {
    if self_obj == other_view {
        return pt;
    }
    let (from_view, to_view) = if to_other {
        (self_obj as usize, other_view as usize)
    } else {
        (other_view as usize, self_obj as usize)
    };
    let win_from = if from_view != 0 {
        view_owning_window(from_view)
    } else {
        None
    };
    let win_to = if to_view != 0 {
        view_owning_window(to_view)
    } else {
        None
    };

    if from_view != 0 && to_view != 0 {
        let same_win = win_from.is_some() && win_from == win_to;
        if same_win && (view_has_superview(from_view) || view_has_superview(to_view)) {
            if let (Some((_, fx, fy, _fw, fh)), Some((_, tx, ty, _tw, th))) = (
                view_content_top_down_rect(from_view),
                view_content_top_down_rect(to_view),
            ) {
                let wx = fx + pt.x;
                let wy = if view_is_flipped(from_view as *mut c_void) {
                    fy + pt.y
                } else {
                    fy + (fh - pt.y)
                };
                let px = wx - tx;
                let py = if view_is_flipped(to_view as *mut c_void) {
                    wy - ty
                } else {
                    th - (wy - ty)
                };
                return darwin_gui::coregraphics::CGPoint { x: px, y: py };
            }
        }
        let self_flipped = view_is_flipped(self_obj);
        let other_flipped = view_is_flipped(other_view);
        if self_flipped != other_flipped {
            if let Some(h) = height_for_view(self_obj).or_else(|| height_for_view(other_view)) {
                return darwin_gui::coregraphics::CGPoint {
                    x: pt.x,
                    y: h - pt.y,
                };
            }
        }
        return pt;
    }

    // One side is nil (window base coordinates).
    if let Some(w) = win_from.or(win_to) {
        let win_h = window_frame_or_default(w).size.height;
        let (wx, wy) = if from_view == 0 {
            (pt.x, win_h - pt.y)
        } else if view_has_superview(from_view) {
            if let Some((_, fx, fy, _fw, fh)) = view_content_top_down_rect(from_view) {
                let flipped = view_is_flipped(from_view as *mut c_void);
                (fx + pt.x, if flipped { fy + pt.y } else { fy + (fh - pt.y) })
            } else {
                return pt;
            }
        } else {
            let h = height_for_view(from_view as *mut c_void).unwrap_or(win_h);
            let flipped = view_is_flipped(from_view as *mut c_void);
            (pt.x, if flipped { pt.y } else { h - pt.y })
        };

        if to_view == 0 {
            return darwin_gui::coregraphics::CGPoint {
                x: wx,
                y: win_h - wy,
            };
        } else if view_has_superview(to_view) {
            if let Some((_, tx, ty, _tw, th)) = view_content_top_down_rect(to_view) {
                let flipped = view_is_flipped(to_view as *mut c_void);
                return darwin_gui::coregraphics::CGPoint {
                    x: wx - tx,
                    y: if flipped { wy - ty } else { th - (wy - ty) },
                };
            }
        } else {
            let h = height_for_view(to_view as *mut c_void).unwrap_or(win_h);
            let flipped = view_is_flipped(to_view as *mut c_void);
            return darwin_gui::coregraphics::CGPoint {
                x: wx,
                y: if flipped { wy } else { h - wy },
            };
        }
    }
    pt
}

extern "C" fn objc_convert_point_to_view(
    self_obj: *mut c_void,
    _sel: *const c_char,
    pt: darwin_gui::coregraphics::CGPoint,
    other_view: *mut c_void,
) -> darwin_gui::coregraphics::CGPoint {
    convert_point_impl(self_obj, pt, other_view, true)
}

extern "C" fn objc_convert_point_from_view(
    self_obj: *mut c_void,
    _sel: *const c_char,
    pt: darwin_gui::coregraphics::CGPoint,
    other_view: *mut c_void,
) -> darwin_gui::coregraphics::CGPoint {
    convert_point_impl(self_obj, pt, other_view, false)
}

fn convert_rect_impl(
    self_obj: usize,
    rect: darwin_gui::coregraphics::CGRect,
    other_view: usize,
    to_other: bool,
) -> darwin_gui::coregraphics::CGRect {
    let rx = if rect.origin.x.is_finite() { rect.origin.x } else { 0.0 };
    let ry = if rect.origin.y.is_finite() { rect.origin.y } else { 0.0 };
    let rw = if rect.size.width.is_finite() { rect.size.width } else { 0.0 };
    let rh = if rect.size.height.is_finite() { rect.size.height } else { 0.0 };
    let clean = darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint { x: rx, y: ry },
        size: darwin_gui::coregraphics::CGSize { width: rw, height: rh },
    };
    if self_obj == other_view {
        return clean;
    }
    let (from_view, to_view) = if to_other {
        (self_obj, other_view)
    } else {
        (other_view, self_obj)
    };
    let win_from = if from_view != 0 {
        view_owning_window(from_view)
    } else {
        None
    };
    let win_to = if to_view != 0 {
        view_owning_window(to_view)
    } else {
        None
    };
    let Some(w) = win_from.or(win_to) else {
        if from_view != 0 && to_view != 0 {
            let f1 = view_is_flipped(from_view as *mut c_void);
            let f2 = view_is_flipped(to_view as *mut c_void);
            if f1 != f2 {
                if let Some(h) = height_for_view(from_view as *mut c_void)
                    .or_else(|| height_for_view(to_view as *mut c_void))
                {
                    return darwin_gui::coregraphics::CGRect {
                        origin: darwin_gui::coregraphics::CGPoint {
                            x: rx,
                            y: h - (ry + rh),
                        },
                        size: clean.size,
                    };
                }
            }
        }
        return clean;
    };

    let win_h = window_frame_or_default(w).size.height;
    let (wx, wy) = if from_view == 0 {
        (rx, win_h - (ry + rh))
    } else if view_has_superview(from_view) {
        if let Some((_, vx, vy, _vw, vh)) = view_content_top_down_rect(from_view) {
            let flipped = view_is_flipped(from_view as *mut c_void);
            (
                vx + rx,
                if flipped {
                    vy + ry
                } else {
                    vy + (vh - (ry + rh))
                },
            )
        } else {
            return clean;
        }
    } else {
        let vh = height_for_view(from_view as *mut c_void).unwrap_or(win_h);
        let flipped = view_is_flipped(from_view as *mut c_void);
        (rx, if flipped { ry } else { vh - (ry + rh) })
    };

    let (dx, dy) = if to_view == 0 {
        (wx, win_h - (wy + rh))
    } else if view_has_superview(to_view) {
        if let Some((_, ox, oy, _ow, oh)) = view_content_top_down_rect(to_view) {
            let flipped = view_is_flipped(to_view as *mut c_void);
            (
                wx - ox,
                if flipped {
                    wy - oy
                } else {
                    oh - (wy - oy + rh)
                },
            )
        } else {
            return clean;
        }
    } else {
        let oh = height_for_view(to_view as *mut c_void).unwrap_or(win_h);
        let flipped = view_is_flipped(to_view as *mut c_void);
        (wx, if flipped { wy } else { oh - (wy + rh) })
    };

    darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint { x: dx, y: dy },
        size: clean.size,
    }
}

thread_local! {
    static RESIZE_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn view_is_flipped_effective(view: usize) -> bool {
    if view == 0 || !is_valid_ptr(view) {
        return false;
    }
    let sel = sel_register_name(c"isFlipped".as_ptr());
    let imp = resolve_macho_imp(view as *mut c_void, sel);
    if imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char) -> u8 =
            unsafe { core::mem::transmute(imp) };
        return f(view as *mut c_void, sel) != 0;
    }
    NIB_VIEW_META
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&view))
        .is_some_and(|m| {
            m.class_name.contains("SplitView")
                || m.class_name.contains("ClipView")
                || m.class_name.contains("TableView")
                || m.class_name.contains("OutlineView")
        })
}

fn solve_container_layout(container: usize) {
    if container == 0 {
        return;
    }
    let children: Vec<usize> = VIEW_SUBVIEWS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&container).cloned())
        .unwrap_or_default();
    let cons = crate::layout::active_constraints_for_container(container, &children);
    if cons.is_empty() {
        return;
    }
    let container_size = WINDOW_FRAMES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&container).copied())
        .map(|r| r.size)
        .unwrap_or(darwin_gui::coregraphics::CGSize { width: 0.0, height: 0.0 });
    if container_size.width <= 0.0 || container_size.height <= 0.0 {
        return;
    }
    let flipped = view_is_flipped_effective(container);
    let mut changed: Vec<(usize, darwin_gui::coregraphics::CGSize, darwin_gui::coregraphics::CGSize)> = Vec::new();
    {
        let mut guard = WINDOW_FRAMES.lock().unwrap();
        let map = guard.get_or_insert_with(HashMap::new);
        let old_child_sizes: Vec<(usize, darwin_gui::coregraphics::CGSize)> = children
            .iter()
            .filter_map(|&ch| map.get(&ch).map(|r| (ch, r.size)))
            .collect();
        crate::layout::solve_constraints_auto_layout(container, container_size, flipped, &cons, map);
        for (ch, old_sz) in old_child_sizes {
            if let Some(nr) = map.get(&ch) {
                if (nr.size.width - old_sz.width).abs() > 0.25
                    || (nr.size.height - old_sz.height).abs() > 0.25
                {
                    changed.push((ch, old_sz, nr.size));
                }
            }
        }
    }
    for (ch, old_sz, new_sz) in changed {
        propagate_view_resize(ch, old_sz, new_sz);
    }
}

fn default_resize_subviews(
    view: usize,
    old_size: darwin_gui::coregraphics::CGSize,
    new_size: darwin_gui::coregraphics::CGSize,
) {
    let props = crate::layout::get_view_layout_props(view);
    let children: Vec<usize> = VIEW_SUBVIEWS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&view).cloned())
        .unwrap_or_default();
    if children.is_empty() {
        return;
    }
    let mut resized_children: Vec<(usize, darwin_gui::coregraphics::CGSize, darwin_gui::coregraphics::CGSize)> =
        Vec::new();
    let is_scroll = NIB_VIEW_META
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&view))
        .is_some_and(|m| m.class_name.contains("ScrollView"));
    if props.autoresizes_subviews && old_size.width > 0.5 && old_size.height > 0.5 {
        let mut guard = WINDOW_FRAMES.lock().unwrap();
        let map = guard.get_or_insert_with(HashMap::new);
        for &ch in &children {
            if is_scroll {
                let is_clip = NIB_VIEW_META
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&ch))
                    .is_some_and(|m| m.class_name.contains("ClipView"));
                if is_clip {
                    if let Some(old_rect) = map.get(&ch).copied() {
                        let new_rect = darwin_gui::coregraphics::CGRect {
                            origin: old_rect.origin,
                            size: darwin_gui::coregraphics::CGSize {
                                width: (new_size.width - old_rect.origin.x * 2.0).max(0.0),
                                height: (new_size.height - old_rect.origin.y * 2.0).max(0.0),
                            },
                        };
                        map.insert(ch, new_rect);
                        if (new_rect.size.width - old_rect.size.width).abs() > 0.25
                            || (new_rect.size.height - old_rect.size.height).abs() > 0.25
                        {
                            resized_children.push((ch, old_rect.size, new_rect.size));
                        }
                        continue;
                    }
                }
            }
            let cprops = crate::layout::get_view_layout_props(ch);
            if !cprops.translates_autoresizing_mask {
                continue;
            }
            if cprops.autoresizing_mask == 0 {
                continue;
            }
            if let Some(old_rect) = map.get(&ch).copied() {
                let new_rect = crate::layout::autoresizing_resize_rect(
                    old_rect,
                    old_size,
                    new_size,
                    cprops.autoresizing_mask,
                );
                map.insert(ch, new_rect);
                if (new_rect.size.width - old_rect.size.width).abs() > 0.25
                    || (new_rect.size.height - old_rect.size.height).abs() > 0.25
                {
                    resized_children.push((ch, old_rect.size, new_rect.size));
                }
            }
        }
    }
    for (ch, old_ch, new_ch) in resized_children {
        propagate_view_resize(ch, old_ch, new_ch);
    }
    solve_container_layout(view);
}

fn propagate_view_resize(
    view: usize,
    old_size: darwin_gui::coregraphics::CGSize,
    new_size: darwin_gui::coregraphics::CGSize,
) {
    if view == 0 || !is_valid_ptr(view) {
        return;
    }
    if (old_size.width - new_size.width).abs() < 0.25
        && (old_size.height - new_size.height).abs() < 0.25
    {
        return;
    }
    let depth = RESIZE_DEPTH.with(|d| d.get());
    if depth >= 12 {
        return;
    }
    RESIZE_DEPTH.with(|d| d.set(depth + 1));

    let is_split = NIB_VIEW_META
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&view))
        .is_some_and(|m| m.class_name.contains("SplitView"));

    let mut handled_by_guest = false;
    if is_split {
        let del = WINDOW_DELEGATES
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&view).copied())
            .unwrap_or(0);
        if del != 0 && is_valid_ptr(del) {
            let sel = sel_register_name(c"splitView:resizeSubviewsWithOldSize:".as_ptr());
            let imp = resolve_macho_imp(del as *mut c_void, sel);
            if imp != 0 {
                let f: extern "C" fn(
                    *mut c_void,
                    *const c_char,
                    *mut c_void,
                    darwin_gui::coregraphics::CGSize,
                ) = unsafe { core::mem::transmute(imp) };
                f(del as *mut c_void, sel, view as *mut c_void, old_size);
                handled_by_guest = true;
            }
        }
    }
    if !handled_by_guest {
        let sel = sel_register_name(c"resizeSubviewsWithOldSize:".as_ptr());
        let imp = resolve_macho_imp(view as *mut c_void, sel);
        if imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, darwin_gui::coregraphics::CGSize) =
                unsafe { core::mem::transmute(imp) };
            f(view as *mut c_void, sel, old_size);
            handled_by_guest = true;
        }
    }
    if !handled_by_guest {
        default_resize_subviews(view, old_size, new_size);
    }

    RESIZE_DEPTH.with(|d| d.set(depth));
}

extern "C" fn objc_resize_subviews_with_old_size(
    self_obj: *mut c_void,
    _sel: *const c_char,
    old_size: darwin_gui::coregraphics::CGSize,
) {
    if self_obj.is_null() || is_objc_class(self_obj) {
        return;
    }
    let new_size = WINDOW_FRAMES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(self_obj as usize)).copied())
        .map(|r| r.size)
        .unwrap_or(old_size);
    default_resize_subviews(self_obj as usize, old_size, new_size);
}

extern "C" fn objc_resize_with_old_superview_size(
    self_obj: *mut c_void,
    _sel: *const c_char,
    old_super: darwin_gui::coregraphics::CGSize,
) {
    if self_obj.is_null() || is_objc_class(self_obj) {
        return;
    }
    let v = self_obj as usize;
    let sup = VIEW_TO_SUPER
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&v).copied())
        .unwrap_or(0);
    if sup == 0 {
        return;
    }
    let props = crate::layout::get_view_layout_props(v);
    if !props.translates_autoresizing_mask || props.autoresizing_mask == 0 {
        return;
    }
    let (new_super, old_rect) = {
        let g = WINDOW_FRAMES.lock().unwrap();
        let Some(map) = g.as_ref() else { return };
        let Some(sr) = map.get(&sup).copied() else { return };
        let Some(cr) = map.get(&v).copied() else { return };
        (sr.size, cr)
    };
    let new_rect = crate::layout::autoresizing_resize_rect(
        old_rect,
        old_super,
        new_super,
        props.autoresizing_mask,
    );
    WINDOW_FRAMES
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(v, new_rect);
    if (new_rect.size.width - old_rect.size.width).abs() > 0.25
        || (new_rect.size.height - old_rect.size.height).abs() > 0.25
    {
        propagate_view_resize(v, old_rect.size, new_rect.size);
    }
}

extern "C" fn objc_constraint_constant(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    if self_obj.is_null() || is_objc_class(self_obj) {
        return 0.0;
    }
    crate::layout::get_constraint(self_obj as usize)
        .map(|c| c.constant)
        .unwrap_or(0.0)
}

extern "C" fn objc_set_frame_size(
    self_obj: *mut c_void,
    _sel: *const c_char,
    size: darwin_gui::coregraphics::CGSize,
) {
    if self_obj.is_null() || is_objc_class(self_obj) {
        return;
    }
    let w = if size.width.is_finite() {
        size.width.clamp(0.0, 16384.0)
    } else {
        0.0
    };
    let h = if size.height.is_finite() {
        size.height.clamp(0.0, 16384.0)
    } else {
        0.0
    };
    let old_size = {
        let mut guard = WINDOW_FRAMES.lock().unwrap();
        let map = guard.get_or_insert_with(HashMap::new);
        let prev = map.get(&(self_obj as usize)).map(|r| r.size);
        let entry = map
            .entry(self_obj as usize)
            .or_insert(darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                size: darwin_gui::coregraphics::CGSize {
                    width: w,
                    height: h,
                },
            });
        entry.size.width = w;
        entry.size.height = h;
        prev
    };
    if let Some(prev) = old_size {
        propagate_view_resize(
            self_obj as usize,
            prev,
            darwin_gui::coregraphics::CGSize { width: w, height: h },
        );
    }
    sync_view_subtree_gl_rects(self_obj as usize);
}

extern "C" fn objc_set_frame_origin(
    self_obj: *mut c_void,
    _sel: *const c_char,
    origin: darwin_gui::coregraphics::CGPoint,
) {
    if self_obj.is_null() || is_objc_class(self_obj) {
        return;
    }
    let x = if origin.x.is_finite() { origin.x } else { 0.0 };
    let y = if origin.y.is_finite() { origin.y } else { 0.0 };
    let updated = {
        let mut guard = WINDOW_FRAMES.lock().unwrap();
        let map = guard.get_or_insert_with(HashMap::new);
        let entry = map
            .entry(self_obj as usize)
            .or_insert(darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x, y },
                size: darwin_gui::coregraphics::CGSize {
                    width: 0.0,
                    height: 0.0,
                },
            });
        entry.origin.x = x;
        entry.origin.y = y;
        *entry
    };
    if let Some(wid) = win_id_for_window(self_obj as usize) {
        let inset = darwin_gui::x11_backend::window_top_inset(wid);
        let (x11_x, x11_y) = cocoa_rect_to_x11_pos(updated, inset);
        darwin_gui::x11_backend::set_window_frame(
            wid,
            x11_x,
            x11_y,
            updated.size.width.max(1.0) as u32,
            updated.size.height.max(1.0) as u32,
        );
    }
    sync_view_subtree_gl_rects(self_obj as usize);
}

extern "C" fn objc_dragging_location(
    _self_obj: *mut c_void,
    _sel: *const c_char,
) -> darwin_gui::coregraphics::CGPoint {
    ACTIVE_DRAG
        .lock()
        .unwrap()
        .as_ref()
        .map(|d| d.location_in_window)
        .unwrap_or(darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 })
}

extern "C" fn objc_image_size(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> darwin_gui::coregraphics::CGSize {
    IMAGE_SIZES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(self_obj as usize)).copied())
        .unwrap_or(darwin_gui::coregraphics::CGSize {
            width: 32.0,
            height: 32.0,
        })
}

fn current_cf_absolute_time() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64() - NSDATE_EPOCH_OFFSET)
        .unwrap_or(0.0)
}

fn ns_date_abs_time(obj: usize) -> Option<f64> {
    if obj == 0 {
        return None;
    }
    if obj == (&raw const NSDATE_DISTANT_FUTURE_SINGLETON) as usize {
        return Some(NSDATE_DISTANT_FUTURE);
    }
    if obj == (&raw const NSDATE_DISTANT_PAST_SINGLETON) as usize {
        return Some(NSDATE_DISTANT_PAST);
    }
    if let Some(t) = NSDATES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&obj).copied())
    {
        return Some(t);
    }
    if is_valid_ptr(obj)
        && cf::cf_get_type_id(obj as *const c_void) == cf::cf_date_get_type_id()
    {
        return Some(cf::cf_date_get_absolute_time(obj as *const c_void));
    }
    None
}

fn ns_date_to_timeout_secs(date_obj: usize) -> f64 {
    let Some(target) = ns_date_abs_time(date_obj) else {
        return 0.0;
    };
    let delta = target - current_cf_absolute_time();
    if delta.is_finite() && delta > 0.0 {
        delta
    } else {
        0.0
    }
}

fn alloc_ns_date_with_abs_time(cls_hint: *mut c_void, abs_time: f64) -> *mut c_void {
    let cls = if !cls_hint.is_null() && is_objc_class(cls_hint) {
        cls_hint
    } else {
        (&raw const OBJC_CLASS_NSDATE) as *mut c_void
    };
    let obj = objc_alloc(cls);
    if !obj.is_null() {
        NSDATES
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(obj as usize, abs_time);
    }
    obj
}

fn is_ns_date_receiver(obj: *const c_void) -> bool {
    if !is_valid_ptr(obj as usize) {
        return false;
    }
    let target = (&raw const OBJC_CLASS_NSDATE) as *const c_void;
    if obj == target
        || obj as usize == (&raw const NSDATE_DISTANT_FUTURE_SINGLETON) as usize
        || obj as usize == (&raw const NSDATE_DISTANT_PAST_SINGLETON) as usize
    {
        return true;
    }
    if NSDATES
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|m| m.contains_key(&(obj as usize)))
    {
        return true;
    }
    objc_opt_is_kind_of_class(obj, target) != 0
}

fn is_ns_runloop_receiver(obj: *const c_void) -> bool {
    if !is_valid_ptr(obj as usize) {
        return false;
    }
    let target = (&raw const OBJC_CLASS_NSRUNLOOP) as *const c_void;
    if obj == target {
        return true;
    }
    if NSRUNLOOPS
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|m| m.contains_key(&(obj as usize)))
    {
        return true;
    }
    objc_opt_is_kind_of_class(obj, target) != 0
}

fn main_ns_runloop() -> *mut c_void {
    let cached = MAIN_NSRUNLOOP.load(Ordering::Acquire);
    if cached != 0 {
        return cached as *mut c_void;
    }
    let obj = objc_alloc((&raw const OBJC_CLASS_NSRUNLOOP) as *mut c_void);
    if obj.is_null() {
        return core::ptr::null_mut();
    }
    let cf_rl = cf::cf_run_loop_get_main() as usize;
    NSRUNLOOPS
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(obj as usize, cf_rl);
    match MAIN_NSRUNLOOP.compare_exchange(0, obj as usize, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => obj,
        Err(existing) => existing as *mut c_void,
    }
}

fn current_ns_runloop() -> *mut c_void {
    if cf::is_main_thread() {
        return main_ns_runloop();
    }
    THREAD_NSRUNLOOP.with(|slot| {
        let existing = slot.get();
        if existing != 0 {
            return existing as *mut c_void;
        }
        let obj = objc_alloc((&raw const OBJC_CLASS_NSRUNLOOP) as *mut c_void);
        if obj.is_null() {
            return core::ptr::null_mut();
        }
        let cf_rl = cf::cf_run_loop_get_current() as usize;
        NSRUNLOOPS
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(obj as usize, cf_rl);
        slot.set(obj as usize);
        obj
    })
}

fn cf_runloop_for_nsrunloop(obj: *mut c_void) -> *mut c_void {
    if !obj.is_null() {
        if let Some(rl) = NSRUNLOOPS
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(obj as usize)).copied())
        {
            if rl != 0 {
                return rl as *mut c_void;
            }
        }
    }
    cf::cf_run_loop_get_current()
}

extern "C" fn objc_date_with_time_interval_since_now(
    self_obj: *mut c_void,
    _sel: *const c_char,
    secs: f64,
) -> *mut c_void {
    alloc_ns_date_with_abs_time(self_obj, current_cf_absolute_time() + secs)
}

extern "C" fn objc_init_with_time_interval_since_now(
    self_obj: *mut c_void,
    _sel: *const c_char,
    secs: f64,
) -> *mut c_void {
    if !self_obj.is_null() && !is_objc_class(self_obj) {
        NSDATES
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(self_obj as usize, current_cf_absolute_time() + secs);
    }
    self_obj
}

extern "C" fn objc_date_with_time_interval_since_ref(
    self_obj: *mut c_void,
    _sel: *const c_char,
    secs: f64,
) -> *mut c_void {
    alloc_ns_date_with_abs_time(self_obj, secs)
}

extern "C" fn objc_init_with_time_interval_since_ref(
    self_obj: *mut c_void,
    _sel: *const c_char,
    secs: f64,
) -> *mut c_void {
    if !self_obj.is_null() && !is_objc_class(self_obj) {
        NSDATES
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(self_obj as usize, secs);
    }
    self_obj
}

extern "C" fn objc_date_with_time_interval_since_1970(
    self_obj: *mut c_void,
    _sel: *const c_char,
    secs: f64,
) -> *mut c_void {
    alloc_ns_date_with_abs_time(self_obj, secs - NSDATE_EPOCH_OFFSET)
}

extern "C" fn objc_init_with_time_interval_since_1970(
    self_obj: *mut c_void,
    _sel: *const c_char,
    secs: f64,
) -> *mut c_void {
    if !self_obj.is_null() && !is_objc_class(self_obj) {
        NSDATES
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(self_obj as usize, secs - NSDATE_EPOCH_OFFSET);
    }
    self_obj
}

extern "C" fn objc_date_with_time_interval_since_date(
    self_obj: *mut c_void,
    _sel: *const c_char,
    secs: f64,
    since_date: *mut c_void,
) -> *mut c_void {
    let base = ns_date_abs_time(since_date as usize).unwrap_or_else(current_cf_absolute_time);
    alloc_ns_date_with_abs_time(self_obj, base + secs)
}

extern "C" fn objc_init_with_time_interval_since_date(
    self_obj: *mut c_void,
    _sel: *const c_char,
    secs: f64,
    since_date: *mut c_void,
) -> *mut c_void {
    if !self_obj.is_null() && !is_objc_class(self_obj) {
        let base = ns_date_abs_time(since_date as usize).unwrap_or_else(current_cf_absolute_time);
        NSDATES
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(self_obj as usize, base + secs);
    }
    self_obj
}

extern "C" fn objc_time_interval_since_now(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    ns_date_abs_time(self_obj as usize)
        .map(|t| t - current_cf_absolute_time())
        .unwrap_or(0.0)
}

extern "C" fn objc_time_interval_since_ref(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    if is_objc_class(self_obj) {
        current_cf_absolute_time()
    } else {
        ns_date_abs_time(self_obj as usize).unwrap_or(0.0)
    }
}

extern "C" fn objc_time_interval_since_1970(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    ns_date_abs_time(self_obj as usize)
        .map(|t| t + NSDATE_EPOCH_OFFSET)
        .unwrap_or(0.0)
}

extern "C" fn objc_time_interval_since_date(
    self_obj: *mut c_void,
    _sel: *const c_char,
    other: *mut c_void,
) -> f64 {
    match (
        ns_date_abs_time(self_obj as usize),
        ns_date_abs_time(other as usize),
    ) {
        (Some(a), Some(b)) => a - b,
        _ => 0.0,
    }
}

pub extern "C" fn objc_system_uptime(_self: *mut c_void, _sel: *const c_char) -> f64 {
    static BOOT: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let start = BOOT.get_or_init(std::time::Instant::now);
    // Start from a realistic non-zero uptime (1000s) so deltas and > 0 checks both behave like macOS.
    1000.0 + start.elapsed().as_secs_f64()
}

fn read_ns_number_f64(obj: *mut c_void) -> Option<f64> {
    if obj.is_null() || is_objc_class(obj) {
        return None;
    }
    let mut out_f64: f64 = 0.0;
    if cf::cf_number_get_value(obj, 13, (&raw mut out_f64) as *mut c_void) != 0 {
        return Some(out_f64);
    }
    let isa = unsafe { *(obj as *const usize) };
    if isa == (&raw const crate::objc_extra::OBJC_CLASS_NSCONSTANTDOUBLENUMBER) as usize {
        return Some(unsafe { *((obj as *const u8).add(8) as *const f64) });
    }
    if isa == (&raw const crate::objc_extra::OBJC_CLASS_NSCONSTANTFLOATNUMBER) as usize {
        return Some(unsafe { *((obj as *const u8).add(8) as *const f32) } as f64);
    }
    if isa == (&raw const OBJC_CLASS_NSCONSTANTINTNUM) as usize {
        return Some(unsafe { *((obj as *const u8).add(16) as *const i64) } as f64);
    }
    if let Some(s) = cf::read_cf_string(obj) {
        if let Ok(v) = s.trim().parse::<f64>() {
            return Some(v);
        }
    }
    None
}

extern "C" fn objc_number_double_value(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    read_ns_number_f64(self_obj).unwrap_or(0.0)
}

extern "C" fn objc_number_float_value(self_obj: *mut c_void, _sel: *const c_char) -> f32 {
    read_ns_number_f64(self_obj).unwrap_or(0.0) as f32
}

extern "C" fn objc_system_font_size_for_control_size(
    _self_obj: *mut c_void,
    _sel: *const c_char,
    control_size: usize,
) -> f64 {
    match control_size {
        1 => 11.0, // NSControlSizeSmall
        2 => 9.0,  // NSControlSizeMini
        3 => 16.0, // NSControlSizeLarge
        _ => 13.0, // NSControlSizeRegular
    }
}

extern "C" fn objc_scroller_width(
    _self_obj: *mut c_void,
    _sel: *const c_char,
    control_size: usize,
    _style: usize,
) -> f64 {
    if control_size == 1 { 11.0 } else { 15.0 }
}

extern "C" fn objc_view_content_size(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> darwin_gui::coregraphics::CGSize {
    WINDOW_FRAMES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(self_obj as usize)).copied())
        .map(|r| r.size)
        .unwrap_or(darwin_gui::coregraphics::CGSize { width: 0.0, height: 0.0 })
}

extern "C" fn objc_intrinsic_content_size(
    _self_obj: *mut c_void,
    _sel: *const c_char,
) -> darwin_gui::coregraphics::CGSize {
    // NSViewNoIntrinsicMetric = -1.0
    darwin_gui::coregraphics::CGSize { width: -1.0, height: -1.0 }
}

extern "C" fn objc_set_time_range_imp(
    self_obj: *mut c_void,
    _sel: *const c_char,
    range: crate::media::CMTimeRange,
) {
    crate::avfoundation::av_set_time_range(self_obj as usize, range);
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NsRangeAbi {
    location: usize,
    length: usize,
}

extern "C" fn objc_string_range_of_string(
    self_obj: *mut c_void,
    sel: *const c_char,
    needle: *mut c_void,
    options: usize,
) -> NsRangeAbi {
    const NS_NOT_FOUND: usize = 0x7fff_ffff_ffff_ffff;
    let Some(hay) = cf::read_cf_string(self_obj) else {
        return NsRangeAbi { location: NS_NOT_FOUND, length: 0 };
    };
    let Some(sub) = cf::read_cf_string(needle) else {
        return NsRangeAbi { location: NS_NOT_FOUND, length: 0 };
    };
    if sub.is_empty() {
        return NsRangeAbi { location: NS_NOT_FOUND, length: 0 };
    }
    let case_insensitive = sel_str(sel) == "rangeOfString:options:" && (options & 1) != 0;
    let found_byte = if case_insensitive {
        hay.to_lowercase().find(&sub.to_lowercase())
    } else {
        hay.find(&sub)
    };
    if let Some(byte_idx) = found_byte {
        let utf16_loc = hay[..byte_idx].encode_utf16().count();
        let utf16_len = sub.encode_utf16().count();
        NsRangeAbi { location: utf16_loc, length: utf16_len }
    } else {
        NsRangeAbi { location: NS_NOT_FOUND, length: 0 }
    }
}

#[inline]
fn builtin_float_imp(sname: &str) -> usize {
    match sname {
        "rangeOfString:" | "rangeOfString:options:" => {
            objc_string_range_of_string as *const () as usize
        }
        "backingScaleFactor" | "contentsScale" | "userSpaceScaleFactor" | "alphaValue" | "dividerThickness" => {
            objc_return_one_f64 as *const () as usize
        }
        "constant" => objc_constraint_constant as *const () as usize,
        "doubleValue" => objc_number_double_value as *const () as usize,
        "floatValue" => objc_number_float_value as *const () as usize,
        "systemFontSizeForControlSize:" => {
            objc_system_font_size_for_control_size as *const () as usize
        }
        "scrollerWidthForControlSize:scrollerStyle:" => {
            objc_scroller_width as *const () as usize
        }
        "contentSize" | "fittingSize" => objc_view_content_size as *const () as usize,
        "naturalSize" | "presentationSize" => crate::avfoundation::av_track_natural_size as *const () as usize,
        "nominalFrameRate" => crate::avfoundation::av_track_nominal_frame_rate as *const () as usize,
        "setTimeRange:" => objc_set_time_range_imp as *const () as usize,
        "intrinsicContentSize" => objc_intrinsic_content_size as *const () as usize,
        "decodeDoubleForKey:" => objc_decode_double_for_key as *const () as usize,
        "decodeFloatForKey:" => objc_decode_float_for_key as *const () as usize,
        "systemUptime" => objc_system_uptime as *const () as usize,
        "convertSizeToBacking:"
        | "convertSizeFromBacking:"
        | "convertPointToBacking:"
        | "convertPointFromBacking:" => objc_identity_cgsize as *const () as usize,
        "locationInWindow" => objc_event_location_in_window as *const () as usize,
        "mouseLocation" => objc_event_mouse_location as *const () as usize,
        "draggingLocation" => objc_dragging_location as *const () as usize,
        "size" => objc_image_size as *const () as usize,
        "deltaY" | "scrollingDeltaY" => objc_event_delta_y as *const () as usize,
        "deltaX" | "scrollingDeltaX" => objc_event_delta_zero as *const () as usize,
        "timestamp" => objc_event_timestamp as *const () as usize,
        "convertPoint:toView:" => objc_convert_point_to_view as *const () as usize,
        "convertPoint:fromView:" => objc_convert_point_from_view as *const () as usize,
        "setFrameSize:" => objc_set_frame_size as *const () as usize,
        "setFrameOrigin:" => objc_set_frame_origin as *const () as usize,
        "resizeSubviewsWithOldSize:" => objc_resize_subviews_with_old_size as *const () as usize,
        "resizeWithOldSuperviewSize:" => objc_resize_with_old_superview_size as *const () as usize,
        "dateWithTimeIntervalSinceNow:" => {
            objc_date_with_time_interval_since_now as *const () as usize
        }
        "initWithTimeIntervalSinceNow:" => {
            objc_init_with_time_interval_since_now as *const () as usize
        }
        "dateWithTimeIntervalSinceReferenceDate:" => {
            objc_date_with_time_interval_since_ref as *const () as usize
        }
        "initWithTimeIntervalSinceReferenceDate:" => {
            objc_init_with_time_interval_since_ref as *const () as usize
        }
        "dateWithTimeIntervalSince1970:" => {
            objc_date_with_time_interval_since_1970 as *const () as usize
        }
        "initWithTimeIntervalSince1970:" => {
            objc_init_with_time_interval_since_1970 as *const () as usize
        }
        "dateWithTimeInterval:sinceDate:" => {
            objc_date_with_time_interval_since_date as *const () as usize
        }
        "initWithTimeInterval:sinceDate:" => {
            objc_init_with_time_interval_since_date as *const () as usize
        }
        "timeIntervalSinceNow" => objc_time_interval_since_now as *const () as usize,
        "timeIntervalSinceReferenceDate" => objc_time_interval_since_ref as *const () as usize,
        "timeIntervalSince1970" => objc_time_interval_since_1970 as *const () as usize,
        "timeIntervalSinceDate:" => objc_time_interval_since_date as *const () as usize,
        "systemFontOfSize:"
        | "userFontOfSize:"
        | "labelFontOfSize:"
        | "menuFontOfSize:"
        | "menuBarFontOfSize:"
        | "titleBarFontOfSize:"
        | "toolTipsFontOfSize:"
        | "controlContentFontOfSize:"
        | "messageFontOfSize:" => objc_nsfont_system as *const () as usize,
        "systemFontOfSize:weight:" => objc_nsfont_system_weight as *const () as usize,
        "boldSystemFontOfSize:" => objc_nsfont_bold_system as *const () as usize,
        "monospacedSystemFontOfSize:weight:"
        | "monospacedDigitSystemFontOfSize:weight:" => objc_nsfont_mono as *const () as usize,
        "userFixedPitchFontOfSize:" => objc_nsfont_mono_simple as *const () as usize,
        "fontWithName:size:" => objc_nsfont_with_name_size as *const () as usize,
        "fontWithDescriptor:size:" => objc_nsfont_with_desc_size as *const () as usize,
        "fontWithSize:" => objc_nsfont_copy_with_size as *const () as usize,
        "systemFontSize" => objc_nsfont_system_size as *const () as usize,
        "smallSystemFontSize" => objc_nsfont_small_size as *const () as usize,
        "labelFontSize" => objc_nsfont_label_size as *const () as usize,
        "pointSize" => objc_nsfont_point_size as *const () as usize,
        "ascender" => objc_nsfont_ascender as *const () as usize,
        "descender" => objc_nsfont_descender as *const () as usize,
        "leading" => objc_nsfont_leading as *const () as usize,
        "capHeight" => objc_nsfont_cap_height as *const () as usize,
        "xHeight" => objc_nsfont_x_height as *const () as usize,
        "underlinePosition" => objc_nsfont_underline_pos as *const () as usize,
        "underlineThickness" => objc_nsfont_underline_thick as *const () as usize,
        "italicAngle" => objc_nsfont_italic_angle as *const () as usize,
        _ => 0,
    }
}

extern "C" fn resolve_macho_imp(self_obj: *mut c_void, sel: *const c_char) -> usize {
    let saddr = self_obj as usize;
    if !is_valid_ptr(saddr) || sel.is_null() {
        return 0;
    }
    let sname = sel_str(sel);
    if sname.is_empty() {
        return 0;
    }
    let cls = unsafe { *(self_obj as *const *const MachOObjcClass) };
    let imp = lookup_imp_from_class(cls, sname);
    if let Some(filter) = trace_sel_filter() {
        if filter.iter().any(|f| f == sname || f == "*") {
            eprintln!(
                "[macrun-sel] -[{} {sname}] self=0x{saddr:x} -> {}",
                obj_class_label(self_obj),
                if imp != 0 { "guest" } else { "builtin" }
            );
        }
    }
    if imp != 0 {
        return imp;
    }
    builtin_float_imp(sname)
}

extern "C" fn resolve_macho_super_imp(sup: *const MachOObjcSuper, sel: *const c_char) -> usize {
    if !is_valid_ptr(sup as usize) || sel.is_null() {
        return 0;
    }
    let sname = sel_str(sel);
    if sname.is_empty() {
        return 0;
    }
    let cur_cls = unsafe { (*sup).current_class };
    if !is_valid_ptr(cur_cls as usize) {
        return 0;
    }
    let super_cls = unsafe { (*cur_cls).superclass };
    let imp = lookup_imp_from_class(super_cls, sname);
    if imp != 0 {
        return imp;
    }
    builtin_float_imp(sname)
}

/// Register-preserving x86_64 `objc_msgSend` trampoline.
/// Tail-jumps to real compiled Mach-O `IMP`s with all GPRs, XMMs, and stack arguments intact,
/// falling back to `objc_msg_send_builtin` for AppKit/Foundation built-in classes.
#[unsafe(naked)]
pub unsafe extern "C" fn objc_msg_send() {
    core::arch::naked_asm!(
        "test rdi, rdi",
        "jz 3f",
        "sub rsp, 184",
        "mov [rsp + 0], rdi",
        "mov [rsp + 8], rsi",
        "mov [rsp + 16], rdx",
        "mov [rsp + 24], rcx",
        "mov [rsp + 32], r8",
        "mov [rsp + 40], r9",
        "movaps [rsp + 48], xmm0",
        "movaps [rsp + 64], xmm1",
        "movaps [rsp + 80], xmm2",
        "movaps [rsp + 96], xmm3",
        "movaps [rsp + 112], xmm4",
        "movaps [rsp + 128], xmm5",
        "movaps [rsp + 144], xmm6",
        "movaps [rsp + 160], xmm7",
        "call {resolve}",
        "movaps xmm7, [rsp + 160]",
        "movaps xmm6, [rsp + 144]",
        "movaps xmm5, [rsp + 128]",
        "movaps xmm4, [rsp + 112]",
        "movaps xmm3, [rsp + 96]",
        "movaps xmm2, [rsp + 80]",
        "movaps xmm1, [rsp + 64]",
        "movaps xmm0, [rsp + 48]",
        "mov r9, [rsp + 40]",
        "mov r8, [rsp + 32]",
        "mov rcx, [rsp + 24]",
        "mov rdx, [rsp + 16]",
        "mov rsi, [rsp + 8]",
        "mov rdi, [rsp + 0]",
        "add rsp, 184",
        "test rax, rax",
        "jz 2f",
        "jmp rax",
        "2:",
        "jmp {builtin}",
        "3:",
        "xor eax, eax",
        "xor edx, edx",
        "pxor xmm0, xmm0",
        "pxor xmm1, xmm1",
        "ret",
        resolve = sym resolve_macho_imp,
        builtin = sym objc_msg_send_builtin,
    );
}

/// Register-preserving x86_64 `objc_msgSendSuper2` trampoline.
#[unsafe(naked)]
pub unsafe extern "C" fn objc_msg_send_super2() {
    core::arch::naked_asm!(
        "test rdi, rdi",
        "jz 3f",
        "sub rsp, 184",
        "mov [rsp + 0], rdi",
        "mov [rsp + 8], rsi",
        "mov [rsp + 16], rdx",
        "mov [rsp + 24], rcx",
        "mov [rsp + 32], r8",
        "mov [rsp + 40], r9",
        "movaps [rsp + 48], xmm0",
        "movaps [rsp + 64], xmm1",
        "movaps [rsp + 80], xmm2",
        "movaps [rsp + 96], xmm3",
        "movaps [rsp + 112], xmm4",
        "movaps [rsp + 128], xmm5",
        "movaps [rsp + 144], xmm6",
        "movaps [rsp + 160], xmm7",
        "call {resolve_super}",
        "movaps xmm7, [rsp + 160]",
        "movaps xmm6, [rsp + 144]",
        "movaps xmm5, [rsp + 128]",
        "movaps xmm4, [rsp + 112]",
        "movaps xmm3, [rsp + 96]",
        "movaps xmm2, [rsp + 80]",
        "movaps xmm1, [rsp + 64]",
        "movaps xmm0, [rsp + 48]",
        "mov r9, [rsp + 40]",
        "mov r8, [rsp + 32]",
        "mov rcx, [rsp + 24]",
        "mov rdx, [rsp + 16]",
        "mov rsi, [rsp + 8]",
        "mov rdi, [rsp + 0]",
        "add rsp, 184",
        "mov rdi, [rdi]",
        "test rdi, rdi",
        "jz 3f",
        "test rax, rax",
        "jz 2f",
        "jmp rax",
        "2:",
        "jmp {builtin}",
        "3:",
        "xor eax, eax",
        "xor edx, edx",
        "pxor xmm0, xmm0",
        "pxor xmm1, xmm1",
        "ret",
        resolve_super = sym resolve_macho_super_imp,
        builtin = sym objc_msg_send_builtin,
    );
}

fn sel_str<'a>(sel: *const c_char) -> &'a str {
    if sel.is_null() {
        return "";
    }
    unsafe { CStr::from_ptr(sel) }.to_str().unwrap_or("")
}

pub extern "C" fn objc_autorelease_pool_push() -> *mut c_void {
    0x1 as *mut c_void
}

pub extern "C" fn objc_autorelease_pool_pop(_pool: *mut c_void) {}

pub extern "C" fn objc_retain(obj: *mut c_void) -> *mut c_void {
    let _ = retain_nsgl_object(obj);
    obj
}

pub extern "C" fn objc_release(obj: *mut c_void) {
    let _ = release_nsgl_object(obj);
}

pub extern "C" fn objc_autorelease(obj: *mut c_void) -> *mut c_void {
    obj
}

pub extern "C" fn objc_autorelease_return_value(obj: *mut c_void) -> *mut c_void {
    obj
}

pub extern "C" fn objc_retain_autoreleased_return_value(obj: *mut c_void) -> *mut c_void {
    obj
}

pub extern "C" fn objc_store_strong(location: *mut *mut c_void, obj: *mut c_void) {
    if !location.is_null() {
        let prev = unsafe { *location };
        if prev == obj {
            return;
        }
        objc_retain(obj);
        unsafe { *location = obj };
        objc_release(prev);
    }
}

unsafe extern "C" {
    fn calloc(nmemb: usize, size: usize) -> *mut c_void;
}

pub extern "C" fn objc_alloc(cls: *mut c_void) -> *mut c_void {
    objc_alloc_extra(cls, 0)
}

pub fn objc_alloc_extra(cls: *mut c_void, extra_bytes: usize) -> *mut c_void {
    if cls.is_null() {
        return core::ptr::null_mut();
    }
    let sz = macho_instance_size(cls).saturating_add(extra_bytes.min(1024 * 1024));
    let mem = unsafe { calloc(1, sz) };
    if !mem.is_null() {
        unsafe { *(mem as *mut *const ObjcClass) = cls as *const ObjcClass };
    }
    mem
}

pub extern "C" fn objc_alloc_init(cls: *mut c_void) -> *mut c_void {
    objc_opt_new(cls as *const c_void)
}

pub(crate) fn is_objc_class(obj: *const c_void) -> bool {
    if !is_valid_ptr(obj as usize) {
        return false;
    }
    let mc = unsafe { &*(obj as *const MachOObjcClass) };
    if mc.vtable as usize == OBJC_CLASS_MAGIC {
        return true;
    }
    let cls = mc.isa;
    if is_valid_ptr(cls as usize) {
        let cls_mc = unsafe { &*cls };
        if cls_mc.vtable as usize != OBJC_CLASS_MAGIC {
            let ro_addr = cls_mc.data & !7usize;
            if is_valid_ptr(ro_addr) {
                let flags = unsafe { (*(ro_addr as *const MachOClassRo)).flags };
                if (flags & 1) != 0 {
                    return true;
                }
            }
        }
    }
    false
}

fn ensure_view_layer(view: *mut c_void) -> *mut c_void {
    if view.is_null() || is_objc_class(view) {
        return core::ptr::null_mut();
    }
    if let Some(&existing) = VIEW_LAYERS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(view as usize)))
    {
        return existing as *mut c_void;
    }
    // Note: check makeBackingLayer outside any lock to prevent re-entrant deadlocks.
    let make_imp = resolve_macho_imp(view, c"makeBackingLayer".as_ptr());
    let layer = if make_imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
            unsafe { core::mem::transmute(make_imp) };
        f(view, sel_register_name(c"makeBackingLayer".as_ptr()))
    } else {
        core::ptr::null_mut()
    };
    let layer = if layer.is_null() {
        objc_alloc((&raw const OBJC_CLASS_CALAYER) as *mut c_void)
    } else {
        layer
    };
    if !layer.is_null() {
        VIEW_LAYERS
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(view as usize, layer as usize);
        LAYER_TO_VIEW
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(layer as usize, view as usize);
        LAYER_DELEGATES
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(layer as usize, view as usize);
    }
    layer
}

fn mark_layer_dirty(layer: usize) {
    if !is_valid_ptr(layer) {
        return;
    }
    let mut dirty = DIRTY_LAYERS.lock().unwrap();
    if !dirty.contains(&layer) {
        dirty.push(layer);
    }
}

#[derive(Clone)]
struct NibControlEntry {
    view: usize,
    kind: crate::nib::NibViewKind,
    class_name: String,
    title: String,
    image_name: String,
    bordered: bool,
    is_default: bool,
    segments: Vec<String>,
    columns: Vec<(String, f64)>,
    x: f64,
    y: f64,
    w: f64,
    h: f64,
    font_size: f64,
    alignment: u8,
    action: usize,
    target: usize,
}

#[derive(Clone)]
struct NibViewMeta {
    kind: crate::nib::NibViewKind,
    class_name: String,
    title: String,
    image_name: String,
    bordered: bool,
    is_default: bool,
    is_vertical: bool,
    segments: Vec<String>,
    columns: Vec<(String, f64)>,
    font_size: f64,
    alignment: u8,
    action: usize,
    target: usize,
}

static NIB_WINDOW_CONTROLS: Mutex<Option<HashMap<usize, Vec<NibControlEntry>>>> = Mutex::new(None);
static NIB_VIEW_META: Mutex<Option<HashMap<usize, NibViewMeta>>> = Mutex::new(None);
static NIB_WINDOWS_DIRTY: Mutex<Option<HashSet<usize>>> = Mutex::new(None);
static WINDOW_CTRL_NIBS: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);
static WINDOW_CTRL_OWNERS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
struct DelayedPerform {
    target: usize,
    sel: usize,
    obj: usize,
    fire_at: std::time::Instant,
}

static DELAYED_PERFORMS: Mutex<Vec<DelayedPerform>> = Mutex::new(Vec::new());

fn pump_delayed_performs() -> usize {
    let now = std::time::Instant::now();
    let due: Vec<DelayedPerform> = {
        let mut guard = DELAYED_PERFORMS.lock().unwrap();
        let mut ready = Vec::new();
        let mut i = 0;
        while i < guard.len() {
            if guard[i].fire_at <= now {
                ready.push(guard.remove(i));
            } else {
                i += 1;
            }
        }
        ready
    };
    let count = due.len();
    for item in due {
        if item.target != 0 && item.sel != 0 {
            if std::env::var_os("MACRUN_TRACE_MENUS").is_some() {
                eprintln!("[macrun-menus] delayed perform: target=0x{:x} sel={}", item.target, sel_str(item.sel as *const c_char));
            }
            msg_send1(
                item.target as *mut c_void,
                item.sel as *const c_char,
                item.obj as *mut c_void,
            );
        }
    }
    count
}

static WINDOW_CTRL_WINDOWS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static WINDOW_TO_CTRL: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static WINDOW_CTRL_DOCS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static VIEW_CTRL_NIBS: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);
static VIEW_CTRL_VIEWS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static VIEW_CTRL_LOADED: Mutex<Option<HashSet<usize>>> = Mutex::new(None);
static TABLE_DATASOURCES: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static TABLE_ROW_COUNT: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static TABLE_ROW_TEXTS: Mutex<Option<HashMap<usize, Vec<String>>>> = Mutex::new(None);
static TABLE_SELECTED_ROW: Mutex<Option<HashMap<usize, isize>>> = Mutex::new(None);
static VIEW_TAGS: Mutex<Option<HashMap<usize, isize>>> = Mutex::new(None);
static VIEW_DISABLED: Mutex<Option<HashSet<usize>>> = Mutex::new(None);
static TABLE_COLUMN_OBJS: Mutex<Option<HashMap<usize, Vec<(usize, String, String, f64)>>>> = Mutex::new(None);
static TABLE_CELL_ROWS: Mutex<Option<HashMap<usize, Vec<Vec<String>>>>> = Mutex::new(None);
static CUE_TARGET_PATHS: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);
static NSSCREEN_REGISTRY: Mutex<Option<Vec<(usize, darwin_gui::x11_backend::HostDisplayInfo, usize)>>> =
    Mutex::new(None);

fn ensure_nsscreens() -> Vec<(usize, darwin_gui::x11_backend::HostDisplayInfo, usize)> {
    let mut g = NSSCREEN_REGISTRY.lock().unwrap();
    if let Some(ref list) = *g {
        if !list.is_empty() {
            return list.clone();
        }
    }
    let displays = darwin_gui::x11_backend::list_displays();
    let mut out = Vec::with_capacity(displays.len());
    for (idx, d) in displays.into_iter().enumerate() {
        let scr_ptr = if idx == 0 {
            (&raw const NSSCREEN_MAIN_SINGLETON) as usize
        } else {
            objc_alloc((&raw const OBJC_CLASS_NSSCREEN) as *mut c_void) as usize
        };
        if scr_ptr == 0 {
            continue;
        }
        WINDOW_FRAMES
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(
                scr_ptr,
                darwin_gui::coregraphics::CGRect {
                    origin: darwin_gui::coregraphics::CGPoint {
                        x: d.x as f64,
                        y: d.y as f64,
                    },
                    size: darwin_gui::coregraphics::CGSize {
                        width: d.width as f64,
                        height: d.height as f64,
                    },
                },
            );
        let k = cf::create_cf_string_from_str("NSScreenNumber") as *const c_void;
        let v_num: i64 = d.display_id as i64;
        let v = cf::cf_number_create(core::ptr::null(), 4, (&raw const v_num) as *const c_void)
            as *const c_void;
        let dict = cf::cf_dictionary_create(
            core::ptr::null(),
            &k,
            &v,
            1,
            core::ptr::null(),
            core::ptr::null(),
        ) as usize;
        out.push((scr_ptr, d, dict));
    }
    *g = Some(out.clone());
    out
}
static BLOCK_OP_BLOCKS: Mutex<Option<HashMap<usize, Vec<usize>>>> = Mutex::new(None);
static OP_QUEUE_MAIN_SINGLETON: AtomicUsize = AtomicUsize::new(0);
static TABLE_CLICKED_ROW: Mutex<Option<HashMap<usize, isize>>> = Mutex::new(None);
static WORKSPACE_SPLIT_Y: Mutex<Option<HashMap<usize, i32>>> = Mutex::new(None);
static ACTIVE_SPLIT_DRAG: Mutex<Option<usize>> = Mutex::new(None);
#[derive(Clone, Default)]
struct OutlineRowDisplay {
    number: String,
    name: String,
    target: String,
    pre_wait: String,
    duration: String,
    post_wait: String,
    is_group: bool,
    q_type: String,
    notes: String,
    continue_mode: usize,
    armed: bool,
    flagged: bool,
    auto_load: bool,
    has_file_targets: bool,
}
static OUTLINE_ROW_ITEMS: Mutex<Option<HashMap<usize, Vec<usize>>>> = Mutex::new(None);
static OUTLINE_ROW_DISPLAY: Mutex<Option<HashMap<usize, Vec<OutlineRowDisplay>>>> = Mutex::new(None);
static OUTLINE_EXPANDED_ITEMS: Mutex<Option<HashMap<usize, HashSet<usize>>>> = Mutex::new(None);

thread_local! {
    static SELECT_ROW_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

fn format_cue_time(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return "00:00.00".to_string();
    }
    let mins = (secs / 60.0).floor() as u64;
    let rem = secs - (mins as f64) * 60.0;
    format!("{:02}:{:05.2}", mins, rem)
}

fn read_guest_string_prop(obj: usize, sel_cstr: &CStr) -> String {
    if obj == 0 || !is_valid_ptr(obj) {
        return String::new();
    }
    let sel = sel_register_name(sel_cstr.as_ptr());
    let imp = resolve_macho_imp(obj as *mut c_void, sel);
    if imp == 0 {
        return String::new();
    }
    let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void = unsafe { core::mem::transmute(imp) };
    let ret = f(obj as *mut c_void, sel);
    if ret.is_null() {
        return String::new();
    }
    cf::read_cf_string(ret as *const c_void).unwrap_or_default()
}

fn read_guest_f64_prop(obj: usize, sel_cstr: &CStr) -> f64 {
    if obj == 0 || !is_valid_ptr(obj) {
        return 0.0;
    }
    let sel = sel_register_name(sel_cstr.as_ptr());
    let imp = resolve_macho_imp(obj as *mut c_void, sel);
    if imp == 0 {
        return 0.0;
    }
    // QLab's Cue -preWait / -duration / -postWait / -currentDuration return `NSNumber *` (ObjC `@16@0:8`),
    // whereas -fileLengthInSeconds returns raw `double` (`d16@0:8`).
    let sname = sel_cstr.to_str().unwrap_or("");
    let returns_obj = matches!(sname, "duration" | "preWait" | "postWait" | "currentDuration");
    if returns_obj {
        let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
            unsafe { core::mem::transmute(imp) };
        let ret = f(obj as *mut c_void, sel);
        if ret.is_null() || !is_valid_ptr(ret as usize) {
            return 0.0;
        }
        let mut d: f64 = 0.0;
        if cf::cf_number_get_value(ret, 13, (&raw mut d) as *mut c_void) != 0 && d.is_finite() {
            return d;
        }
        let mut i: i64 = 0;
        if cf::cf_number_get_value(ret, 4, (&raw mut i) as *mut c_void) != 0 {
            return i as f64;
        }
        return 0.0;
    }
    let f: extern "C" fn(*mut c_void, *const c_char) -> f64 = unsafe { core::mem::transmute(imp) };
    let v = f(obj as *mut c_void, sel);
    if v.is_finite() { v } else { 0.0 }
}

fn resolve_cue_media_path(cue_ptr: usize) -> Option<String> {
    if cue_ptr == 0 || !is_valid_ptr(cue_ptr) {
        return None;
    }
    if let Some(p) = CUE_TARGET_PATHS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&cue_ptr).cloned())
        .filter(|p| !p.is_empty() && std::path::Path::new(p).exists())
    {
        return Some(p);
    }
    let p1 = read_guest_string_prop(cue_ptr, c"fileTargetPath");
    if !p1.is_empty() {
        let host = darwin_sys::vfs::translate_path_str(&p1);
        if std::path::Path::new(&host).exists() {
            return Some(host);
        }
        if std::path::Path::new(&p1).exists() {
            return Some(p1);
        }
    }
    let ft_sel = sel_register_name(c"fileTarget".as_ptr());
    let ft_imp = resolve_macho_imp(cue_ptr as *mut c_void, ft_sel);
    if ft_imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
            unsafe { core::mem::transmute(ft_imp) };
        let alias = f(cue_ptr as *mut c_void, ft_sel) as usize;
        if alias != 0 && is_valid_ptr(alias) {
            let p2 = read_guest_string_prop(alias, c"lastKnownFullPath");
            if !p2.is_empty() {
                let host = darwin_sys::vfs::translate_path_str(&p2);
                if std::path::Path::new(&host).exists() {
                    return Some(host);
                }
                if std::path::Path::new(&p2).exists() {
                    return Some(p2);
                }
            }
        }
    }
    None
}

fn trigger_selected_cue_media_playback() {
    let Some((live_tv, rows)) = active_cue_list_outline() else {
        return;
    };
    let cue_ptr = active_selected_cue_ptr(live_tv);
    if cue_ptr == 0 {
        return;
    }
    let Some(path) = resolve_cue_media_path(cue_ptr) else {
        return;
    };
    let sr = TABLE_SELECTED_ROW
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&live_tv).copied())
        .unwrap_or(0)
        .max(0) as usize;
    let title = rows
        .get(sr)
        .map(|r| r.name.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            std::path::Path::new(&path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Video")
                .to_string()
        });
    let _ = crate::video_player::start_media_cue(cue_ptr, &path, &title, 0.0);
}


fn is_cue_list_outline_view(tv: usize) -> bool {
    if tv == 0 || !is_valid_ptr(tv) {
        return false;
    }
    let sel = sel_register_name(c"cueForIndex:".as_ptr());
    resolve_macho_imp(tv as *mut c_void, sel) != 0
}

fn looks_like_qlab_toolbox_rows(rows: &[OutlineRowDisplay]) -> bool {
    rows.len() == 25
        && rows.first().is_some_and(|r| r.name.contains("Group Cue"))
        && rows.get(1).is_some_and(|r| r.name.contains("Audio Cue"))
        && rows.get(2).is_some_and(|r| r.name.contains("Mic Cue"))
}

fn looks_like_cue_lists_sidebar(rows: &[OutlineRowDisplay]) -> bool {
    !rows.is_empty()
        && rows.iter().all(|r| {
            r.q_type.eq_ignore_ascii_case("Cue List")
                || r.q_type.eq_ignore_ascii_case("Cue Cart")
                || r.name == "Main Cue List"
        })
}

fn active_cue_list_outline() -> Option<(usize, Vec<OutlineRowDisplay>)> {
    let entries: Vec<(usize, Vec<OutlineRowDisplay>)> = OUTLINE_ROW_DISPLAY
        .lock()
        .unwrap()
        .as_ref()
        .map(|m| m.iter().map(|(&tv, rows)| (tv, rows.clone())).collect())
        .unwrap_or_default();
    entries
        .into_iter()
        .filter(|(tv, rows)| {
            !rows.is_empty()
                && !looks_like_qlab_toolbox_rows(rows)
                && !looks_like_cue_lists_sidebar(rows)
                && is_cue_list_outline_view(*tv)
        })
        .max_by_key(|(_, rows)| rows.len())
}

fn any_cue_list_outline_tv() -> Option<(usize, usize)> {
    let entries: Vec<(usize, Vec<OutlineRowDisplay>)> = OUTLINE_ROW_DISPLAY
        .lock()
        .unwrap()
        .as_ref()
        .map(|m| m.iter().map(|(&tv, rows)| (tv, rows.clone())).collect())
        .unwrap_or_default();
    entries
        .into_iter()
        .filter(|(tv, rows)| {
            !looks_like_qlab_toolbox_rows(rows)
                && !looks_like_cue_lists_sidebar(rows)
                && is_cue_list_outline_view(*tv)
        })
        .max_by_key(|(_, rows)| rows.len())
        .map(|(tv, rows)| (tv, rows.len()))
}

/// Helper to fetch the currently selected cue row (if any) from the active `CueListOutlineView`.
fn active_selected_outline_row() -> Option<OutlineRowDisplay> {
    let (tv, rows) = active_cue_list_outline()?;
    let sr = TABLE_SELECTED_ROW
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|sm| sm.get(&tv).copied())
        .unwrap_or((rows.len() - 1) as isize);
    rows.get(sr.max(0) as usize).or_else(|| rows.last()).cloned()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InspectorField {
    Number,
    Duration,
    PreWait,
    PostWait,
    Name,
    Notes,
}

/// Active Cue Inspector field being edited: `(nswin, live_tv, cue_ptr, field, buffer)`.
static INSPECTOR_ACTIVE_TAB: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static INSPECTOR_ACTIVE_FIELD: Mutex<Option<(usize, usize, usize, InspectorField, String)>> =
    Mutex::new(None);

fn parse_cue_time_secs(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return Some(0.0);
    }
    if let Some((m, rest)) = t.split_once(':') {
        let mins: f64 = m.trim().parse().ok()?;
        let secs: f64 = rest.trim().parse().ok()?;
        Some(mins * 60.0 + secs)
    } else {
        t.parse::<f64>().ok()
    }
}

fn commit_inspector_field_to_cue(live_tv: usize, cue_ptr: usize, field: InspectorField, val: &str) {
    if cue_ptr == 0 || !is_valid_ptr(cue_ptr) {
        return;
    }
    match field {
        InspectorField::Name | InspectorField::Number | InspectorField::Notes => {
            let sel_cstr = match field {
                InspectorField::Name => c"setName:",
                InspectorField::Number => c"setNumber:",
                _ => c"setNotes:",
            };
            let sel = sel_register_name(sel_cstr.as_ptr());
            let imp = resolve_macho_imp(cue_ptr as *mut c_void, sel);
            if imp != 0 {
                let ns = cf::create_cf_string_from_str(val);
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                    unsafe { core::mem::transmute(imp) };
                f(cue_ptr as *mut c_void, sel, ns);
            }
        }
        InspectorField::Duration | InspectorField::PreWait | InspectorField::PostWait => {
            if let Some(secs) = parse_cue_time_secs(val) {
                let sel_cstr = match field {
                    InspectorField::Duration => c"setDuration:",
                    InspectorField::PreWait => c"setPreWait:",
                    _ => c"setPostWait:",
                };
                let sel = sel_register_name(sel_cstr.as_ptr());
                let imp = resolve_macho_imp(cue_ptr as *mut c_void, sel);
                if imp != 0 {
                    let f: extern "C" fn(*mut c_void, *const c_char, f64) =
                        unsafe { core::mem::transmute(imp) };
                    f(cue_ptr as *mut c_void, sel, secs.max(0.0));
                }
            }
        }
    }
    if live_tv != 0 {
        let _ = reload_outline_view_rows(live_tv);
    }
}

fn attach_file_target_to_cue(live_tv: usize, cue_ptr: usize, q_type: &str) {
    if cue_ptr == 0 || !is_valid_ptr(cue_ptr) {
        return;
    }
    let st = FilePanelState {
        is_save: false,
        title: format!("Choose {} Target File", if q_type.is_empty() { "Cue" } else { q_type }),
        name_field: String::new(),
        can_choose_files: true,
        can_choose_dirs: false,
        allows_multiple: false,
        urls: Vec::new(),
    };
    let trace = std::env::var("MACRUN_TRACE_GUI").is_ok();
    let chosen = run_linux_file_panel(&st);
    let Some(path) = chosen.into_iter().next() else {
        return;
    };
    if trace {
        eprintln!("[macrun-gui] attach_file_target: chosen={path:?} cue=0x{cue_ptr:x}");
    }
    let nsurl_cls = (&raw const OBJC_CLASS_NSURL) as *mut c_void;
    let url = msg_send1(
        nsurl_cls,
        sel_register_name(c"fileURLWithPath:".as_ptr()),
        cf::create_cf_string_from_str(&path),
    );
    if url.is_null() {
        return;
    }
    // Create F53Alias via +[F53Alias aliasWithURL:] and attach via -[Cue setFileTarget:]
    let alias_cls = objc_look_up_class(c"F53Alias".as_ptr()) as *mut c_void;
    let alias_obj = if !alias_cls.is_null() {
        let awu_sel = sel_register_name(c"aliasWithURL:".as_ptr());
        let awu_imp = resolve_macho_imp(alias_cls, awu_sel);
        if awu_imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
                unsafe { core::mem::transmute(awu_imp) };
            f(alias_cls, awu_sel, url)
        } else {
            core::ptr::null_mut()
        }
    } else {
        core::ptr::null_mut()
    };
    if trace {
        eprintln!("[macrun-gui] attach_file_target: alias=0x{:x} url=0x{:x}", alias_obj as usize, url as usize);
    }
    let target_arg = if !alias_obj.is_null() { alias_obj } else { url };
    let sft_sel = sel_register_name(c"setFileTarget:".as_ptr());
    let sft_imp = resolve_macho_imp(cue_ptr as *mut c_void, sft_sel);
    if sft_imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
            unsafe { core::mem::transmute(sft_imp) };
        f(cue_ptr as *mut c_void, sft_sel, target_arg);
    }
    CUE_TARGET_PATHS
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(cue_ptr, path.clone());
    if trace {
        eprintln!("[macrun-gui] attached file target {path:?} -> cue=0x{cue_ptr:x} (alias=0x{:x})", alias_obj as usize);
    }
    if live_tv != 0 {
        let _ = reload_outline_view_rows(live_tv);
    }
}

fn active_selected_cue_ptr(live_tv: usize) -> usize {
    let rows = OUTLINE_ROW_ITEMS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&live_tv).cloned())
        .unwrap_or_default();
    if rows.is_empty() {
        return 0;
    }
    let sr = TABLE_SELECTED_ROW
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|sm| sm.get(&live_tv).copied())
        .unwrap_or((rows.len() - 1) as isize);
    rows.get(sr.max(0) as usize).or_else(|| rows.last()).copied().unwrap_or(0)
}

/// Render QLab's Basics Cue Inspector panel inside `InspectorContainerView` when a cue is selected.
fn draw_qlab_cue_inspector(
    pixels: &mut [u8],
    w: usize,
    h: usize,
    irx: i32,
    iry: i32,
    irw: i32,
    irh: i32,
    cue: &OutlineRowDisplay,
) {
    if irw < 260 || irh < 90 {
        return;
    }
    let active_tab = INSPECTOR_ACTIVE_TAB.load(Ordering::Relaxed).min(3);
    // Tab bar (Basics | Triggers | Mode | Timeline) with centered labels
    let tab_h = 26;
    fill_rect_bgra(pixels, w, h, irx, iry, irw, tab_h, [0x26, 0x24, 0x24, 0xFF]);
    fill_rect_bgra(pixels, w, h, irx, iry + tab_h, irw, 1, [0x44, 0x40, 0x40, 0xFF]);
    let tabs = ["Basics", "Triggers", "Mode", "Timeline"];
    let mut tx = irx + 6;
    for (idx, tab) in tabs.iter().enumerate() {
        let tw = 66;
        if idx == active_tab {
            fill_rect_bgra(pixels, w, h, tx, iry + 2, tw, tab_h - 2, [0x36, 0x33, 0x33, 0xFF]);
            stroke_rect_bgra(pixels, w, h, tx, iry + 2, tw, tab_h - 1, [0x4E, 0x4A, 0x4A, 0xFF]);
        }
        let tcol = if idx == active_tab { [0xF2, 0xF2, 0xF5, 0xFF] } else { [0xA4, 0xA0, 0xA0, 0xFF] };
        let lw = darwin_gui::coretext::measure_text_px(12.0, tab);
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, tx + (tw - lw) / 2, iry + 17, 12.0, tcol, tab);
        tx += tw + 4;
    }

    let body_y = iry + tab_h + 10;
    if body_y + 24 >= iry + irh {
        return;
    }
    let lbl_col = [0xAE, 0xAA, 0xAA, 0xFF];
    let val_col = [0xEC, 0xEC, 0xF0, 0xFF];
    let box_fill = [0x1D, 0x1B, 0x1B, 0xFF];
    let box_bdr = [0x4C, 0x48, 0x48, 0xFF];
    let active_edit = INSPECTOR_ACTIVE_FIELD.lock().unwrap().clone();
    let focus_bdr = [0xFF, 0x84, 0x0A, 0xFF]; // macOS #0A84FF in BGRA
    let box_h = 22;

    if active_tab == 1 {
        // Triggers tab
        let items = [
            ("Hotkey Trigger:", "None"),
            ("MIDI Trigger:", "Disabled"),
            ("Wall Clock Trigger:", "Disabled"),
            ("Second Trigger:", "Does nothing"),
        ];
        for (i, (k, v)) in items.iter().enumerate() {
            let fy = body_y + (i as i32) * 28;
            if fy + 22 > iry + irh - 4 { break; }
            let lw = darwin_gui::coretext::measure_text_px(11.5, k);
            darwin_gui::coretext::draw_text_bgra(pixels, w, h, (irx + 150 - lw).max(irx + 8), fy + 15, 11.5, lbl_col, k);
            fill_rect_bgra(pixels, w, h, irx + 158, fy, 180, box_h, box_fill);
            stroke_rect_bgra(pixels, w, h, irx + 158, fy, 180, box_h, box_bdr);
            darwin_gui::coretext::draw_text_bgra(pixels, w, h, irx + 166, fy + 15, 11.5, val_col, v);
        }
        return;
    } else if active_tab == 2 {
        // Mode tab
        let qt = if cue.q_type.is_empty() { "Cue" } else { cue.q_type.as_str() };
        let hdr = format!("{qt} Mode — Cue {}", cue.number);
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, irx + 16, body_y + 15, 12.5, val_col, &hdr);
        let opts = if cue.is_group {
            ["List (playlist)", "Timeline — Start all children simultaneously", "Start first child and enter into group", "Start random child"]
        } else {
            ["Standard playback", "Loop infinitely", "Fade and stop others", "Hold at end"]
        };
        for (i, opt) in opts.iter().enumerate() {
            let fy = body_y + 28 + (i as i32) * 24;
            if fy + 18 > iry + irh - 4 { break; }
            fill_rect_bgra(pixels, w, h, irx + 18, fy + 3, 12, 12, if i == 0 { [0xFF, 0x84, 0x0A, 0xFF] } else { box_fill });
            stroke_rect_bgra(pixels, w, h, irx + 18, fy + 3, 12, 12, box_bdr);
            darwin_gui::coretext::draw_text_bgra(pixels, w, h, irx + 38, fy + 14, 11.5, val_col, opt);
        }
        return;
    } else if active_tab == 3 {
        // Timeline tab
        let hdr = format!("Timeline — Cue {} ({})", cue.number, if cue.name.is_empty() { "Untitled" } else { cue.name.as_str() });
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, irx + 16, body_y + 15, 12.0, val_col, &hdr);
        let bar_y = body_y + 30;
        let bar_w = (irw - 32).max(120);
        fill_rect_bgra(pixels, w, h, irx + 16, bar_y, bar_w, 34, box_fill);
        stroke_rect_bgra(pixels, w, h, irx + 16, bar_y, bar_w, 34, box_bdr);
        let seg_w = (bar_w / 3).max(40);
        fill_rect_bgra(pixels, w, h, irx + 18, bar_y + 4, seg_w - 4, 26, [0x60, 0x42, 0x26, 0xFF]);
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, irx + 24, bar_y + 21, 11.0, val_col, &format!("Pre {}", cue.pre_wait));
        fill_rect_bgra(pixels, w, h, irx + 18 + seg_w, bar_y + 4, seg_w - 4, 26, [0x38, 0x7A, 0x38, 0xFF]);
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, irx + 24 + seg_w, bar_y + 21, 11.0, val_col, &format!("Action {}", cue.duration));
        fill_rect_bgra(pixels, w, h, irx + 18 + seg_w * 2, bar_y + 4, (bar_w - seg_w * 2 - 4).max(30), 26, [0x70, 0x36, 0x6A, 0xFF]);
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, irx + 24 + seg_w * 2, bar_y + 21, 11.0, val_col, &format!("Post {}", cue.post_wait));
        return;
    }

    // Tab 0: Basics
    let bx = irx + 78;
    let bw = 120;
    let continue_lbl = match cue.continue_mode {
        1 => "Auto-continue  v",
        2 => "Auto-follow    v",
        _ => "Do not continue v",
    };
    let left_fields: [(&str, Option<InspectorField>, &str); 5] = [
        ("Number:", Some(InspectorField::Number), cue.number.as_str()),
        ("Duration:", Some(InspectorField::Duration), cue.duration.as_str()),
        ("Pre-Wait:", Some(InspectorField::PreWait), cue.pre_wait.as_str()),
        ("Post-Wait:", Some(InspectorField::PostWait), cue.post_wait.as_str()),
        ("Continue:", None, continue_lbl),
    ];
    for (i, (label, fld, val)) in left_fields.iter().enumerate() {
        let fy = body_y + (i as i32) * 26;
        if fy + box_h > iry + irh - 4 {
            break;
        }
        let is_foc = fld.is_some() && active_edit.as_ref().is_some_and(|(_, _, _, f, _)| Some(*f) == *fld);
        let disp = if is_foc {
            active_edit.as_ref().map(|(_, _, _, _, b)| b.as_str()).unwrap_or(*val)
        } else {
            *val
        };
        let lw = darwin_gui::coretext::measure_text_px(11.5, label);
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, (bx - 8 - lw).max(irx + 4), fy + 15, 11.5, lbl_col, label);
        let bg = if fld.is_none() { [0x34, 0x31, 0x31, 0xFF] } else { box_fill };
        fill_rect_bgra(pixels, w, h, bx, fy, bw, box_h, bg);
        stroke_rect_bgra(pixels, w, h, bx, fy, bw, box_h, if is_foc { focus_bdr } else { box_bdr });
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, bx + 8, fy + 15, 11.5, val_col, disp);
        if is_foc {
            let tw = darwin_gui::coretext::measure_text_px(11.5, disp);
            let cx = (bx + 8 + tw).min(bx + bw - 4);
            fill_rect_bgra(pixels, w, h, cx, fy + 4, 1, box_h - 8, [0xF4, 0xF4, 0xF8, 0xFF]);
        }
    }

    // Middle column: Name, Target, Notes
    let mx = irx + 216;
    let mw = (irw - 398).max(160);
    let mbox_x = mx + 46;
    let mbox_w = mw - 46;
    if mx + mw < irx + irw - 40 {
        let name_foc = active_edit.as_ref().is_some_and(|(_, _, _, f, _)| *f == InspectorField::Name);
        let nlw = darwin_gui::coretext::measure_text_px(11.5, "Name:");
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, (mbox_x - 8 - nlw).max(mx), body_y + 15, 11.5, lbl_col, "Name:");
        fill_rect_bgra(pixels, w, h, mbox_x, body_y, mbox_w, box_h, box_fill);
        stroke_rect_bgra(pixels, w, h, mbox_x, body_y, mbox_w, box_h, if name_foc { focus_bdr } else { box_bdr });
        let nm = if name_foc {
            active_edit.as_ref().map(|(_, _, _, _, b)| b.as_str()).unwrap_or("")
        } else if cue.name.is_empty() {
            if cue.is_group { "(Untitled Group Cue)" } else { "(Untitled Cue)" }
        } else {
            cue.name.as_str()
        };
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, mbox_x + 8, body_y + 15, 11.5, val_col, nm);
        if name_foc {
            let tw = darwin_gui::coretext::measure_text_px(11.5, nm);
            let cx = (mbox_x + 8 + tw).min(mbox_x + mbox_w - 4);
            fill_rect_bgra(pixels, w, h, cx, body_y + 4, 1, box_h - 8, [0xF4, 0xF4, 0xF8, 0xFF]);
        }

        let ty = body_y + 26;
        if ty + 18 < iry + irh - 4 {
            let tlw = darwin_gui::coretext::measure_text_px(11.5, "Target:");
            darwin_gui::coretext::draw_text_bgra(pixels, w, h, (mbox_x - 8 - tlw).max(mx), ty + 15, 11.5, lbl_col, "Target:");
            if cue.has_file_targets || matches!(cue.q_type.as_str(), "Video" | "Audio" | "MIDI File") {
                let btn_w = 96;
                let path_w = (mbox_w - btn_w - 6).max(60);
                fill_rect_bgra(pixels, w, h, mbox_x, ty, path_w, box_h, box_fill);
                stroke_rect_bgra(pixels, w, h, mbox_x, ty, path_w, box_h, box_bdr);
                let tgt = if cue.target.is_empty() { "(no file target)" } else { cue.target.as_str() };
                let tcol = if cue.target.is_empty() { lbl_col } else { val_col };
                darwin_gui::coretext::draw_text_bgra(pixels, w, h, mbox_x + 8, ty + 15, 11.5, tcol, tgt);
                let cbx = mbox_x + path_w + 6;
                fill_rect_bgra(pixels, w, h, cbx, ty, btn_w, box_h, [0x4A, 0x44, 0x44, 0xFF]);
                stroke_rect_bgra(pixels, w, h, cbx, ty, btn_w, box_h, [0x6A, 0x64, 0x64, 0xFF]);
                let blw = darwin_gui::coretext::measure_text_px(11.0, "Choose File...");
                darwin_gui::coretext::draw_text_bgra(
                    pixels, w, h, cbx + ((btn_w - blw) / 2).max(4), ty + 15, 11.0, val_col, "Choose File...",
                );
            } else {
                let tgt = if cue.target.is_empty() { "(not applicable)" } else { cue.target.as_str() };
                darwin_gui::coretext::draw_text_bgra(pixels, w, h, mbox_x + 2, ty + 15, 11.5, lbl_col, tgt);
            }
        }

        let ny = body_y + 52;
        let nh = (iry + irh - ny - 10).min(78);
        if nh >= 22 {
            let notes_foc = active_edit.as_ref().is_some_and(|(_, _, _, f, _)| *f == InspectorField::Notes);
            let nolw = darwin_gui::coretext::measure_text_px(11.5, "Notes:");
            darwin_gui::coretext::draw_text_bgra(pixels, w, h, (mbox_x - 8 - nolw).max(mx), ny + 15, 11.5, lbl_col, "Notes:");
            fill_rect_bgra(pixels, w, h, mbox_x, ny, mbox_w, nh, box_fill);
            stroke_rect_bgra(pixels, w, h, mbox_x, ny, mbox_w, nh, if notes_foc { focus_bdr } else { box_bdr });
            let nb = if notes_foc {
                active_edit.as_ref().map(|(_, _, _, _, b)| b.as_str()).unwrap_or("")
            } else {
                cue.notes.as_str()
            };
            if !nb.is_empty() {
                darwin_gui::coretext::draw_text_bgra(pixels, w, h, mbox_x + 8, ny + 16, 11.5, val_col, nb);
            }
            if notes_foc {
                let tw = darwin_gui::coretext::measure_text_px(11.5, nb);
                let cx = (mbox_x + 8 + tw).min(mbox_x + mbox_w - 4);
                fill_rect_bgra(pixels, w, h, cx, ny + 4, 1, 14, [0xF4, 0xF4, 0xF8, 0xFF]);
            }
        }
    }

    // Right column: right-aligned labels + live checkboxes
    let cbx = irx + irw - 28;
    if cbx - 120 >= mx + mw + 8 {
        let checks = [
            ("Color:", false),
            ("Flagged:", cue.flagged),
            ("Auto-load:", cue.auto_load),
            ("Armed:", cue.armed),
            ("Skip if disarmed:", false),
        ];
        for (i, (label, checked)) in checks.iter().enumerate() {
            let cy = body_y + (i as i32) * 24;
            if cy + 16 > iry + irh - 4 {
                break;
            }
            let lw = darwin_gui::coretext::measure_text_px(11.5, label);
            darwin_gui::coretext::draw_text_bgra(pixels, w, h, cbx - 8 - lw, cy + 13, 11.5, lbl_col, label);
            fill_rect_bgra(pixels, w, h, cbx, cy + 2, 13, 13, if *checked { [0xFF, 0x84, 0x0A, 0xFF] } else { box_fill });
            stroke_rect_bgra(pixels, w, h, cbx, cy + 2, 13, 13, if *checked { [0xFF, 0x9F, 0x38, 0xFF] } else { box_bdr });
            if *checked {
                fill_rect_bgra(pixels, w, h, cbx + 3, cy + 8, 2, 3, [0xFF, 0xFF, 0xFF, 0xFF]);
                fill_rect_bgra(pixels, w, h, cbx + 5, cy + 10, 2, 2, [0xFF, 0xFF, 0xFF, 0xFF]);
                fill_rect_bgra(pixels, w, h, cbx + 7, cy + 7, 2, 3, [0xFF, 0xFF, 0xFF, 0xFF]);
                fill_rect_bgra(pixels, w, h, cbx + 9, cy + 5, 2, 3, [0xFF, 0xFF, 0xFF, 0xFF]);
            }
        }
    }
}

/// Populate `OUTLINE_ROW_ITEMS` and `OUTLINE_ROW_DISPLAY` from an `NSOutlineView`'s real dataSource.
fn reload_outline_view_rows(tv: usize) -> bool {
    if tv != 0 && is_valid_ptr(tv) {
        let cfi_sel = sel_register_name(c"cueForIndex:".as_ptr());
        let cfi_imp = resolve_macho_imp(tv as *mut c_void, cfi_sel);
        if cfi_imp != 0 {
            let cfi_fn: extern "C" fn(*mut c_void, *const c_char, isize) -> *mut c_void =
                unsafe { core::mem::transmute(cfi_imp) };
            let mut items = Vec::new();
            let mut rows = Vec::new();
            for i in 0..256isize {
                let item = cfi_fn(tv as *mut c_void, cfi_sel, i) as usize;
                if item == 0 || !is_valid_ptr(item) {
                    break;
                }
                items.push(item);
                let qnum = read_guest_string_prop(item, c"qNumber");
                let qname = {
                    let n = read_guest_string_prop(item, c"displayName");
                    if !n.is_empty() { n } else { read_guest_string_prop(item, c"listName") }
                };
                let qtype = {
                    let t = read_guest_string_prop(item, c"type");
                    if !t.is_empty() { t } else { read_guest_string_prop(item, c"qType") }
                };
                let pre_w = read_guest_f64_prop(item, c"preWait");
                let mut dur = read_guest_f64_prop(item, c"duration");
                if dur <= 0.0 {
                    dur = read_guest_f64_prop(item, c"fileLengthInSeconds");
                }
                if dur <= 0.0 {
                    if let Some(mpath) = resolve_cue_media_path(item) {
                        dur = crate::video_player::cached_media_duration(&mpath);
                    }
                }
                let post_w = read_guest_f64_prop(item, c"postWait");
                let qnotes = read_guest_string_prop(item, c"notes");
                let cmode = (msg_send0(item as *mut c_void, c"continueMode") as usize).min(2);
                let armed = (msg_send0(item as *mut c_void, c"armed") as usize & 0xff) != 0;
                let flagged = (msg_send0(item as *mut c_void, c"flagged") as usize & 0xff) != 0;
                let auto_load = (msg_send0(item as *mut c_void, c"autoLoad") as usize & 0xff) != 0;
                let hft_sel = sel_register_name(c"hasFileTargets".as_ptr());
                let hft_imp = resolve_macho_imp(item as *mut c_void, hft_sel);
                let has_file_targets = if hft_imp != 0 {
                    let f: extern "C" fn(*mut c_void, *const c_char) -> u8 =
                        unsafe { core::mem::transmute(hft_imp) };
                    f(item as *mut c_void, hft_sel) != 0
                } else {
                    matches!(qtype.as_str(), "Audio" | "Video" | "MIDI File")
                };
                let target_str = {
                    let t1 = read_guest_string_prop(item, c"fileTargetName");
                    if !t1.is_empty() {
                        t1
                    } else {
                        let t2 = read_guest_string_prop(item, c"lastKnownFileTargetName");
                        if !t2.is_empty() {
                            t2
                        } else {
                            let p = read_guest_string_prop(item, c"fileTargetPath");
                            std::path::Path::new(&p)
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or(&p)
                                .to_string()
                        }
                    }
                };
                rows.push(OutlineRowDisplay {
                    number: if qnum.is_empty() { format!("{}", i + 1) } else { qnum },
                    name: qname,
                    target: target_str,
                    pre_wait: format_cue_time(pre_w),
                    duration: format_cue_time(dur),
                    post_wait: format_cue_time(post_w),
                    is_group: qtype.eq_ignore_ascii_case("Group"),
                    q_type: qtype,
                    notes: qnotes,
                    continue_mode: cmode,
                    armed,
                    flagged,
                    auto_load,
                    has_file_targets,
                });
            }
            let count = items.len();
            if std::env::var_os("MACRUN_TRACE_OUTLINE").is_some() {
                eprintln!("[macrun-outline] CueListOutlineView tv=0x{tv:x} cueForIndex count={count}");
            }
            // Sync QLab's real selectedCue if available
            let sc_sel = sel_register_name(c"selectedCue".as_ptr());
            let sc_imp = resolve_macho_imp(tv as *mut c_void, sc_sel);
            if sc_imp != 0 {
                let sc_fn: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
                    unsafe { core::mem::transmute(sc_imp) };
                let sel_cue = sc_fn(tv as *mut c_void, sc_sel) as usize;
                if sel_cue != 0 {
                    if let Some(idx) = items.iter().position(|&it| it == sel_cue) {
                        TABLE_SELECTED_ROW
                            .lock()
                            .unwrap()
                            .get_or_insert_with(HashMap::new)
                            .insert(tv, idx as isize);
                    }
                }
            }
            TABLE_ROW_COUNT
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(tv, count);
            OUTLINE_ROW_ITEMS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(tv, items);
            OUTLINE_ROW_DISPLAY
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(tv, rows);
            return true;
        }
    }
    let ds = TABLE_DATASOURCES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&tv).copied())
        .or_else(|| WINDOW_DELEGATES.lock().unwrap().as_ref().and_then(|m| m.get(&tv).copied()))
        .unwrap_or(0);
    if ds == 0 {
        return false;
    }
    let num_sel = sel_register_name(c"outlineView:numberOfChildrenOfItem:".as_ptr());
    let num_imp = resolve_macho_imp(ds as *mut c_void, num_sel);
    if num_imp == 0 {
        return false;
    }
    let nf: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> isize =
        unsafe { core::mem::transmute(num_imp) };
    let count = nf(ds as *mut c_void, num_sel, tv as *mut c_void, core::ptr::null_mut()).clamp(0, 256) as usize;
    if std::env::var_os("MACRUN_TRACE_OUTLINE").is_some() {
        let tcls = macho_class_name(unsafe { *(tv as *const *const ObjcClass) } as usize).unwrap_or("?");
        let dcls = macho_class_name(unsafe { *(ds as *const *const ObjcClass) } as usize).unwrap_or("?");
        eprintln!("[macrun-outline] reload tv=0x{tv:x}({tcls}) ds=0x{ds:x}({dcls}) count={count}");
    }
    let child_sel = sel_register_name(c"outlineView:child:ofItem:".as_ptr());
    let child_imp = resolve_macho_imp(ds as *mut c_void, child_sel);
    let mut items = Vec::with_capacity(count);
    let mut rows = Vec::with_capacity(count);
    if child_imp != 0 {
        let cf_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void, isize, *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(child_imp) };
        for i in 0..count {
            let item = cf_fn(ds as *mut c_void, child_sel, tv as *mut c_void, i as isize, core::ptr::null_mut()) as usize;
            items.push(item);
            let qnum = read_guest_string_prop(item, c"qNumber");
            let qtype = {
                let t = read_guest_string_prop(item, c"type");
                if !t.is_empty() { t } else { read_guest_string_prop(item, c"qType") }
            };
            let qname = {
                let n1 = read_guest_string_prop(item, c"displayName");
                if !n1.is_empty() {
                    n1
                } else {
                    let n2 = read_guest_string_prop(item, c"listName");
                    if !n2.is_empty() {
                        n2
                    } else {
                        let n3 = read_guest_string_prop(item, c"name");
                        if !n3.is_empty() {
                            n3
                        } else {
                            let n4 = read_guest_string_prop(item, c"title");
                            if !n4.is_empty() { n4 } else { qtype.clone() }
                        }
                    }
                }
            };
            let pre_w = read_guest_f64_prop(item, c"preWait");
            let dur = read_guest_f64_prop(item, c"duration");
            let post_w = read_guest_f64_prop(item, c"postWait");
            rows.push(OutlineRowDisplay {
                number: if qnum.is_empty() { format!("{}", i + 1) } else { qnum },
                name: qname,
                target: String::new(),
                pre_wait: format_cue_time(pre_w),
                duration: format_cue_time(dur),
                post_wait: format_cue_time(post_w),
                is_group: qtype.eq_ignore_ascii_case("Group"),
                q_type: qtype,
                notes: String::new(),
                continue_mode: 0,
                armed: true,
                flagged: false,
                auto_load: false,
                has_file_targets: false,
            });
        }
    }
    TABLE_ROW_COUNT
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(tv, count);
    OUTLINE_ROW_ITEMS
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(tv, items.clone());
    let has_cue_props = rows.iter().any(|r| !r.q_type.is_empty());
    if !has_cue_props && !items.is_empty() {
        let del = WINDOW_DELEGATES
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&tv).copied())
            .filter(|&d| d != 0)
            .unwrap_or(ds);
        let vft_sel = sel_register_name(c"outlineView:viewForTableColumn:item:".as_ptr());
        let vft_imp = if del != 0 {
            resolve_macho_imp(del as *mut c_void, vft_sel)
        } else {
            0
        };
        let col_objs: Vec<usize> = TABLE_COLUMN_OBJS
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&tv))
            .map(|v| v.iter().map(|(p, _, _, _)| *p).collect())
            .unwrap_or_default();
        if vft_imp != 0 && !col_objs.is_empty() {
            let vf: extern "C" fn(
                *mut c_void,
                *const c_char,
                *mut c_void,
                *mut c_void,
                *mut c_void,
            ) -> *mut c_void = unsafe { core::mem::transmute(vft_imp) };
            let mut cell_rows: Vec<Vec<String>> = Vec::with_capacity(items.len());
            for &item in &items {
                let mut rcols = Vec::with_capacity(col_objs.len());
                for &cp in &col_objs {
                    let cell = vf(del as *mut c_void, vft_sel, tv as *mut c_void, cp as *mut c_void, item as *mut c_void);
                    let mut txt = String::new();
                    if !cell.is_null() {
                        let c_addr = cell as usize;
                        let tf = CELL_TEXT_FIELDS
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|m| m.get(&c_addr).copied())
                            .unwrap_or(0);
                        if tf != 0 {
                            if let Some(t) = NIB_VIEW_META.lock().unwrap().as_ref().and_then(|mp| mp.get(&tf).map(|m| m.title.clone())) {
                                txt = t;
                            }
                        }
                        if txt.is_empty() {
                            if let Some(t) = NIB_VIEW_META.lock().unwrap().as_ref().and_then(|mp| mp.get(&c_addr).map(|m| m.title.clone())) {
                                txt = t;
                            }
                        }
                    }
                    rcols.push(txt);
                }
                cell_rows.push(rcols);
            }
            TABLE_CELL_ROWS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(tv, cell_rows);
        }
        OUTLINE_ROW_DISPLAY
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(tv, Vec::new());
    } else {
        OUTLINE_ROW_DISPLAY
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(tv, rows);
    }
    true
}

/// Draw crisp vector icons for QLab's 25 cue toolbar buttons (matching macOS QLab 5.6.5).
fn draw_cue_toolbar_icon(
    pixels: &mut [u8],
    w: usize,
    h: usize,
    cx: i32,
    cy: i32,
    col: [u8; 4],
    label: &str,
) -> bool {
    let px = |buf: &mut [u8], x: i32, y: i32| {
        fill_rect_bgra(buf, w, h, x, y, 1, 1, col);
    };
    let circle_outline = |buf: &mut [u8], ox: i32, oy: i32, r: i32| {
        let r2_hi = r * r + r;
        let r2_lo = (r - 1) * (r - 1);
        for dy in -r..=r {
            for dx in -r..=r {
                let d2 = dx * dx + dy * dy;
                if d2 <= r2_hi && d2 >= r2_lo {
                    px(buf, ox + dx, oy + dy);
                }
            }
        }
    };
    match label {
        "Group" => {
            // [ ] corner brackets
            fill_rect_bgra(pixels, w, h, cx - 6, cy - 5, 3, 1, col);
            fill_rect_bgra(pixels, w, h, cx - 6, cy - 5, 1, 3, col);
            fill_rect_bgra(pixels, w, h, cx + 4, cy - 5, 3, 1, col);
            fill_rect_bgra(pixels, w, h, cx + 6, cy - 5, 1, 3, col);
            fill_rect_bgra(pixels, w, h, cx - 6, cy + 5, 3, 1, col);
            fill_rect_bgra(pixels, w, h, cx - 6, cy + 3, 1, 3, col);
            fill_rect_bgra(pixels, w, h, cx + 4, cy + 5, 3, 1, col);
            fill_rect_bgra(pixels, w, h, cx + 6, cy + 3, 1, 3, col);
            true
        }
        "Audio" => {
            // Speaker cone + waves
            fill_rect_bgra(pixels, w, h, cx - 6, cy - 2, 3, 5, col);
            fill_rect_bgra(pixels, w, h, cx - 3, cy - 3, 1, 7, col);
            fill_rect_bgra(pixels, w, h, cx - 2, cy - 4, 1, 9, col);
            fill_rect_bgra(pixels, w, h, cx - 1, cy - 5, 1, 11, col);
            fill_rect_bgra(pixels, w, h, cx + 2, cy - 2, 1, 5, col);
            fill_rect_bgra(pixels, w, h, cx + 4, cy - 4, 1, 9, col);
            true
        }
        "Mic" => {
            // Microphone capsule + stand
            stroke_rect_bgra(pixels, w, h, cx - 2, cy - 6, 5, 7, col);
            fill_rect_bgra(pixels, w, h, cx - 4, cy - 1, 1, 3, col);
            fill_rect_bgra(pixels, w, h, cx + 4, cy - 1, 1, 3, col);
            fill_rect_bgra(pixels, w, h, cx - 3, cy + 2, 7, 1, col);
            fill_rect_bgra(pixels, w, h, cx, cy + 3, 1, 3, col);
            fill_rect_bgra(pixels, w, h, cx - 3, cy + 5, 7, 1, col);
            true
        }
        "Video" => {
            // Filmstrip frame
            stroke_rect_bgra(pixels, w, h, cx - 6, cy - 4, 13, 9, col);
            fill_rect_bgra(pixels, w, h, cx - 3, cy - 4, 1, 9, col);
            fill_rect_bgra(pixels, w, h, cx + 3, cy - 4, 1, 9, col);
            for sy in [-2, 0, 2] {
                fill_rect_bgra(pixels, w, h, cx - 5, cy + sy, 2, 1, col);
                fill_rect_bgra(pixels, w, h, cx + 4, cy + sy, 2, 1, col);
            }
            true
        }
        "Camera" => {
            // Video camera body + lens
            stroke_rect_bgra(pixels, w, h, cx - 6, cy - 4, 9, 9, col);
            fill_rect_bgra(pixels, w, h, cx + 3, cy - 1, 1, 3, col);
            fill_rect_bgra(pixels, w, h, cx + 4, cy - 2, 1, 5, col);
            fill_rect_bgra(pixels, w, h, cx + 5, cy - 3, 1, 7, col);
            true
        }
        "Text" => {
            // Serif T
            fill_rect_bgra(pixels, w, h, cx - 4, cy - 5, 9, 1, col);
            fill_rect_bgra(pixels, w, h, cx - 4, cy - 5, 1, 2, col);
            fill_rect_bgra(pixels, w, h, cx + 4, cy - 5, 1, 2, col);
            fill_rect_bgra(pixels, w, h, cx, cy - 5, 1, 11, col);
            fill_rect_bgra(pixels, w, h, cx - 2, cy + 5, 5, 1, col);
            true
        }
        "Light" => {
            // Lightbulb
            circle_outline(pixels, cx, cy - 2, 4);
            fill_rect_bgra(pixels, w, h, cx - 2, cy + 2, 5, 2, col);
            fill_rect_bgra(pixels, w, h, cx - 1, cy + 5, 3, 1, col);
            true
        }
        "Fade" => {
            // Two vertical fader sliders
            fill_rect_bgra(pixels, w, h, cx - 3, cy - 5, 1, 11, col);
            fill_rect_bgra(pixels, w, h, cx - 5, cy - 2, 5, 2, col);
            fill_rect_bgra(pixels, w, h, cx + 3, cy - 5, 1, 11, col);
            fill_rect_bgra(pixels, w, h, cx + 1, cy + 2, 5, 2, col);
            true
        }
        "Network" => {
            // 6-ray network star
            fill_rect_bgra(pixels, w, h, cx, cy - 5, 1, 11, col);
            fill_rect_bgra(pixels, w, h, cx - 5, cy, 11, 1, col);
            for d in -3..=3 {
                px(pixels, cx + d, cy + d);
                px(pixels, cx + d, cy - d);
            }
            true
        }
        "MIDI" => {
            // 5-pin MIDI DIN circle
            circle_outline(pixels, cx, cy, 5);
            for &(dx, dy) in &[(-2, -1), (0, -2), (2, -1), (-2, 1), (2, 1)] {
                px(pixels, cx + dx, cy + dy);
            }
            true
        }
        "MIDI File" => {
            // Musical eighth note
            fill_rect_bgra(pixels, w, h, cx - 3, cy + 2, 3, 3, col);
            fill_rect_bgra(pixels, w, h, cx + 2, cy + 1, 3, 3, col);
            fill_rect_bgra(pixels, w, h, cx - 1, cy - 4, 1, 7, col);
            fill_rect_bgra(pixels, w, h, cx + 4, cy - 5, 1, 7, col);
            fill_rect_bgra(pixels, w, h, cx - 1, cy - 5, 6, 2, col);
            true
        }
        "Timecode" => {
            // Clock
            circle_outline(pixels, cx, cy, 5);
            fill_rect_bgra(pixels, w, h, cx, cy - 3, 1, 4, col);
            fill_rect_bgra(pixels, w, h, cx, cy, 3, 1, col);
            true
        }
        "Start" => {
            circle_outline(pixels, cx, cy, 5);
            fill_rect_bgra(pixels, w, h, cx - 2, cy - 3, 1, 7, col);
            fill_rect_bgra(pixels, w, h, cx - 1, cy - 2, 1, 5, col);
            fill_rect_bgra(pixels, w, h, cx, cy - 1, 1, 3, col);
            px(pixels, cx + 1, cy);
            true
        }
        "Stop" => {
            circle_outline(pixels, cx, cy, 5);
            fill_rect_bgra(pixels, w, h, cx - 2, cy - 2, 5, 5, col);
            true
        }
        "Pause" => {
            circle_outline(pixels, cx, cy, 5);
            fill_rect_bgra(pixels, w, h, cx - 2, cy - 2, 1, 5, col);
            fill_rect_bgra(pixels, w, h, cx + 1, cy - 2, 1, 5, col);
            true
        }
        "Load" => {
            circle_outline(pixels, cx, cy, 5);
            fill_rect_bgra(pixels, w, h, cx, cy - 4, 4, 4, col);
            true
        }
        "Reset" => {
            circle_outline(pixels, cx, cy, 5);
            fill_rect_bgra(pixels, w, h, cx - 2, cy - 2, 1, 5, col);
            fill_rect_bgra(pixels, w, h, cx, cy - 1, 1, 3, col);
            fill_rect_bgra(pixels, w, h, cx + 1, cy - 2, 1, 5, col);
            true
        }
        "Devamp" => {
            circle_outline(pixels, cx, cy, 4);
            fill_rect_bgra(pixels, w, h, cx + 2, cy - 5, 3, 2, col);
            true
        }
        "GoTo" => {
            fill_rect_bgra(pixels, w, h, cx - 5, cy, 9, 1, col);
            px(pixels, cx + 2, cy - 2);
            px(pixels, cx + 3, cy - 1);
            px(pixels, cx + 4, cy);
            px(pixels, cx + 3, cy + 1);
            px(pixels, cx + 2, cy + 2);
            true
        }
        "Target" => {
            circle_outline(pixels, cx, cy, 5);
            fill_rect_bgra(pixels, w, h, cx - 1, cy - 1, 3, 3, col);
            true
        }
        "Arm" => {
            circle_outline(pixels, cx, cy + 1, 4);
            fill_rect_bgra(pixels, w, h, cx, cy - 5, 1, 5, col);
            true
        }
        "Disarm" => {
            circle_outline(pixels, cx, cy, 5);
            fill_rect_bgra(pixels, w, h, cx, cy - 3, 1, 6, col);
            true
        }
        "Wait" => {
            // Hourglass
            fill_rect_bgra(pixels, w, h, cx - 3, cy - 5, 7, 1, col);
            fill_rect_bgra(pixels, w, h, cx - 3, cy + 5, 7, 1, col);
            fill_rect_bgra(pixels, w, h, cx - 2, cy - 4, 5, 2, col);
            fill_rect_bgra(pixels, w, h, cx - 1, cy - 2, 3, 5, col);
            fill_rect_bgra(pixels, w, h, cx - 2, cy + 3, 5, 2, col);
            true
        }
        "Memo" => {
            // Speech bubble
            stroke_rect_bgra(pixels, w, h, cx - 5, cy - 4, 11, 7, col);
            fill_rect_bgra(pixels, w, h, cx - 3, cy - 1, 1, 1, col);
            fill_rect_bgra(pixels, w, h, cx, cy - 1, 1, 1, col);
            fill_rect_bgra(pixels, w, h, cx + 3, cy - 1, 1, 1, col);
            fill_rect_bgra(pixels, w, h, cx - 2, cy + 3, 2, 2, col);
            true
        }
        "Script" => {
            // 4-dot grid
            fill_rect_bgra(pixels, w, h, cx - 3, cy - 3, 2, 2, col);
            fill_rect_bgra(pixels, w, h, cx + 1, cy - 3, 2, 2, col);
            fill_rect_bgra(pixels, w, h, cx - 3, cy + 1, 2, 2, col);
            fill_rect_bgra(pixels, w, h, cx + 1, cy + 1, 2, 2, col);
            true
        }
        _ => false,
    }
}
static CELL_TEXT_FIELDS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static CELL_SMALL_LABELS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static CELL_IMAGE_VIEWS: Mutex<Option<HashMap<usize, usize>>> = Mutex::new(None);
static ATTRIBUTED_STRINGS: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);
static VIEW_IDENTIFIERS: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);
static VIEW_TOOLTIPS: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);
static NSIMAGE_NAMES: Mutex<Option<HashMap<usize, String>>> = Mutex::new(None);
static SPLIT_DIVIDER_POS: Mutex<Option<HashMap<(usize, isize), f64>>> = Mutex::new(None);
#[derive(Clone, Copy)]
struct BezierPathInfo {
    rect: darwin_gui::coregraphics::CGRect,
    rx: f64,
    ry: f64,
    line_width: f64,
}

static NSCOLOR_RGBA: Mutex<Option<HashMap<usize, [f64; 4]>>> = Mutex::new(None);
static BEZIER_PATH_RECTS: Mutex<Option<HashMap<usize, BezierPathInfo>>> = Mutex::new(None);
static NS_GRADIENTS: Mutex<Option<HashMap<usize, Vec<(f64, [f64; 4])>>>> = Mutex::new(None);
static SCROLL_VIEW_FLAGS: Mutex<Option<HashMap<usize, (bool, bool)>>> = Mutex::new(None);
static SCROLL_VIEW_SCROLLERS: Mutex<Option<HashMap<usize, (usize, usize)>>> = Mutex::new(None);

thread_local! {
    static IN_SPLIT_DELEGATE: Cell<bool> = const { Cell::new(false) };
}

#[allow(dead_code)]
fn notify_split_view_did_resize(sv: *mut c_void) {
    if IN_SPLIT_DELEGATE.with(|c| c.get()) {
        return;
    }
    let del = WINDOW_DELEGATES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(sv as usize)).copied())
        .unwrap_or(0);
    if !is_valid_ptr(del) {
        return;
    }
    let sel = sel_register_name(c"splitViewDidResizeSubviews:".as_ptr());
    let imp = resolve_macho_imp(del as *mut c_void, sel);
    if imp != 0 {
        IN_SPLIT_DELEGATE.with(|c| c.set(true));
        let notif = NsNotificationObj {
            isa: &raw const OBJC_CLASS_NSNOTIFICATION,
            name: cf::create_cf_string_from_str("NSSplitViewDidResizeSubviewsNotification"),
            object: sv,
            user_info: core::ptr::null_mut(),
        };
        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
            unsafe { core::mem::transmute(imp) };
        f(del as *mut c_void, sel, (&raw const notif) as *mut c_void);
        IN_SPLIT_DELEGATE.with(|c| c.set(false));
    }
}

#[allow(dead_code)]
fn constrain_split_divider_pos(sv: *mut c_void, pos: f64, idx: isize, max_dim: f64) -> f64 {
    let mut lo = 0.0f64;
    let mut hi = max_dim.max(0.0);
    if IN_SPLIT_DELEGATE.with(|c| c.get()) {
        return pos.clamp(lo, hi);
    }
    let del = WINDOW_DELEGATES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(sv as usize)).copied())
        .unwrap_or(0);
    if is_valid_ptr(del) {
        IN_SPLIT_DELEGATE.with(|c| c.set(true));
        let min_sel = sel_register_name(c"splitView:constrainMinCoordinate:ofSubviewAt:".as_ptr());
        let min_imp = resolve_macho_imp(del as *mut c_void, min_sel);
        if min_imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, f64, isize) -> f64 =
                unsafe { core::mem::transmute(min_imp) };
            let v = f(del as *mut c_void, min_sel, sv, lo, idx);
            if v.is_finite() && v >= 0.0 && v <= hi {
                lo = v;
            }
        }
        let max_sel = sel_register_name(c"splitView:constrainMaxCoordinate:ofSubviewAt:".as_ptr());
        let max_imp = resolve_macho_imp(del as *mut c_void, max_sel);
        if max_imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, f64, isize) -> f64 =
                unsafe { core::mem::transmute(max_imp) };
            let v = f(del as *mut c_void, max_sel, sv, hi, idx);
            if v.is_finite() && v >= lo && v <= max_dim {
                hi = v;
            }
        }
        IN_SPLIT_DELEGATE.with(|c| c.set(false));
    }
    pos.clamp(lo, hi.max(lo))
}

#[repr(C)]
struct NsGraphicsContextObj {
    isa: *const ObjcClass,
    cg_ctx: *mut c_void,
    flipped: bool,
}

thread_local! {
    static CURRENT_NS_GRAPHICS_CTX: Cell<usize> = const { Cell::new(0) };
}

pub fn current_cg_context() -> *mut c_void {
    let ptr = CURRENT_NS_GRAPHICS_CTX.with(|c| c.get());
    if ptr == 0 {
        return core::ptr::null_mut();
    }
    unsafe { (*(ptr as *const NsGraphicsContextObj)).cg_ctx }
}

fn alloc_ns_color(rgba: [f64; 4]) -> *mut c_void {
    let obj = objc_alloc((&raw const OBJC_CLASS_NSCOLOR) as *mut c_void);
    if !obj.is_null() {
        NSCOLOR_RGBA
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(obj as usize, rgba);
    }
    obj
}

fn cached_car_colors() -> &'static HashMap<String, [f64; 4]> {
    static CAR_COLORS: std::sync::OnceLock<HashMap<String, [f64; 4]>> = std::sync::OnceLock::new();
    CAR_COLORS.get_or_init(|| crate::car::load_bundle_car_colors(&main_bundle_root()))
}

fn cached_car_images() -> &'static HashMap<String, crate::car::CarImage> {
    static CAR_IMAGES: std::sync::OnceLock<HashMap<String, crate::car::CarImage>> =
        std::sync::OnceLock::new();
    CAR_IMAGES.get_or_init(|| crate::car::load_bundle_car_images(&main_bundle_root()))
}

fn lookup_car_image(name: &str) -> Option<&'static crate::car::CarImage> {
    if name.is_empty() {
        return None;
    }
    let map = cached_car_images();
    if let Some(img) = map.get(name) {
        return Some(img);
    }
    let stem = name
        .strip_suffix(".png")
        .unwrap_or(name)
        .strip_suffix("@2x")
        .or_else(|| name.strip_suffix(".png").unwrap_or(name).strip_suffix("@1x"))
        .unwrap_or_else(|| name.strip_suffix(".png").unwrap_or(name));
    if let Some(img) = map.get(stem) {
        return Some(img);
    }
    let lower = stem.to_ascii_lowercase();
    map.get(&lower)
}

fn read_ns_color_rgba(obj: *const c_void) -> Option<[f64; 4]> {
    if obj.is_null() {
        return None;
    }
    NSCOLOR_RGBA
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(obj as usize)).copied())
}

fn cached_app_icon_bgra() -> Option<&'static (u32, u32, Vec<u8>)> {
    static APP_ICON: std::sync::OnceLock<Option<(u32, u32, Vec<u8>)>> = std::sync::OnceLock::new();
    APP_ICON
        .get_or_init(|| {
            let root = main_bundle_root();
            let res = root.join("Contents/Resources");
            let info = std::fs::read_to_string(root.join("Contents/Info.plist")).unwrap_or_default();
            let mut candidates = Vec::new();
            if let Some(icon_name) = info_plist_string(&info, "CFBundleIconFile") {
                if icon_name.ends_with(".icns") {
                    candidates.push(res.join(&icon_name));
                } else {
                    candidates.push(res.join(format!("{icon_name}.icns")));
                }
            }
            candidates.push(res.join("AppIcon.icns"));
            for path in candidates {
                if let Ok(bytes) = std::fs::read(&path) {
                    if let Some(decoded) = darwin_gui::coregraphics::decode_icns_bgra(&bytes) {
                        return Some(decoded);
                    }
                }
            }
            None
        })
        .as_ref()
}
static SHARED_DOC_CONTROLLER: AtomicUsize = AtomicUsize::new(0);
static OPEN_DOCUMENTS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
static DOC_WINDOW_CONTROLLERS: Mutex<Option<HashMap<usize, Vec<usize>>>> = Mutex::new(None);

fn default_document_type_and_class() -> (Option<String>, Option<String>) {
    let info_path = main_bundle_root().join("Contents/Info.plist");
    let Ok(info) = std::fs::read_to_string(&info_path) else {
        return (None, None);
    };
    (
        info_plist_string(&info, "CFBundleTypeName"),
        info_plist_string(&info, "NSDocumentClass"),
    )
}

fn ensure_window_controller_loaded(ctrl: *mut c_void) -> *mut c_void {
    if ctrl.is_null() {
        return core::ptr::null_mut();
    }
    if let Some(w) = WINDOW_CTRL_WINDOWS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(ctrl as usize)).copied())
        .filter(|&w| w != 0)
    {
        return w as *mut c_void;
    }
    let owner = WINDOW_CTRL_OWNERS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(ctrl as usize)).copied())
        .filter(|&o| o != 0)
        .map(|o| o as *mut c_void)
        .unwrap_or(ctrl);
    let nib_name = WINDOW_CTRL_NIBS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(ctrl as usize)).cloned())
        .or_else(|| {
            let sel = sel_register_name(c"windowNibName".as_ptr());
            if resolve_macho_imp(ctrl, sel) != 0 {
                let r = msg_send0(ctrl, c"windowNibName");
                cf::read_cf_string(r)
            } else {
                None
            }
        });
    if let Some(name) = nib_name.filter(|s| !s.is_empty()) {
        let will_load = sel_register_name(c"windowWillLoad".as_ptr());
        if resolve_macho_imp(ctrl, will_load) != 0 {
            msg_send0(ctrl, c"windowWillLoad");
        }
        let res_dir = main_bundle_root().join("Contents/Resources");
        let first_win = load_main_nib(&res_dir, &name, owner);
        let resolved_win = WINDOW_CTRL_WINDOWS
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(ctrl as usize)).copied())
            .filter(|&w| w != 0)
            .map(|w| w as *mut c_void)
            .unwrap_or_else(|| {
                if !first_win.is_null() {
                    WINDOW_CTRL_WINDOWS
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(ctrl as usize, first_win as usize);
                }
                first_win
            });
        if !resolved_win.is_null() {
            WINDOW_TO_CTRL
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(resolved_win as usize, ctrl as usize);
            let did_load = sel_register_name(c"windowDidLoad".as_ptr());
            if resolve_macho_imp(ctrl, did_load) != 0 {
                msg_send0(ctrl, c"windowDidLoad");
            }
            let doc = WINDOW_CTRL_DOCS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(ctrl as usize)).copied())
                .unwrap_or(0) as *mut c_void;
            if !doc.is_null() {
                let doc_did_load = sel_register_name(c"windowControllerDidLoadNib:".as_ptr());
                if resolve_macho_imp(doc, doc_did_load) != 0 {
                    msg_send1(doc, doc_did_load, ctrl);
                }
            }
            return resolved_win;
        }
    }
    core::ptr::null_mut()
}

fn ensure_view_controller_loaded(ctrl: *mut c_void) -> *mut c_void {
    if ctrl.is_null() {
        return core::ptr::null_mut();
    }
    if let Some(v) = VIEW_CTRL_VIEWS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(ctrl as usize)).copied())
        .filter(|&v| v != 0)
    {
        return v as *mut c_void;
    }
    let already = VIEW_CTRL_LOADED
        .lock()
        .unwrap()
        .get_or_insert_with(HashSet::new)
        .contains(&(ctrl as usize));
    if already {
        return core::ptr::null_mut();
    }
    VIEW_CTRL_LOADED
        .lock()
        .unwrap()
        .get_or_insert_with(HashSet::new)
        .insert(ctrl as usize);
    let nib_name = VIEW_CTRL_NIBS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(ctrl as usize)).cloned())
        .or_else(|| {
            let sel = sel_register_name(c"nibName".as_ptr());
            if resolve_macho_imp(ctrl, sel) != 0 {
                let r = msg_send0(ctrl, c"nibName");
                cf::read_cf_string(r)
            } else {
                None
            }
        });
    if let Some(name) = nib_name.filter(|s| !s.is_empty()) {
        let res_dir = main_bundle_root().join("Contents/Resources");
        let _ = load_main_nib(&res_dir, &name, ctrl);
        let did_load = sel_register_name(c"viewDidLoad".as_ptr());
        if resolve_macho_imp(ctrl, did_load) != 0 {
            msg_send0(ctrl, c"viewDidLoad");
        }
    }
    VIEW_CTRL_VIEWS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&(ctrl as usize)).copied())
        .unwrap_or(0) as *mut c_void
}

fn format_ns_string(fmt: &str, args: &[usize], fargs: &[f64]) -> String {
    let mut out = String::with_capacity(fmt.len() + 32);
    let bytes = fmt.as_bytes();
    let mut i = 0;
    let mut ai = 0;
    let mut fai = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'%' {
                i += 1;
            }
            out.push_str(&fmt[start..i]);
            continue;
        }
        i += 1;
        if i >= bytes.len() {
            out.push('%');
            break;
        }
        if bytes[i] == b'%' {
            out.push('%');
            i += 1;
            continue;
        }
        // Skip flags, width, precision, length modifiers
        while i < bytes.len() && matches!(bytes[i], b'-' | b'+' | b' ' | b'#' | b'0') {
            i += 1;
        }
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let mut prec: Option<usize> = None;
        if i < bytes.len() && bytes[i] == b'.' {
            i += 1;
            let pstart = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i > pstart {
                prec = std::str::from_utf8(&bytes[pstart..i]).ok().and_then(|s| s.parse().ok());
            }
        }
        let mut long_mod = false;
        while i < bytes.len() && matches!(bytes[i], b'l' | b'h' | b'z' | b'j' | b't' | b'q') {
            long_mod = true;
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let spec = bytes[i];
        i += 1;
        let is_float_spec = matches!(spec, b'f' | b'F' | b'g' | b'G' | b'e' | b'E');
        let arg = if is_float_spec {
            0
        } else {
            let v = args.get(ai).copied().unwrap_or(0);
            ai += 1;
            v
        };
        match spec {
            b'@' => {
                if arg == 0 {
                    out.push_str("(null)");
                } else if let Some(s) = cf::read_cf_string(arg as *const c_void) {
                    out.push_str(&s);
                } else {
                    let mut n: i64 = 0;
                    if cf::cf_number_get_value(arg as *const c_void, 4, (&raw mut n) as *mut c_void)
                        != 0
                    {
                        out.push_str(&n.to_string());
                    } else {
                        let desc = msg_send0(arg as *mut c_void, c"description");
                        if let Some(s) = cf::read_cf_string(desc) {
                            out.push_str(&s);
                        }
                    }
                }
            }
            b'd' | b'i' => {
                let v = if long_mod { arg as isize as i64 } else { arg as i32 as i64 };
                out.push_str(&v.to_string());
            }
            b'u' => {
                let v = if long_mod { arg as u64 } else { arg as u32 as u64 };
                out.push_str(&v.to_string());
            }
            b'x' => {
                let v = if long_mod { arg as u64 } else { arg as u32 as u64 };
                out.push_str(&format!("{v:x}"));
            }
            b'X' => {
                let v = if long_mod { arg as u64 } else { arg as u32 as u64 };
                out.push_str(&format!("{v:X}"));
            }
            b'p' => out.push_str(&format!("0x{arg:x}")),
            b's' => {
                if arg != 0 {
                    let s = unsafe { CStr::from_ptr(arg as *const c_char) }.to_string_lossy();
                    out.push_str(&s);
                } else {
                    out.push_str("(null)");
                }
            }
            b'c' => {
                if let Some(ch) = char::from_u32((arg & 0x7f) as u32) {
                    out.push(ch);
                }
            }
            b'C' => {
                if let Some(ch) = char::from_u32((arg & 0xffff) as u32) {
                    out.push(ch);
                }
            }
            b'f' | b'F' | b'g' | b'G' | b'e' | b'E' => {
                let v = fargs.get(fai).copied().unwrap_or(0.0);
                fai += 1;
                if matches!(spec, b'g' | b'G') && prec.is_none() {
                    if (v - v.round()).abs() < 1e-6 {
                        out.push_str(&format!("{:.0}", v));
                    } else {
                        out.push_str(&format!("{v:.2}"));
                    }
                } else {
                    let p = prec.unwrap_or(2).min(8);
                    out.push_str(&format!("{v:.p$}"));
                }
            }
            _ => {
                out.push('%');
                out.push(spec as char);
            }
        }
    }
    out
}

fn fill_rect_bgra(
    buf: &mut [u8],
    bw: usize,
    bh: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    bgra: [u8; 4],
) {
    let x0 = x.max(0) as usize;
    let y0 = y.max(0) as usize;
    let x1 = (x + w).min(bw as i32).max(0) as usize;
    let y1 = (y + h).min(bh as i32).max(0) as usize;
    for py in y0..y1 {
        let row = py * bw * 4;
        for px in x0..x1 {
            let i = row + px * 4;
            buf[i..i + 4].copy_from_slice(&bgra);
        }
    }
}

fn stroke_rect_bgra(
    buf: &mut [u8],
    bw: usize,
    bh: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    bgra: [u8; 4],
) {
    fill_rect_bgra(buf, bw, bh, x, y, w, 1, bgra);
    fill_rect_bgra(buf, bw, bh, x, y + h - 1, w, 1, bgra);
    fill_rect_bgra(buf, bw, bh, x, y, 1, h, bgra);
    fill_rect_bgra(buf, bw, bh, x + w - 1, y, 1, h, bgra);
}

fn collect_live_controls_for_window(nswin: usize, win_w: f64, win_h: f64) -> Vec<NibControlEntry> {
    let root_cv = WINDOW_VIEWS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&nswin).copied())
        .unwrap_or(0);
    if root_cv == 0 {
        return NIB_WINDOW_CONTROLS
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&nswin).cloned())
            .unwrap_or_default();
    }

    // Snapshot needed maps briefly to avoid holding multiple locks while recursing.
    let subviews_map = VIEW_SUBVIEWS
        .lock()
        .unwrap()
        .clone()
        .unwrap_or_default();
    let frames_map = WINDOW_FRAMES
        .lock()
        .unwrap()
        .clone()
        .unwrap_or_default();
    let hidden_map = VIEW_HIDDEN
        .lock()
        .unwrap()
        .clone()
        .unwrap_or_default();
    let meta_map = NIB_VIEW_META
        .lock()
        .unwrap()
        .clone()
        .unwrap_or_default();
    let divider_map = SPLIT_DIVIDER_POS
        .lock()
        .unwrap()
        .clone()
        .unwrap_or_default();

    let mut out = Vec::new();
    #[allow(clippy::too_many_arguments)]
    fn walk(
        view: usize,
        ox: f64,
        oy: f64,
        sx: f64,
        sy: f64,
        parent_w: f64,
        parent_h: f64,
        parent_flipped: bool,
        subviews_map: &HashMap<usize, Vec<usize>>,
        frames_map: &HashMap<usize, darwin_gui::coregraphics::CGRect>,
        hidden_map: &HashMap<usize, bool>,
        meta_map: &HashMap<usize, NibViewMeta>,
        divider_map: &HashMap<(usize, isize), f64>,
        out: &mut Vec<NibControlEntry>,
        visited: &mut HashSet<usize>,
        depth: usize,
    ) {
        if depth > 28 || !visited.insert(view) {
            return;
        }
        if hidden_map.get(&view).copied().unwrap_or(false) {
            return;
        }
        let rect = frames_map.get(&view).copied().unwrap_or(
            darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                size: darwin_gui::coregraphics::CGSize {
                    width: parent_w,
                    height: parent_h,
                },
            },
        );
        let is_table_doc = meta_map.get(&view).is_some_and(|m| {
            m.class_name.contains("OutlineView") || m.class_name.contains("TableView")
        });
        let raw_w = if is_table_doc && parent_w > 20.0 {
            parent_w / sx.max(0.01)
        } else if rect.size.width > 0.0 {
            rect.size.width
        } else {
            parent_w
        };
        let raw_h = if is_table_doc && parent_h > 20.0 {
            parent_h / sy.max(0.01)
        } else if rect.size.height > 0.0 {
            rect.size.height
        } else {
            parent_h
        };

        // Fit oversized dynamically-inserted nib subtrees horizontally, but never squish vertically:
        // keep 1:1 vertical scale and top-align oversized containers so top decks/toolbars/headers
        // never compress or overlap when the window is tiled or resized shorter.
        let (local_sx, local_sy) = if depth > 0 && parent_w > 40.0 && parent_h > 40.0 {
            let fx = if raw_w * sx > parent_w * 1.05 {
                parent_w / raw_w
            } else {
                sx
            };
            (fx, sy)
        } else {
            (sx, sy)
        };

        let ax = ox + rect.origin.x * sx;
        let ay = if is_table_doc && raw_h >= parent_h - 1.0 {
            oy
        } else if depth > 0 && !parent_flipped && parent_h > 40.0 && raw_h * local_sy > parent_h * 1.05 {
            oy + parent_h - raw_h * local_sy
        } else if parent_flipped {
            oy + parent_h - (rect.origin.y * sy + raw_h * local_sy)
        } else {
            oy + rect.origin.y * sy
        };
        let aw = raw_w * local_sx;
        let ah = raw_h * local_sy;

        let is_flipped = {
            let sel = sel_register_name(c"isFlipped".as_ptr());
            let imp = resolve_macho_imp(view as *mut c_void, sel);
            if imp != 0 {
                let f: extern "C" fn(*mut c_void, *const c_char) -> u8 =
                    unsafe { core::mem::transmute(imp) };
                f(view as *mut c_void, sel) != 0
            } else {
                meta_map.get(&view).is_some_and(|m| {
                    m.class_name.contains("SplitView")
                        || m.class_name.contains("ClipView")
                        || m.class_name.contains("TableView")
                        || m.class_name.contains("OutlineView")
                })
            }
        };

        if let Some(meta) = meta_map.get(&view) {
            let has_custom_draw =
                resolve_macho_imp(view as *mut c_void, sel_register_name(c"drawRect:".as_ptr()))
                    != 0;
            if meta.kind != crate::nib::NibViewKind::Container || has_custom_draw {
                out.push(NibControlEntry {
                    view,
                    kind: meta.kind,
                    class_name: meta.class_name.clone(),
                    title: meta.title.clone(),
                    image_name: meta.image_name.clone(),
                    bordered: meta.bordered,
                    is_default: meta.is_default,
                    segments: meta.segments.clone(),
                    columns: meta.columns.clone(),
                    x: ax,
                    y: ay,
                    w: aw,
                    h: ah,
                    font_size: meta.font_size,
                    alignment: meta.alignment,
                    action: meta.action,
                    target: meta.target,
                });
            }
        }

        if let Some(children) = subviews_map.get(&view) {
            // If a SplitView has multiple visible arranged subviews that all start at (0,0),
            // stack them cleanly top-to-bottom so the Deck and Cue List don't overlap.
            let is_split = meta_map
                .get(&view)
                .is_some_and(|m| m.class_name.contains("SplitView"));
            let is_tab_bar = meta_map
                .get(&view)
                .is_some_and(|m| m.class_name.contains("TabBarView"));
            let is_vert_split = meta_map
                .get(&view)
                .is_some_and(|m| m.is_vertical);
            let visible_children: Vec<usize> = children
                .iter()
                .copied()
                .filter(|c| !hidden_map.get(c).copied().unwrap_or(false))
                .collect();
            let div0 = divider_map.get(&(view, 0)).copied();
            let div1 = divider_map.get(&(view, 1)).copied();
            if is_tab_bar && !visible_children.is_empty() {
                // Lay out TabBarView tabs horizontally, vertically centered inside TabBarView.
                let n = visible_children.len();
                let tab_w = if n == 1 { aw } else { (aw / (n as f64)).max(80.0) };
                for (ti, &ch) in visible_children.iter().enumerate() {
                    let prev_len = out.len();
                    walk(
                        ch,
                        ax + (ti as f64) * tab_w,
                        ay,
                        local_sx,
                        local_sy,
                        tab_w,
                        ah,
                        false,
                        subviews_map,
                        frames_map,
                        hidden_map,
                        meta_map,
                        divider_map,
                        out,
                        visited,
                        depth + 1,
                    );
                    let tab_x = ax + (ti as f64) * tab_w;
                    for entry in &mut out[prev_len..] {
                        entry.x = tab_x;
                        entry.w = tab_w;
                        entry.y = ay;
                        entry.h = ah;
                    }
                }
                return;
            }
            // Lay out a container of multiple horizontal button-bar pill groups (e.g. QLab's 7 CueBars)
            // evenly across the window width so all 25 cue buttons fit cleanly without clipping.
            let is_btn_bar_group = |v: usize| -> usize {
                subviews_map.get(&v).map_or(0, |kids| {
                    let vis: Vec<usize> = kids
                        .iter()
                        .copied()
                        .filter(|k| !hidden_map.get(k).copied().unwrap_or(false))
                        .collect();
                    if !vis.is_empty()
                        && vis.iter().all(|k| {
                            meta_map
                                .get(k)
                                .is_some_and(|m| m.kind == crate::nib::NibViewKind::Button)
                        })
                    {
                        vis.len()
                    } else {
                        0
                    }
                })
            };
            let btn_groups: Vec<(usize, usize)> = visible_children
                .iter()
                .copied()
                .filter_map(|c| {
                    let cnt = is_btn_bar_group(c);
                    if cnt > 0 { Some((c, cnt)) } else { None }
                })
                .collect();
            if !is_split && !is_tab_bar && btn_groups.len() >= 4 {
                let total_btns: usize = btn_groups.iter().map(|(_, n)| *n).sum();
                let gap = 8.0;
                let margin = 14.0;
                let group_pad = (btn_groups.len() as f64) * 4.0 + (total_btns as f64);
                let avail = (aw - margin * 2.0 - gap * (btn_groups.len().saturating_sub(1) as f64) - group_pad).max(200.0);
                let btn_w = (avail / (total_btns.max(1) as f64)).clamp(18.0, 28.0);
                let mut cur_x = ax + margin;
                for (grp_view, cnt) in btn_groups {
                    let gw = (cnt as f64) * btn_w + ((cnt.saturating_sub(1)) as f64) * 1.0 + 4.0;
                    if let Some(kids) = subviews_map.get(&grp_view) {
                        let vis_kids: Vec<usize> = kids
                            .iter()
                            .copied()
                            .filter(|k| !hidden_map.get(k).copied().unwrap_or(false))
                            .collect();
                        let mut bx = cur_x + 2.0;
                        for ch in vis_kids {
                            let prev_len = out.len();
                            walk(
                                ch,
                                bx,
                                ay,
                                1.0,
                                1.0,
                                btn_w,
                                ah.clamp(22.0, 30.0),
                                false,
                                subviews_map,
                                frames_map,
                                hidden_map,
                                meta_map,
                                divider_map,
                                out,
                                visited,
                                depth + 1,
                            );
                            for entry in &mut out[prev_len..] {
                                entry.x = bx;
                                entry.w = btn_w;
                                entry.y = ay;
                                entry.h = ah.clamp(22.0, 30.0);
                            }
                            bx += btn_w + 1.0;
                        }
                    }
                    cur_x += gw + gap;
                }
                return;
            }
            // Lay out horizontal button bars (e.g. QLab's 7 CueBar pill groups) when sibling buttons
            // were added via `setSubviews:` / Auto Layout and all start at x == 0.
            let is_horiz_btn_bar = !is_split
                && !is_tab_bar
                && visible_children.len() >= 2
                && visible_children.iter().all(|c| {
                    meta_map
                        .get(c)
                        .is_some_and(|m| m.kind == crate::nib::NibViewKind::Button)
                        && frames_map.get(c).map(|r| r.origin.x.abs() < 1.0).unwrap_or(true)
                });
            if is_horiz_btn_bar {
                let mut cur_x = ax;
                let n = visible_children.len();
                let max_step = if aw > 20.0 {
                    ((aw - (n as f64)) / (n as f64)).max(15.0)
                } else {
                    22.0
                };
                for &ch in &visible_children {
                    let pref_w = frames_map
                        .get(&ch)
                        .map(|r| if r.size.width > 1.0 { r.size.width * local_sx } else { 22.0 })
                        .unwrap_or(22.0);
                    let bw = pref_w.min(max_step).clamp(15.0, 24.0);
                    walk(
                        ch,
                        cur_x,
                        ay,
                        local_sx,
                        local_sy,
                        bw,
                        ah,
                        false,
                        subviews_map,
                        frames_map,
                        hidden_map,
                        meta_map,
                        divider_map,
                        out,
                        visited,
                        depth + 1,
                    );
                    cur_x += bw + 1.0;
                }
                return;
            }
            if is_split && is_vert_split && visible_children.len() == 3 && (div0.is_some() || div1.is_some()) {
                let p0 = div0.unwrap_or(0.0).clamp(0.0, aw);
                let p1 = div1.unwrap_or(aw).clamp(p0, aw);
                let panes = [(0, 0.0, p0), (1, p0, p1 - p0), (2, p1, aw - p1)];
                for (pi, px, pw) in panes {
                    if pw > 8.0 {
                        let ch = visible_children[pi];
                        let ch_raw_w = frames_map.get(&ch).map(|r| r.size.width).unwrap_or(pw).max(1.0);
                        let ch_sx = if ch_raw_w > pw * 1.05 { pw / ch_raw_w } else { local_sx };
                        walk(
                            ch, ax + px, ay, ch_sx, local_sy, pw, ah, false,
                            subviews_map, frames_map, hidden_map, meta_map, divider_map,
                            out, visited, depth + 1,
                        );
                    }
                }
            } else if is_split && is_vert_split && visible_children.len() == 2 && div0.is_some() {
                let pos = div0.unwrap();
                let left_w = pos.clamp(0.0, aw);
                let right_w = (aw - left_w).max(0.0);
                if left_w > 8.0 {
                    let ch = visible_children[0];
                    let ch_raw_w = frames_map.get(&ch).map(|r| r.size.width).unwrap_or(left_w).max(1.0);
                    let ch_sx = if ch_raw_w > left_w * 1.05 { left_w / ch_raw_w } else { local_sx };
                    walk(
                        ch, ax, ay, ch_sx, local_sy, left_w, ah, false,
                        subviews_map, frames_map, hidden_map, meta_map, divider_map,
                        out, visited, depth + 1,
                    );
                }
                if right_w > 8.0 {
                    let ch = visible_children[1];
                    let ch_raw_w = frames_map.get(&ch).map(|r| r.size.width).unwrap_or(right_w).max(1.0);
                    let ch_sx = if ch_raw_w > right_w * 1.05 { right_w / ch_raw_w } else { local_sx };
                    walk(
                        ch, ax + left_w, ay, ch_sx, local_sy, right_w, ah, false,
                        subviews_map, frames_map, hidden_map, meta_map, divider_map,
                        out, visited, depth + 1,
                    );
                }
            } else {
                let overlap_at_zero = is_split
                    && visible_children.len() > 1
                    && visible_children.iter().all(|c| {
                        frames_map
                            .get(c)
                            .map(|r| r.origin.x.abs() < 1.0 && r.origin.y.abs() < 1.0)
                            .unwrap_or(true)
                    });
                if overlap_at_zero {
                    let mut cur_top = ay + ah;
                    let n = visible_children.len();
                    let has_inspector_tail = n == 2
                        && meta_map
                            .get(&visible_children[1])
                            .is_some_and(|m| m.class_name.contains("Inspector"));
                    for (ci, &ch) in visible_children.iter().enumerate() {
                        let ch_h = if ci + 1 == n {
                            (cur_top - ay).max(20.0)
                        } else if has_inspector_tail && ah >= 340.0 {
                            (ah - 215.0).max(140.0)
                        } else {
                            let pref = frames_map
                                .get(&ch)
                                .map(|r| r.size.height * local_sy)
                                .unwrap_or(ah / (n as f64));
                            pref.clamp(48.0, (ah * 0.42).max(48.0))
                        };
                        let ch_y = (cur_top - ch_h).max(ay);
                        walk(
                            ch,
                            ax,
                            ch_y,
                            local_sx,
                            local_sy,
                            aw,
                            ch_h,
                            false,
                            subviews_map,
                            frames_map,
                            hidden_map,
                            meta_map,
                            divider_map,
                            out,
                            visited,
                            depth + 1,
                        );
                        cur_top = ch_y;
                    }
                } else {
                    let tab_bar_bottom_in_parent: Option<f64> = children.iter().find_map(|&ch| {
                        if hidden_map.get(&ch).copied().unwrap_or(false) {
                            return None;
                        }
                        let is_tb = meta_map.get(&ch).is_some_and(|m| m.class_name.contains("TabBarView"));
                        if !is_tb {
                            return None;
                        }
                        let r = frames_map.get(&ch)?;
                        let tb_y = r.origin.y * local_sy;
                        if tb_y > 40.0 && tb_y < ah {
                            Some(tb_y)
                        } else {
                            None
                        }
                    });
                    // In CueTemplatesSettings, InspectorContainerView is inside a flipped NSSplitView (or container)
                    // with h=85 below QLabScrollView (h=351). Give InspectorContainerView 224px and shorten QLabScrollView
                    // so the Cue Inspector fits completely above the Settings footer without clipping.
                    let mut adj_frames_opt: Option<HashMap<usize, darwin_gui::coregraphics::CGRect>> = None;
                    if children.len() >= 2 {
                        let insp_ch = children.iter().copied().find(|c| {
                            !hidden_map.get(c).copied().unwrap_or(false)
                                && meta_map.get(c).is_some_and(|m| m.class_name == "InspectorContainerView")
                        });
                        let scroll_ch = children.iter().copied().find(|c| {
                            !hidden_map.get(c).copied().unwrap_or(false)
                                && meta_map.get(c).is_some_and(|m| m.class_name == "QLabScrollView")
                        });
                        if let (Some(ic), Some(sc)) = (insp_ch, scroll_ch) {
                            if let (Some(ir), Some(sr)) = (frames_map.get(&ic), frames_map.get(&sc)) {
                                if ir.size.height < 180.0 && sr.size.height > 220.0 {
                                    let total_h = ir.size.height + sr.size.height;
                                    let target_ih = 228.0f64.min((total_h - 170.0).max(ir.size.height));
                                    let delta = target_ih - ir.size.height;
                                    if delta > 20.0 {
                                        let mut fm = frames_map.clone();
                                        if is_flipped {
                                            // Flipped NSSplitView: top pane at y=0 (sc), bottom pane below (ic)
                                            if let Some(sr_m) = fm.get_mut(&sc) {
                                                sr_m.size.height = (sr_m.size.height - delta).max(120.0);
                                            }
                                            if let Some(ir_m) = fm.get_mut(&ic) {
                                                ir_m.origin.y = (ir_m.origin.y - delta).max(120.0);
                                                ir_m.size.height += delta;
                                            }
                                        } else {
                                            // Unflipped container: bottom pane at lower y (ic), top pane above (sc)
                                            if let Some(ir_m) = fm.get_mut(&ic) {
                                                ir_m.size.height += delta;
                                            }
                                            if let Some(sr_m) = fm.get_mut(&sc) {
                                                sr_m.origin.y += delta;
                                                sr_m.size.height = (sr_m.size.height - delta).max(120.0);
                                            }
                                        }
                                        // InspectorContainerView is y-up: pin TabBarView to the top of the expanded container
                                        // and place the active inspector pane directly below TabBarView (never double-lifting!).
                                        let new_ih = fm.get(&ic).map(|r| r.size.height).unwrap_or(target_ih);
                                        if let Some(ic_kids) = subviews_map.get(&ic) {
                                            let tb_h = ic_kids
                                                .iter()
                                                .find(|&&k| meta_map.get(&k).is_some_and(|m| m.class_name.contains("TabBarView")))
                                                .and_then(|k| fm.get(k))
                                                .map(|r| r.size.height)
                                                .unwrap_or(30.0);
                                            for &ik in ic_kids {
                                                let is_tb = meta_map.get(&ik).is_some_and(|m| m.class_name.contains("TabBarView"));
                                                if let Some(ikr) = fm.get_mut(&ik) {
                                                    if is_tb {
                                                        ikr.origin.y = (new_ih - tb_h).max(0.0);
                                                    } else {
                                                        ikr.origin.y = (new_ih - tb_h - ikr.size.height).max(0.0);
                                                    }
                                                }
                                            }
                                        }
                                        adj_frames_opt = Some(fm);
                                    }
                                }
                            }
                        }
                    }
                    let fm_ref = adj_frames_opt.as_ref().unwrap_or(frames_map);
                    for &ch in children {
                        let is_tb = meta_map.get(&ch).is_some_and(|m| m.class_name.contains("TabBarView"));
                        let child_parent_h = if !is_tb {
                            tab_bar_bottom_in_parent.unwrap_or(ah)
                        } else {
                            ah
                        };
                        walk(
                            ch,
                            ax,
                            ay,
                            local_sx,
                            local_sy,
                            aw,
                            child_parent_h,
                            is_flipped,
                            subviews_map,
                            fm_ref,
                            hidden_map,
                            meta_map,
                            divider_map,
                            out,
                            visited,
                            depth + 1,
                        );
                    }
                }
            }
        }
    }

    let mut visited = HashSet::new();
    walk(
        root_cv,
        0.0,
        0.0,
        1.0,
        1.0,
        win_w,
        win_h,
        false,
        &subviews_map,
        &frames_map,
        &hidden_map,
        &meta_map,
        &divider_map,
        &mut out,
        &mut visited,
        0,
    );

    if out.is_empty() {
        return NIB_WINDOW_CONTROLS
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&nswin).cloned())
            .unwrap_or_default();
    }
    out
}

fn render_dirty_nib_windows() {
    let dirty: Vec<usize> = {
        let mut guard = NIB_WINDOWS_DIRTY.lock().unwrap();
        guard.as_mut().map(core::mem::take).unwrap_or_default().into_iter().collect()
    };
    if dirty.is_empty() {
        return;
    }
    for nswin in dirty {
        let visible = WINDOW_VISIBLE
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&nswin).copied())
            == Some(true);
        if !visible {
            continue;
        }
        let Some(wid) = win_id_for_window(nswin) else {
            continue;
        };
        let frame = window_frame_or_default(nswin);
        let w = (frame.size.width.round() as usize).clamp(100, 4096);
        let h = (frame.size.height.round() as usize).clamp(60, 4096);
        let controls = collect_live_controls_for_window(nswin, w as f64, h as f64);
        if controls.is_empty() {
            continue;
        }
        if std::env::var_os("MACRUN_TRACE_VIEWS").is_some() {
            eprintln!("[macrun-views] win=0x{nswin:x} ({w}x{h}) controls={}", controls.len());
            for c in &controls {
                eprintln!(
                    "  {:?} cls={:?} rect=({:.0},{:.0},{:.0}x{:.0}) title={:?} img={:?} cols={} segs={:?}",
                    c.kind, c.class_name, c.x, c.y, c.w, c.h, c.title, c.image_name, c.columns.len(), c.segments
                );
            }
        }
        let mut pixels = vec![0u8; w * h * 4];
        // macOS dark-mode window surface (#28282C in BGRA)
        fill_rect_bgra(&mut pixels, w, h, 0, 0, w as i32, h as i32, [0x2C, 0x28, 0x28, 0xFF]);

        // Create a real CGBitmapContext backed by `pixels` so guest `-[NSView drawRect:]`
        // overrides draw in true AppKit pre-order (parent background first, children on top).
        let enable_draw_rect = std::env::var_os("MACRUN_DISABLE_DRAW_RECT").is_none();
        let draw_sel = sel_register_name(c"drawRect:".as_ptr());
        let flipped_sel = sel_register_name(c"isFlipped".as_ptr());
        let cg_ctx = if enable_draw_rect {
            darwin_gui::coregraphics::cg_bitmap_context_create(
                pixels.as_mut_ptr() as *mut c_void,
                w,
                h,
                8,
                w * 4,
                core::ptr::null(),
                0x2006,
            )
        } else {
            core::ptr::null_mut()
        };
        let mut ns_gctx = NsGraphicsContextObj {
            isa: &raw const OBJC_CLASS_NSGRAPHICSCONTEXT,
            cg_ctx,
            flipped: false,
        };
        let prev_gctx = if !cg_ctx.is_null() {
            CURRENT_NS_GRAPHICS_CTX.with(|c| {
                let prev = c.get();
                c.set((&raw mut ns_gctx) as usize);
                prev
            })
        } else {
            0
        };

        // Detect whether Workspace's left Toolbox panel is collapsed/empty so the Cue List expands full-width,
        // and whether InspectorContainerView has no selected cue (empty TabBarView).
        let has_cue_list = controls
            .iter()
            .any(|c| c.class_name == "CueListOutlineView" || c.class_name == "CueListHeaderView");
        let cue_list_shift_x: f64 = if has_cue_list {
            controls
                .iter()
                .find(|c| c.class_name == "CueListOutlineView" || c.class_name == "CueListHeaderView")
                .map(|c| if c.x > 40.0 { c.x } else { 0.0 })
                .unwrap_or(0.0)
        } else {
            0.0
        };
        let cue_list_bounds: Option<(f64, f64)> = if has_cue_list {
            let mut min_y = f64::INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            for c in &controls {
                if c.class_name == "CueListOutlineView" || c.class_name == "CueListHeaderView" {
                    min_y = min_y.min(c.y);
                    max_y = max_y.max(c.y + c.h);
                }
            }
            if min_y < max_y { Some((min_y, max_y)) } else { None }
        } else {
            None
        };
        let inspector_rect: Option<(f64, f64, f64, f64)> = if has_cue_list {
            controls
                .iter()
                .find(|c| c.class_name == "InspectorContainerView" && c.w >= 200.0 && c.h >= 80.0)
                .map(|c| (c.x, c.y, c.w, c.h))
        } else {
            None
        };
        if let Some((_, iy, _, ih)) = inspector_rect {
            let default_sy = ((h as f64 - (iy + ih)).round() as i32 - 5).clamp(165, (h as i32 - 90).max(190));
            WORKSPACE_SPLIT_Y
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .entry(nswin)
                .or_insert(default_sy);
        }
        let cue_bar_y_range: Option<(f64, f64)> = if has_cue_list {
            let mut min_y = f64::INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            for c in &controls {
                if c.class_name == "CueBarIcon"
                    || (c.kind == crate::nib::NibViewKind::Button
                        && matches!(c.title.as_str(), "Group" | "Audio" | "Video" | "Light" | "Fade"))
                {
                    min_y = min_y.min(c.y);
                    max_y = max_y.max(c.y + c.h);
                }
            }
            if min_y < max_y { Some((min_y, max_y)) } else { None }
        } else {
            None
        };
        let inspector_has_tabs = controls.iter().any(|c| {
            c.kind == crate::nib::NibViewKind::Label
                && !c.title.is_empty()
                && c.y >= 340.0
                && c.y <= 385.0
                && c.h <= 32.0
        });
        // Detect a top TabBarView in secondary/Settings windows (e.g. General | File Management | Display,
        // Keyboard | Workspace MIDI | OSC) so overlapping sub-panes shift cleanly below the tab bar.
        let settings_tab_bar: Option<(i32, i32, i32, i32)> = if !has_cue_list {
            controls.iter().find_map(|c| {
                if c.class_name.contains("TabBarView") && c.w >= 200.0 && c.h >= 18.0 && c.h <= 44.0 {
                    let tx = c.x.round() as i32;
                    let ty = (h as f64 - (c.y + c.h)).round() as i32;
                    let tw = c.w.round() as i32;
                    let th = c.h.round() as i32;
                    if ty >= 0 && ty <= 60 {
                        Some((tx, ty, tw, th))
                    } else {
                        None
                    }
                } else {
                    None
                }
            })
        } else {
            None
        };
        let settings_pane_shift_y: i32 = if let Some((tbx, tby, _tbw, tbh)) = settings_tab_bar {
            let tb_bot = tby + tbh;
            let mut min_overlap_ry: Option<i32> = None;
            for c in &controls {
                if c.class_name.contains("TabBarView") || c.kind == crate::nib::NibViewKind::Panel {
                    continue;
                }
                let cx = c.x.round() as i32;
                let cy = (h as f64 - (c.y + c.h)).round() as i32;
                let ch = c.h.round() as i32;
                // Skip the tab labels themselves (they share tby..tb_bot with height == tbh)
                let is_tab_lbl = cy >= tby - 2 && cy <= tby + 2 && (ch - tbh).abs() <= 2;
                if cx >= tbx && !is_tab_lbl && cy < tb_bot && cy + ch < (h as i32) - 48 {
                    min_overlap_ry = Some(min_overlap_ry.map_or(cy, |m| m.min(cy)));
                }
            }
            match min_overlap_ry {
                Some(my) if my < tb_bot => (tb_bot + 10 - my).clamp(0, 80),
                _ => 0,
            }
        } else {
            0
        };
        if std::env::var_os("MACRUN_DUMP_CONTROLS").is_some() {
            eprintln!("[macrun-ctrls] win={:#x} {}x{} count={} shift_x={:.1}", nswin, w, h, controls.len(), cue_list_shift_x);
            for c in &controls {
                let ry_chk = (h as f64 - (c.y + c.h)).round() as i32;
                if !c.title.is_empty()
                    || (ry_chk >= 65 && ry_chk <= 95)
                    || c.class_name.contains("Cue")
                    || c.class_name.contains("Line")
                    || c.class_name.contains("List")
                    || c.class_name.contains("Inspector")
                {
                    let ry_dbg = (h as f64 - (c.y + c.h)).round() as i32;
                    eprintln!(
                        "  {:?} {} ({:.0},{:.0} ry={} {:.0}x{:.0}) title={:?}",
                        c.kind, c.class_name, c.x, c.y, ry_dbg, c.w, c.h, c.title
                    );
                }
            }
        }

        for c in &controls {
            if c.w < 0.5 || c.h < 0.5 {
                continue;
            }
            if c.class_name == "NSProgressIndicator"
                || c.class_name == "F53TableHeaderView"
                || c.class_name == "CueCartView"
                || (has_cue_list && c.class_name == "ToolboxListView")
            {
                continue;
            }
            // Skip empty TabBarView (0 tabs) inside InspectorContainerView or single-page Settings (Audition/Collaboration).
            if c.class_name.contains("TabBarView") {
                let tc_sel = sel_register_name(c"tabCount".as_ptr());
                let tc_imp = resolve_macho_imp(c.view as *mut c_void, tc_sel);
                let n_tabs = if tc_imp != 0 {
                    let f: extern "C" fn(*mut c_void, *const c_char) -> usize =
                        unsafe { core::mem::transmute(tc_imp) };
                    f(c.view as *mut c_void, tc_sel)
                } else {
                    0
                };
                if n_tabs == 0 && (!has_cue_list || !inspector_has_tabs) {
                    continue;
                }
            }
            // Skip QLabScrollView that wraps CueCartView (it sits directly over CueListHeaderView/CueListOutlineView).
            if c.class_name == "QLabScrollView" {
                let wraps_cart = {
                    let subs = VIEW_SUBVIEWS.lock().unwrap();
                    let meta = NIB_VIEW_META.lock().unwrap();
                    subs.as_ref().and_then(|m| m.get(&c.view)).is_some_and(|kids| {
                        kids.iter().any(|k| {
                            meta.as_ref()
                                .and_then(|mp| mp.get(k))
                                .is_some_and(|md| md.class_name == "CueCartView" || md.class_name == "ToolboxListView")
                                || subs.as_ref().and_then(|sm| sm.get(k)).is_some_and(|gk| {
                                    gk.iter().any(|g| {
                                        meta.as_ref()
                                            .and_then(|mp| mp.get(g))
                                            .is_some_and(|md| md.class_name == "CueCartView" || md.class_name == "ToolboxListView")
                                    })
                                })
                        })
                    })
                };
                if wraps_cart {
                    continue;
                }
            }
            // Skip horizontal separator lines / boxes that cut right across the CueBar button row.
            if let Some((cb_min, cb_max)) = cue_bar_y_range {
                if c.h <= 12.0
                    && c.w >= 200.0
                    && c.y + c.h >= cb_min - 4.0
                    && c.y <= cb_max + 4.0
                    && (c.kind == crate::nib::NibViewKind::Panel
                        || c.kind == crate::nib::NibViewKind::Container
                        || c.class_name.contains("Line")
                        || c.class_name.contains("Box"))
                {
                    continue;
                }
            }
            let expand_cuelist = has_cue_list
                && (c.class_name == "CueListOutlineView"
                    || c.class_name == "CueListHeaderView"
                    || (c.class_name == "QLabScrollView" && c.x > 100.0 && c.y >= 380.0 && c.y < 540.0));
            let pre_ry = (h as f64 - (c.y + c.h)).round() as i32;
            if has_cue_list
                && c.kind == crate::nib::NibViewKind::Label
                && pre_ry >= 60
                && pre_ry <= 220
                && matches!(
                    c.title.trim(),
                    "Number" | "Name" | "Target" | "Pre-Wait" | "Duration" | "Post-Wait"
                )
            {
                continue;
            }
            let is_cuebar_top = has_cue_list && pre_ry <= 155 && c.kind == crate::nib::NibViewKind::Button;
            let in_cuelist_band = !is_cuebar_top
                && cue_list_shift_x > 1.0
                && cue_list_bounds.is_some_and(|(min_y, max_y)| {
                    c.y + c.h >= min_y - 4.0 && c.y <= max_y + 4.0 && c.x >= cue_list_shift_x - 8.0
                });
            let (eff_x, eff_w) = if expand_cuelist {
                (0.0, w as f64)
            } else if in_cuelist_band {
                ((c.x - cue_list_shift_x).max(0.0), c.w)
            } else {
                (c.x, c.w)
            };
            let rx = eff_x.round() as i32;
            let raw_ry = (h as f64 - (c.y + c.h)).round() as i32;
            let rw = (eff_w.round() as i32).max(1);
            let rh = (c.h.round() as i32).max(1);
            let is_settings_tab_label = !c.class_name.contains("TabBarView")
                && controls.iter().any(|tb| {
                    if !tb.class_name.contains("TabBarView") || tb.w < 80.0 || tb.h < 16.0 || tb.h > 44.0 {
                        return false;
                    }
                    let tbx = tb.x.round() as i32;
                    let tby = (h as f64 - (tb.y + tb.h)).round() as i32;
                    let tbw = tb.w.round() as i32;
                    let tbh = tb.h.round() as i32;
                    rx >= tbx - 2 && rx + rw <= tbx + tbw + 4 && raw_ry >= tby - 2 && raw_ry <= tby + 2 && (rh - tbh).abs() <= 2
                });
            let is_shiftable_panel = c.kind == crate::nib::NibViewKind::Panel
                && !c.class_name.contains("TabBarView")
                && !c.class_name.contains("SettingsListView")
                && !c.class_name.contains("SettingsPaneContainer")
                && ((rw <= 320 && rh <= 44) || c.class_name.contains("TableView") || c.class_name.contains("OutlineView"));
            let has_settings_sidebar = !has_cue_list && controls.iter().any(|x| x.class_name == "SettingsListView");
            let is_settings_footer_ctrl = has_settings_sidebar
                && c.kind == crate::nib::NibViewKind::Button
                && raw_ry >= (h as i32) - 42
                && matches!(c.title.as_str(), "Import..." | "Export..." | "Done");
            let ry = if settings_pane_shift_y > 0
                && !is_settings_tab_label
                && !is_settings_footer_ctrl
                && !c.class_name.contains("TabBarView")
                && (c.kind != crate::nib::NibViewKind::Panel || is_shiftable_panel)
                && settings_tab_bar.is_some_and(|(tbx, _tby, _tbw, _tbh)| rx >= tbx && raw_ry < (h as i32) - 48)
            {
                raw_ry + settings_pane_shift_y
            } else {
                raw_ry
            };
            // Prevent overflowing Settings pane controls (e.g. Workspace MIDI / OSC bottom rows) from bleeding into the footer bar
            if has_settings_sidebar && !is_settings_footer_ctrl && c.class_name != "SettingsListView" {
                let footer_top = (h as i32) - 38;
                if c.kind != crate::nib::NibViewKind::Panel && ry >= footer_top - 4 {
                    continue;
                }
                if c.kind != crate::nib::NibViewKind::Panel && ry + rh > footer_top && rh <= 42 {
                    continue;
                }
            }
            let mut run_custom_draw = |pixels: &mut [u8], view: usize, x: f64, y: f64, cw: f64, ch: f64| -> bool {
                let _ = pixels;
                if cg_ctx.is_null() || view == 0 {
                    return false;
                }
                let imp = resolve_macho_imp(view as *mut c_void, draw_sel);
                if imp == 0 {
                    return false;
                }
                let is_flipped = {
                    let fimp = resolve_macho_imp(view as *mut c_void, flipped_sel);
                    if fimp != 0 {
                        let ff: extern "C" fn(*mut c_void, *const c_char) -> u8 =
                            unsafe { core::mem::transmute(fimp) };
                        ff(view as *mut c_void, flipped_sel) != 0
                    } else {
                        false
                    }
                };
                unsafe {
                    (*(&raw mut ns_gctx)).flipped = is_flipped;
                }
                darwin_gui::coregraphics::cg_context_save_gstate(cg_ctx);
                darwin_gui::coregraphics::cg_context_set_rgb_fill_color(cg_ctx, 0.0, 0.0, 0.0, 0.0);
                darwin_gui::coregraphics::cg_context_clip_to_rect(
                    cg_ctx,
                    darwin_gui::coregraphics::CGRect {
                        origin: darwin_gui::coregraphics::CGPoint { x, y },
                        size: darwin_gui::coregraphics::CGSize { width: cw, height: ch },
                    },
                );
                if is_flipped {
                    darwin_gui::coregraphics::cg_context_translate_ctm(cg_ctx, x, y + ch);
                    darwin_gui::coregraphics::cg_context_scale_ctm(cg_ctx, 1.0, -1.0);
                } else {
                    darwin_gui::coregraphics::cg_context_translate_ctm(cg_ctx, x, y);
                }
                let f: extern "C" fn(
                    *mut c_void,
                    *const c_char,
                    darwin_gui::coregraphics::CGRect,
                ) = unsafe { core::mem::transmute(imp) };
                f(
                    view as *mut c_void,
                    draw_sel,
                    darwin_gui::coregraphics::CGRect {
                        origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                        size: darwin_gui::coregraphics::CGSize { width: cw, height: ch },
                    },
                );
                darwin_gui::coregraphics::cg_context_restore_gstate(cg_ctx);
                true
            };
            match c.kind {
                crate::nib::NibViewKind::Container => {
                    // In QLab Workspace, skip guest Container drawRect: that overlaps the Cue Toolbar / Header band (y=60..122)
                    // because pre-layout guest dividers draw 2px #666666 lines across the toolbar buttons and column headers.
                    let skip_stray_line = has_cue_list
                        && (c.class_name.contains("SplitView")
                            || c.class_name.contains("Line")
                            || c.class_name.contains("Box")
                            || (rw >= 200 && ry <= 122 && ry + rh >= 60));
                    if !skip_stray_line {
                        let skip_panel_draw = has_cue_list
                        && (c.class_name == "CueListHeaderView"
                            || c.class_name.contains("SplitView")
                            || c.class_name.contains("Line")
                            || (rw >= 200 && ry <= 122 && ry + rh >= 60));
                    if !skip_panel_draw {
                        run_custom_draw(&mut pixels, c.view, eff_x, c.y, eff_w, c.h);
                    }
                    }
                    if has_cue_list
                        && !inspector_has_tabs
                        && c.class_name == "InspectorContainerView"
                        && rw >= 200
                        && rh >= 80
                    {
                        let custom_sy = WORKSPACE_SPLIT_Y.lock().unwrap().as_ref().and_then(|m| m.get(&nswin).copied());
                        let (irx, iry, irw, irh) = if let Some(sy) = custom_sy {
                            (0, sy + 5, w as i32, ((h as i32) - 34 - (sy + 5)).max(48))
                        } else {
                            (rx, ry, rw, rh)
                        };
                        if let Some(cue) = active_selected_outline_row() {
                            draw_qlab_cue_inspector(&mut pixels, w, h, irx, iry, irw, irh, &cue);
                        } else if !controls.iter().any(|x| x.title == "No Cue Selected") {
                            let msg = "No Cue Selected";
                            let approx_w = (msg.len() as i32) * 10;
                            darwin_gui::coretext::draw_text_bgra(
                                &mut pixels,
                                w,
                                h,
                                irx + (irw - approx_w) / 2,
                                iry + irh / 2 + 6,
                                18.0,
                                [0x9A, 0x96, 0x96, 0xFF],
                                msg,
                            );
                        }
                    }
                }
                crate::nib::NibViewKind::Panel => {
                    if has_cue_list
                        && (c.class_name.contains("LineView") || rh <= 4)
                        && ((ry >= 60 && ry <= 94) || (ry >= 97 && ry <= 121))
                    {
                        continue;
                    }
                    let (fill, border, hint) = if c.class_name.contains("LineView") {
                        ([0x46, 0x42, 0x42, 0xFF], [0x46, 0x42, 0x42, 0xFF], "")
                    } else if c.class_name.contains("HeaderView") || c.class_name.contains("TabBarView") {
                        ([0x36, 0x33, 0x33, 0xFF], [0x4C, 0x48, 0x48, 0xFF], "")
                    } else if c.class_name.contains("CueListOutlineView") || c.class_name.contains("OutlineView") {
                        ([0x22, 0x1F, 0x1F, 0xFF], [0x48, 0x44, 0x44, 0xFF], "Cue List")
                    } else if c.class_name.contains("ActiveListView") {
                        ([0x24, 0x20, 0x20, 0xFF], [0x48, 0x44, 0x44, 0xFF], "Active Cues")
                    } else if c.class_name.contains("Inspector") {
                        ([0x26, 0x23, 0x23, 0xFF], [0x48, 0x44, 0x44, 0xFF], "")
                    } else if c.class_name.contains("DeckView") {
                        ([0x2A, 0x26, 0x26, 0xFF], [0x4A, 0x46, 0x46, 0xFF], "")
                    } else if c.class_name.contains("NotesView") {
                        ([0x24, 0x21, 0x21, 0xFF], [0x4A, 0x46, 0x46, 0xFF], "Notes")
                    } else {
                        ([0x2A, 0x27, 0x27, 0xFF], [0x44, 0x40, 0x40, 0xFF], "")
                    };
                    let custom_split_y = if has_cue_list {
                        WORKSPACE_SPLIT_Y
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|m| m.get(&nswin).copied())
                    } else {
                        None
                    };
                    let (prx, pry, prw, mut prh) = if has_cue_list && c.class_name == "CueListHeaderView" {
                        (0, ry, w as i32, rh.max(24))
                    } else if has_cue_list && c.class_name == "CueListOutlineView" {
                        let top = ry;
                        let bot = custom_split_y.unwrap_or_else(|| (ry + rh).max(top + 60));
                        (rx, top, rw, (bot - top).max(36))
                    } else if has_cue_list && c.class_name == "InspectorContainerView" && rw >= 200 {
                        let top = custom_split_y.map(|sy| sy + 5).unwrap_or(ry);
                        if custom_split_y.is_none() {
                            WORKSPACE_SPLIT_Y
                                .lock()
                                .unwrap()
                                .get_or_insert_with(HashMap::new)
                                .insert(nswin, ry - 5);
                        }
                        let bot = (h as i32) - 34;
                        (0, top, w as i32, (bot - top).max(48))
                    } else {
                        (rx, ry, rw, rh)
                    };
                    if has_settings_sidebar && pry < (h as i32) - 38 && pry + prh > (h as i32) - 38 {
                        prh = ((h as i32) - 38 - pry).max(1);
                    }
                    if has_settings_sidebar && pry >= (h as i32) - 38 {
                        continue;
                    }
                    fill_rect_bgra(&mut pixels, w, h, prx, pry, prw, prh, fill);
                    let overlaps_cuebar_border = cue_bar_y_range.is_some_and(|(cb_min, cb_max)| {
                        let cb_top = (h as f64 - cb_max).round() as i32;
                        let cb_bot = (h as f64 - cb_min).round() as i32;
                        (pry >= cb_top - 2 && pry <= cb_bot + 2)
                            || (pry + prh >= cb_top - 2 && pry + prh <= cb_bot + 2)
                    });
                    let slices_header_or_bar = has_cue_list
                        && c.class_name != "CueListHeaderView"
                        && ((pry >= 62 && pry <= 92)
                            || (pry + prh >= 62 && pry + prh <= 92)
                            || (pry >= 100 && pry <= 118)
                            || (pry + prh >= 100 && pry + prh <= 118));
                    if !overlaps_cuebar_border && !slices_header_or_bar {
                        stroke_rect_bgra(&mut pixels, w, h, prx, pry, prw, prh, border);
                    }
                    if c.class_name.contains("TabBarView") && prw >= 80 && prh >= 16 {
                        let tc_sel = sel_register_name(c"tabCount".as_ptr());
                        let tc_imp = resolve_macho_imp(c.view as *mut c_void, tc_sel);
                        let st_sel = sel_register_name(c"selectedTab".as_ptr());
                        let st_imp = resolve_macho_imp(c.view as *mut c_void, st_sel);
                        let n_tabs = if tc_imp != 0 {
                            let f: extern "C" fn(*mut c_void, *const c_char) -> usize =
                                unsafe { core::mem::transmute(tc_imp) };
                            f(c.view as *mut c_void, tc_sel)
                        } else {
                            0
                        };
                        let sel_tab = if st_imp != 0 {
                            let f: extern "C" fn(*mut c_void, *const c_char) -> isize =
                                unsafe { core::mem::transmute(st_imp) };
                            f(c.view as *mut c_void, st_sel)
                        } else {
                            0
                        };
                        if n_tabs >= 2 && n_tabs <= 16 {
                            let tab_w = (prw as f64) / (n_tabs as f64);
                            for ti in 0..n_tabs {
                                let tx0 = prx + ((ti as f64) * tab_w).round() as i32;
                                let tx1 = prx + (((ti + 1) as f64) * tab_w).round() as i32;
                                let tw = (tx1 - tx0).max(1);
                                if sel_tab >= 0 && ti == sel_tab as usize {
                                    fill_rect_bgra(&mut pixels, w, h, tx0 + 1, pry + 1, tw - 2, prh - 2, [0x4A, 0x45, 0x45, 0xFF]);
                                    fill_rect_bgra(&mut pixels, w, h, tx0 + 1, pry + prh - 3, tw - 2, 2, [0xFF, 0x84, 0x0A, 0xFF]);
                                }
                                if ti > 0 {
                                    fill_rect_bgra(&mut pixels, w, h, tx0, pry + 4, 1, (prh - 8).max(4), [0x52, 0x4E, 0x4E, 0xFF]);
                                }
                            }
                        }
                    }
                    if has_cue_list && c.class_name == "CueListHeaderView" {
                        for &dx in &[56i32, 128, 482, 548, 646, 744, 846] {
                            fill_rect_bgra(&mut pixels, w, h, dx, pry + 3, 1, prh - 6, [0x4E, 0x4A, 0x4A, 0xFF]);
                        }
                        let hdr_cols: [(i32, &str); 6] = [
                            (64, "Number"),
                            (138, "Name"),
                            (490, "Target"),
                            (556, "Pre-Wait >"),
                            (654, "Duration >"),
                            (752, "Post-Wait >"),
                        ];
                        for (hx, htxt) in hdr_cols {
                            if hx + 30 < w as i32 {
                                darwin_gui::coretext::draw_text_bgra(
                                    &mut pixels,
                                    w,
                                    h,
                                    hx,
                                    pry + 16,
                                    11.5,
                                    [0xCC, 0xC8, 0xC8, 0xFF],
                                    htxt,
                                );
                            }
                        }
                        fill_rect_bgra(&mut pixels, w, h, (w as i32) / 2 - 6, pry - 5, 12, 3, [0xCC, 0xC8, 0xC8, 0xFF]);
                    }
                    if has_cue_list && c.class_name == "InspectorContainerView" && rw >= 200 {
                        let dragging = *ACTIVE_SPLIT_DRAG.lock().unwrap() == Some(nswin);
                        if dragging {
                            fill_rect_bgra(&mut pixels, w, h, 0, pry - 3, w as i32, 2, [0xFF, 0x84, 0x0A, 0xFF]);
                        }
                        fill_rect_bgra(&mut pixels, w, h, (w as i32) / 2 - 8, pry - 4, 16, 3, if dragging { [0xFF, 0xFF, 0xFF, 0xFF] } else { [0xCC, 0xC8, 0xC8, 0xFF] });
                    }
                    let is_table = c.class_name.contains("TableView")
                        || c.class_name.contains("OutlineView")
                        || !c.columns.is_empty();
                    if is_table && rw >= 120 && rh >= 40 {
                        let hdr_h = if c.columns.iter().any(|(t, _)| !t.is_empty()) { 22 } else { 0 };
                        if hdr_h > 0 {
                            fill_rect_bgra(&mut pixels, w, h, rx + 1, ry + 1, rw - 2, hdr_h, [0x34, 0x30, 0x30, 0xFF]);
                            let total_cw: f64 = c.columns.iter().map(|(_, cw)| (*cw).max(12.0)).sum::<f64>().max(1.0);
                            let mut cx = rx as f64 + 1.0;
                            let avail_w = (rw - 2).max(1) as f64;
                            for (col_title, col_w) in &c.columns {
                                let sw = ((*col_w).max(12.0) / total_cw) * avail_w;
                                let cxi = cx.round() as i32;
                                if !col_title.is_empty() && sw >= 24.0 {
                                    darwin_gui::coretext::draw_text_bgra(
                                        &mut pixels,
                                        w,
                                        h,
                                        cxi + 6,
                                        ry + 16,
                                        11.5,
                                        [0xCC, 0xC8, 0xC8, 0xFF],
                                        col_title,
                                    );
                                }
                                cx += sw;
                                let div_x = cx.round() as i32;
                                if div_x < rx + rw - 2 {
                                    fill_rect_bgra(&mut pixels, w, h, div_x, ry + 3, 1, hdr_h - 4, [0x4E, 0x4A, 0x4A, 0xFF]);
                                }
                            }
                            fill_rect_bgra(&mut pixels, w, h, rx + 1, ry + hdr_h, rw - 2, 1, [0x4E, 0x4A, 0x4A, 0xFF]);
                        }
                        // Alternating macOS dark-mode table row stripes + live dataSource row labels
                        let mut row_texts = TABLE_ROW_TEXTS
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|m| m.get(&c.view).cloned())
                            .unwrap_or_default();
                        if row_texts.is_empty() && !c.class_name.contains("CueList") {
                            let has_ds = TABLE_DATASOURCES
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|m| m.get(&c.view).copied())
                                .unwrap_or(0) != 0;
                            if has_ds {
                                static LAZY_RELOADED: Mutex<Option<HashSet<usize>>> = Mutex::new(None);
                                let first = LAZY_RELOADED
                                    .lock()
                                    .unwrap()
                                    .get_or_insert_with(HashSet::new)
                                    .insert(c.view);
                                if first {
                                    let _ = msg_send0(c.view as *mut c_void, c"reloadData");
                                    row_texts = TABLE_ROW_TEXTS
                                        .lock()
                                        .unwrap()
                                        .as_ref()
                                        .and_then(|m| m.get(&c.view).cloned())
                                        .unwrap_or_default();
                                }
                            }
                        }
                        let outline_rows = if c.class_name.contains("OutlineView") {
                            let _ = reload_outline_view_rows(c.view);
                            OUTLINE_ROW_DISPLAY
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|m| m.get(&c.view).cloned())
                                .unwrap_or_default()
                        } else {
                            Vec::new()
                        };
                        let tbl_del_h = WINDOW_DELEGATES
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|m| m.get(&c.view).copied())
                            .or_else(|| {
                                TABLE_DATASOURCES
                                    .lock()
                                    .unwrap()
                                    .as_ref()
                                    .and_then(|m| m.get(&c.view).copied())
                            })
                            .unwrap_or(0);
                        let h_sel = sel_register_name(c"tableView:heightOfRow:".as_ptr());
                        let h_imp = if c.class_name != "CueListOutlineView" && tbl_del_h != 0 && is_valid_ptr(tbl_del_h) {
                            resolve_macho_imp(tbl_del_h as *mut c_void, h_sel)
                        } else {
                            0
                        };
                        let mut row_y = pry + hdr_h + 1;
                        let mut row_idx = 0usize;
                        while row_y + 4 < pry + prh - 1 {
                            let row_h: i32 = if h_imp != 0 && row_idx < row_texts.len().max(24) {
                                let hf: extern "C" fn(*mut c_void, *const c_char, *mut c_void, isize) -> f64 =
                                    unsafe { core::mem::transmute(h_imp) };
                                let rh = hf(tbl_del_h as *mut c_void, h_sel, c.view as *mut c_void, row_idx as isize);
                                if rh.is_finite() && rh >= 12.0 && rh <= 200.0 { rh.round() as i32 } else { 24 }
                            } else {
                                24
                            };
                            let rh_clip = (pry + prh - 1 - row_y).min(row_h);
                            let sel_row = TABLE_SELECTED_ROW
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|m| m.get(&c.view).copied())
                                .unwrap_or(-1);
                            let is_sel = sel_row >= 0 && row_idx == sel_row as usize;
                            let rcol = if is_sel {
                                if c.class_name == "CueListOutlineView" {
                                    [0x86, 0x2E, 0x82, 0xFF] // QLab purple cue selection #822E86 (BGRA)
                                } else {
                                    [0x86, 0x4A, 0x26, 0xFF] // macOS blue selection #264A86 (BGRA)
                                }
                            } else if row_idx % 2 == 0 {
                                [0x26, 0x24, 0x24, 0xFF]
                            } else {
                                [0x2E, 0x2B, 0x2B, 0xFF]
                            };
                            fill_rect_bgra(&mut pixels, w, h, prx + 1, row_y, prw - 2, rh_clip, rcol);
                            if let Some(orow) = outline_rows.get(row_idx) {
                                if rh_clip >= 16 {
                                    let tcol = if is_sel { [0xFF, 0xFF, 0xFF, 0xFF] } else { [0xDC, 0xDC, 0xE0, 0xFF] };
                                    let dim_col = if is_sel { [0xF0, 0xE8, 0xF0, 0xFF] } else { [0x88, 0x84, 0x84, 0xFF] };
                                    // Group cue icon + green name frame (matching macOS QLab)
                                    if orow.is_group {
                                        draw_cue_toolbar_icon(&mut pixels, w, h, 36, row_y + 12, tcol, "Group");
                                        stroke_rect_bgra(&mut pixels, w, h, 130, row_y + 2, 348, rh_clip - 4, [0x38, 0xA8, 0x38, 0xFF]);
                                    }
                                    darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, 86, row_y + 17, 12.5, tcol, &orow.number);
                                    if !orow.name.is_empty() {
                                        darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, 140, row_y + 17, 12.5, tcol, &orow.name);
                                    }
                                    if !orow.target.is_empty() {
                                        darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, 490, row_y + 17, 12.0, dim_col, &orow.target);
                                    }
                                    darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, 558, row_y + 17, 12.0, dim_col, &orow.pre_wait);
                                    darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, 656, row_y + 17, 12.0, tcol, &orow.duration);
                                    darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, 754, row_y + 17, 12.0, dim_col, &orow.post_wait);
                                }
                            } else {
                                let cell_cols = TABLE_CELL_ROWS
                                    .lock()
                                    .unwrap()
                                    .as_ref()
                                    .and_then(|m| m.get(&c.view))
                                    .and_then(|rows| rows.get(row_idx).cloned());
                                if let Some(ccols) = cell_cols.filter(|v| v.len() >= 2 && c.columns.len() >= 2) {
                                    if rh_clip >= 14 {
                                        let total_cw: f64 = c.columns.iter().map(|(_, cw)| cw.max(18.0)).sum::<f64>().max(1.0);
                                        let scale_c = (rw as f64) / total_cw;
                                        let mut cx_c = rx as f64;
                                        for (ci, (_, col_w)) in c.columns.iter().enumerate() {
                                            let sw = (col_w.max(18.0) * scale_c).max(18.0);
                                            if let Some(ctext) = ccols.get(ci).filter(|s| !s.is_empty()) {
                                                darwin_gui::coretext::draw_text_bgra(
                                                    &mut pixels,
                                                    w,
                                                    h,
                                                    cx_c.round() as i32 + 6,
                                                    row_y + (row_h + 7) / 2,
                                                    12.0,
                                                    [0xEC, 0xEC, 0xF0, 0xFF],
                                                    ctext,
                                                );
                                            }
                                            cx_c += sw;
                                        }
                                    }
                                } else if let Some(rtxt) = row_texts.get(row_idx) {
                                    if !rtxt.is_empty() && rh_clip >= 14 {
                                        darwin_gui::coretext::draw_text_bgra(
                                            &mut pixels,
                                            w,
                                            h,
                                            prx + 12,
                                            row_y + (row_h + 10) / 2,
                                            12.5,
                                            [0xEC, 0xEC, 0xF0, 0xFF],
                                            rtxt,
                                        );
                                    }
                                }
                            }
                            row_y += row_h;
                            row_idx += 1;
                        }
                    } else if !hint.is_empty() && rw >= 80 && rh >= 24 {
                        darwin_gui::coretext::draw_text_bgra(
                            &mut pixels,
                            w,
                            h,
                            rx + 10,
                            ry + 18,
                            12.0,
                            [0x9A, 0x96, 0x96, 0xFF],
                            hint,
                        );
                    }
                    let skip_panel_custom = c.class_name.contains("TabBarView")
                        || c.class_name.contains("TabView")
                        || c.class_name.contains("LineView")
                        || (has_cue_list
                            && (c.class_name == "CueListHeaderView"
                                || c.class_name.contains("SplitView")
                                || c.class_name.contains("Line")
                                || (rw >= 200 && ry <= 122 && ry + rh >= 60)));
                    if !skip_panel_custom {
                        run_custom_draw(&mut pixels, c.view, eff_x, c.y, eff_w, c.h);
                    }
                    if has_cue_list
                        && !inspector_has_tabs
                        && c.class_name == "InspectorContainerView"
                        && rw >= 200
                        && rh >= 80
                    {
                        if let Some(cue) = active_selected_outline_row() {
                            draw_qlab_cue_inspector(&mut pixels, w, h, prx, pry, prw, prh, &cue);
                        } else if !controls.iter().any(|x| x.title == "No Cue Selected") {
                            let msg = "No Cue Selected";
                            let approx_w = (msg.len() as i32) * 10;
                            darwin_gui::coretext::draw_text_bgra(
                                &mut pixels,
                                w,
                                h,
                                prx + (prw - approx_w) / 2,
                                pry + prh / 2 + 6,
                                18.0,
                                [0x9A, 0x96, 0x96, 0xFF],
                                msg,
                            );
                        }
                    }
                }
                crate::nib::NibViewKind::ImageView => {
                    if let Some(car_img) = lookup_car_image(&c.image_name) {
                        darwin_gui::coregraphics::blit_bgra_scaled_alpha(
                            &mut pixels,
                            w,
                            h,
                            rx,
                            ry,
                            rw,
                            rh,
                            &car_img.bgra,
                            car_img.width,
                            car_img.height,
                        );
                    } else if rw >= 100 && rh >= 100 {
                        if let Some((iw, ih, ibgra)) = cached_app_icon_bgra() {
                            darwin_gui::coregraphics::blit_bgra_scaled_alpha(
                                &mut pixels,
                                w,
                                h,
                                rx,
                                ry,
                                rw,
                                rh,
                                ibgra,
                                *iw,
                                *ih,
                            );
                        } else {
                            fill_rect_bgra(&mut pixels, w, h, rx, ry, rw, rh, [0x34, 0x2E, 0x38, 0xFF]);
                            stroke_rect_bgra(&mut pixels, w, h, rx, ry, rw, rh, [0x5A, 0x52, 0x62, 0xFF]);
                        }
                    } else if c.image_name.to_ascii_lowercase().contains("arrow") {
                        darwin_gui::coretext::draw_text_bgra(
                            &mut pixels,
                            w,
                            h,
                            rx + 2,
                            ry + rh / 2 + 4,
                            13.0,
                            [0xB0, 0xAC, 0xAC, 0xFF],
                            "->",
                        );
                    } else if rw >= 24 && rh >= 24 && !c.image_name.is_empty() {
                        // Crisp outline glyphs for QLab Launcher action icons until Deepmap-2 decoding
                        let col = [0xDC, 0xD8, 0xD8, 0xFF];
                        let lower = c.image_name.to_ascii_lowercase();
                        if lower.contains("folder") {
                            stroke_rect_bgra(&mut pixels, w, h, rx + 3, ry + 7, rw - 6, rh - 12, col);
                            stroke_rect_bgra(&mut pixels, w, h, rx + 3, ry + 4, (rw - 6) / 2, 4, col);
                        } else if lower.contains("document") {
                            stroke_rect_bgra(&mut pixels, w, h, rx + 6, ry + 3, rw - 12, rh - 6, col);
                            darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, rx + rw / 2 - 5, ry + rh / 2 + 5, 14.0, col, "Q");
                        } else if lower.contains("collab") {
                            stroke_rect_bgra(&mut pixels, w, h, rx + 5, ry + 5, rw - 10, rh - 10, col);
                            darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, rx + rw / 2 - 7, ry + rh / 2 + 4, 12.0, col, "<>");
                        } else if lower.contains("license") || lower.contains("key") {
                            stroke_rect_bgra(&mut pixels, w, h, rx + 5, ry + 8, 12, 12, col);
                            fill_rect_bgra(&mut pixels, w, h, rx + 17, ry + 13, rw - 22, 2, col);
                            fill_rect_bgra(&mut pixels, w, h, rx + rw - 8, ry + 15, 2, 5, col);
                        }
                    }
                }
                crate::nib::NibViewKind::TextField | crate::nib::NibViewKind::TextView => {
                    if has_cue_list
                        && !c.bordered
                        && ry >= 65
                        && ry <= 136
                        && matches!(
                            c.title.trim(),
                            "Number" | "Name" | "Target" | "Pre-Wait" | "Duration" | "Post-Wait"
                        )
                    {
                        continue;
                    }
                    let tf_status_override: Option<String> = if has_cue_list
                        && ry >= (h as i32) - 40
                        && c.title.contains("cues in 1 list")
                    {
                        OUTLINE_ROW_DISPLAY
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|m| m.values().map(|v| v.len()).max())
                            .map(|n| format!("{} {} in 1 list", n, if n == 1 { "cue" } else { "cues" }))
                    } else {
                        None
                    };
                    let is_list_cell = c.class_name.contains("ListTextField") || c.class_name.contains("CueRow");
                    let is_focused = WINDOW_FIRST_RESPONDER
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&nswin).copied())
                        == Some(c.view);
                    let in_cuelist_rows = has_cue_list && ry >= 130 && ry <= 280 && rw < 120 && rh <= 28;
                    if (c.bordered || c.class_name.contains("HotKey")) && !is_list_cell && !in_cuelist_rows {
                        let (tf_x, tf_y, tf_w, tf_h) = if has_cue_list && ry >= 26 && ry <= 52 && rx >= 120 && rw >= 200 {
                            (148, 38, ((w as i32) - 160).max(200), 28)
                        } else {
                            (rx, ry, rw, rh)
                        };
                        fill_rect_bgra(&mut pixels, w, h, tf_x, tf_y, tf_w, tf_h, [0x20, 0x1D, 0x1D, 0xFF]);
                        let border_col = if is_focused {
                            [0xFF, 0x84, 0x0A, 0xFF] // macOS focus ring #0A84FF in BGRA
                        } else {
                            [0x56, 0x50, 0x50, 0xFF]
                        };
                        stroke_rect_bgra(&mut pixels, w, h, tf_x, tf_y, tf_w, tf_h, border_col);
                    }
                    let placeholder = if c.title.is_empty() {
                        TEXT_PLACEHOLDERS
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|m| m.get(&c.view).cloned())
                    } else {
                        None
                    };
                    let tf_disabled = VIEW_DISABLED
                        .lock()
                        .unwrap()
                        .as_ref()
                        .is_some_and(|s| s.contains(&c.view));
                    let (txt, col) = if let Some(ref s) = tf_status_override {
                        (s.as_str(), [0xDC, 0xDC, 0xE0, 0xFF])
                    } else if !c.title.is_empty() {
                        (
                            c.title.as_str(),
                            if tf_disabled { [0x76, 0x72, 0x76, 0xFF] } else { [0xDC, 0xDC, 0xE0, 0xFF] },
                        )
                    } else if let Some(ref ph) = placeholder {
                        (ph.as_str(), [0x88, 0x84, 0x88, 0xFF])
                    } else {
                        ("", [0xDC, 0xDC, 0xE0, 0xFF])
                    };
                    let has_outline_display = has_cue_list
                        && OUTLINE_ROW_DISPLAY
                            .lock()
                            .unwrap()
                            .as_ref()
                            .is_some_and(|m| m.values().any(|v| !v.is_empty()));
                    if !txt.is_empty() && !(has_outline_display && is_list_cell) {
                        let tx = if has_cue_list && is_list_cell {
                            if rx >= 520 { 754 }
                            else if rx >= 430 { 656 }
                            else if rx >= 350 { 558 }
                            else if rx >= 280 { 490 }
                            else if rx >= 100 { 136 }
                            else { 64 }
                        } else {
                            rx + 6
                        };
                        let ty = if is_list_cell {
                            ry + 14
                        } else {
                            ry + ((rh as f64 + 9.0) * 0.5) as i32
                        };
                        darwin_gui::coretext::draw_text_bgra(
                            &mut pixels,
                            w,
                            h,
                            tx,
                            ty,
                            12.0,
                            col,
                            txt,
                        );
                    }
                    if is_focused && !is_list_cell {
                        let caret_x = (rx + 6 + (c.title.len() as i32) * 7).min(rx + rw - 4);
                        fill_rect_bgra(&mut pixels, w, h, caret_x, ry + 4, 1, (rh - 8).max(10), [0xF0, 0xF0, 0xF4, 0xFF]);
                    }
                }
                crate::nib::NibViewKind::Label => {
                    if !c.title.is_empty() {
                        let live_status_override: Option<String> = if has_cue_list
                            && ry >= (h as i32) - 40
                            && c.title.contains("cues in 1 list")
                        {
                            OUTLINE_ROW_DISPLAY
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|m| m.values().map(|v| v.len()).max())
                                .map(|n| format!("{} {} in 1 list", n, if n == 1 { "cue" } else { "cues" }))
                        } else {
                            None
                        };
                        let label_text: &str = live_status_override.as_deref().unwrap_or(c.title.as_str());
                        if is_settings_tab_label {
                            let tw = darwin_gui::coretext::measure_text_px(12.5, label_text);
                            let tx = rx + ((rw - tw) / 2).max(8);
                            let ty = ry + (rh + 10) / 2;
                            darwin_gui::coretext::draw_text_bgra(
                                &mut pixels,
                                w,
                                h,
                                tx,
                                ty,
                                12.5,
                                [0xEC, 0xEC, 0xF0, 0xFF],
                                label_text,
                            );
                            continue;
                        }
                        if has_cue_list && c.title == "No Cue Selected" {
                            if active_selected_outline_row().is_some() {
                                // Cue Inspector is rendered by InspectorContainerView
                            } else if let Some((ix, iy, iw, ih)) = inspector_rect {
                                let custom_sy = WORKSPACE_SPLIT_Y.lock().unwrap().as_ref().and_then(|m| m.get(&nswin).copied());
                                let irx = if custom_sy.is_some() { 0 } else { ix.round() as i32 };
                                let iry = custom_sy.map(|sy| sy + 5).unwrap_or_else(|| (h as f64 - (iy + ih)).round() as i32);
                                let irw = if custom_sy.is_some() { w as i32 } else { iw.round() as i32 };
                                let irh = custom_sy.map(|sy| ((h as i32) - 34 - (sy + 5)).max(48)).unwrap_or_else(|| ih.round() as i32);
                                let approx_w = (c.title.len() as i32) * 10;
                                darwin_gui::coretext::draw_text_bgra(
                                    &mut pixels,
                                    w,
                                    h,
                                    irx + (irw - approx_w) / 2,
                                    iry + irh / 2 + 6,
                                    18.0,
                                    [0x9A, 0x96, 0x96, 0xFF],
                                    label_text,
                                );
                            }
                        } else if has_cue_list
                            && matches!(
                                c.title.as_str(),
                                "Number" | "Name" | "Target" | "Pre-Wait" | "Duration" | "Post-Wait"
                            )
                            && controls.iter().any(|hc| {
                                hc.class_name == "CueListHeaderView"
                                    && ((h as f64 - (hc.y + hc.h)).round() as i32 - ry).abs() <= 28
                            })
                        {
                            // Already drawn cleanly by CueListHeaderView
                        } else if has_cue_list && ry <= 28 && c.title.contains("standby") {
                            let sx = 148;
                            let sw = ((w as i32) - sx - 12).max(200);
                            fill_rect_bgra(&mut pixels, w, h, sx, 8, sw, 24, [0x38, 0x35, 0x35, 0xFF]);
                            stroke_rect_bgra(&mut pixels, w, h, sx, 8, sw, 24, [0x4C, 0x48, 0x48, 0xFF]);
                            let standby_display = if c.title.contains("no cue on standby") {
                                active_selected_outline_row()
                                    .map(|r| {
                                        let nm = if r.name.is_empty() {
                                            if r.is_group { "(Untitled Group Cue)" } else { "(Untitled Cue)" }
                                        } else {
                                            r.name.as_str()
                                        };
                                        format!("{} • {}", r.number, nm)
                                    })
                                    .unwrap_or_else(|| c.title.clone())
                            } else {
                                c.title.clone()
                            };
                            let sb_col = if standby_display.contains("no cue on standby") {
                                [0xB4, 0xB0, 0xB0, 0xFF]
                            } else {
                                [0xF0, 0xF0, 0xF4, 0xFF]
                            };
                            darwin_gui::coretext::draw_text_bgra(
                                &mut pixels,
                                w,
                                h,
                                sx + 10,
                                24,
                                12.5,
                                sb_col,
                                &standby_display,
                            );
                        } else if has_cue_list && ry >= (h as i32) - 36 && c.title.contains("cue") {
                            let live_status = active_cue_list_outline()
                                .map(|(_, rows)| {
                                    let n = rows.len();
                                    format!("{n} {} in 1 list", if n == 1 { "cue" } else { "cues" })
                                })
                                .unwrap_or_else(|| c.title.clone());
                            let tw = darwin_gui::coretext::measure_text_px(12.0, &live_status);
                            let cx = ((w as i32) - tw) / 2;
                            darwin_gui::coretext::draw_text_bgra(
                                &mut pixels,
                                w,
                                h,
                                cx,
                                ry + 12,
                                12.0,
                                [0xC4, 0xC0, 0xC0, 0xFF],
                                &live_status,
                            );
                        } else {
                            let is_launcher_tab = matches!(c.title.as_str(), "Recent Workspaces" | "Templates");
                            let is_qlab_title = c.title.starts_with("QLab ") && c.title.len() <= 16;
                            let is_heading = is_qlab_title
                                || (!is_launcher_tab && c.h >= 34.0 && c.title.len() <= 20 && !c.title.contains('\n'));
                            let pre_font_sz: f64 = if c.font_size > 4.0 {
                                c.font_size
                            } else if is_heading {
                                24.0
                            } else if is_launcher_tab {
                                13.5
                            } else if c.h >= 26.0 || c.title.contains('\n') {
                                11.0
                            } else {
                                12.5
                            };
                            let single_line_px = darwin_gui::coretext::measure_text_px(pre_font_sz, &c.title);
                            let is_multiline = !is_heading
                                && !is_launcher_tab
                                && (c.title.contains('\n')
                                    || (c.h >= 26.0 && single_line_px > rw - 2)
                                    || (c.h >= 22.0 && single_line_px > rw + 4));
                            let font_sz = pre_font_sz;
                            let text_col = if is_multiline || (c.font_size > 0.0 && c.font_size <= 11.5 && c.h >= 24.0) {
                                [0xBC, 0xB8, 0xB8, 0xFF]
                            } else {
                                [0xF0, 0xF0, 0xF4, 0xFF]
                            };
                            if is_multiline {
                                let avail_w = (rw.min((w as i32) - rx - 8)).max(60);
                                let mut lines_out: Vec<String> = Vec::new();
                                for para in c.title.split('\n') {
                                    let mut cur = String::new();
                                    for word in para.split_whitespace() {
                                        if cur.is_empty() {
                                            cur.push_str(word);
                                        } else {
                                            let cand = format!("{cur} {word}");
                                            if darwin_gui::coretext::measure_text_px(font_sz, &cand) <= avail_w {
                                                cur = cand;
                                            } else {
                                                lines_out.push(cur);
                                                cur = word.to_string();
                                            }
                                        }
                                    }
                                    if !cur.is_empty() {
                                        lines_out.push(cur);
                                    }
                                }
                                let line_h = (font_sz * 1.15).round().max(11.0) as i32;
                                let mut ly = ry + (font_sz as i32);
                                let max_y = if has_settings_sidebar {
                                    (ry + rh + 14).min((h as i32) - 42)
                                } else {
                                    (ry + rh + 14).min((h as i32) - 4)
                                };
                                for ln in lines_out {
                                    if ly > max_y {
                                        break;
                                    }
                                    let ln_w = darwin_gui::coretext::measure_text_px(font_sz, &ln);
                                    let lx = match c.alignment {
                                        1 => rx + (rw - ln_w - 2).max(0),
                                        2 => rx + ((rw - ln_w) / 2).max(2),
                                        _ => rx + 2,
                                    };
                                    darwin_gui::coretext::draw_text_bgra(
                                        &mut pixels,
                                        w,
                                        h,
                                        lx,
                                        ly,
                                        font_sz,
                                        text_col,
                                        &ln,
                                    );
                                    ly += line_h;
                                }
                            } else {
                                let baseline = ry + ((rh as f64 + font_sz * 0.72) * 0.5) as i32;
                                let tw = darwin_gui::coretext::measure_text_px(font_sz, &c.title);
                                let lx = if is_launcher_tab || c.alignment == 2 {
                                    rx + ((rw - tw) / 2).max(2)
                                } else if c.alignment == 1 {
                                    rx + (rw - tw - 2).max(0)
                                } else {
                                    rx + 2
                                };
                                darwin_gui::coretext::draw_text_bgra(
                                    &mut pixels,
                                    w,
                                    h,
                                    lx,
                                    baseline,
                                    font_sz,
                                    text_col,
                                    &c.title,
                                );
                            }
                        }
                    }
                }
                crate::nib::NibViewKind::Button => {
                    let is_go = c.class_name.contains("GoButton");
                    if !c.segments.is_empty() {
                        let nseg = c.segments.len() as i32;
                        let seg_w = (rw / nseg.max(1)).max(24);
                        fill_rect_bgra(&mut pixels, w, h, rx, ry + 2, rw, (rh - 4).max(18), [0x38, 0x35, 0x35, 0xFF]);
                        stroke_rect_bgra(&mut pixels, w, h, rx, ry + 2, rw, (rh - 4).max(18), [0x50, 0x4C, 0x4C, 0xFF]);
                        for (si, seg) in c.segments.iter().enumerate() {
                            let sx = rx + (si as i32) * seg_w;
                            let active_seg = SEGMENTED_SELECTED
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|m| m.get(&c.view).copied())
                                .unwrap_or(0) as usize;
                            if si == active_seg {
                                fill_rect_bgra(&mut pixels, w, h, sx + 1, ry + 3, seg_w - 2, (rh - 6).max(16), [0x66, 0x62, 0x62, 0xFF]);
                            }
                            if !seg.is_empty() {
                                let approx_w = (seg.len() as i32) * 7;
                                let tx = sx + ((seg_w - approx_w) / 2).max(4);
                                let ty = ry + rh / 2 + 4;
                                darwin_gui::coretext::draw_text_bgra(
                                    &mut pixels,
                                    w,
                                    h,
                                    tx,
                                    ty,
                                    11.5,
                                    [0xEC, 0xEC, 0xF0, 0xFF],
                                    seg,
                                );
                            }
                        }
                        continue;
                    }
                    let btn_disabled = VIEW_DISABLED
                        .lock()
                        .unwrap()
                        .as_ref()
                        .is_some_and(|s| s.contains(&c.view));
                    let is_primary = !is_go && !btn_disabled && c.bordered && (c.is_default || c.title == "Done");
                    let is_cue_toolbar_btn = has_cue_list && !is_go && ry >= 56 && ry <= 155 && rw <= 44;
                    let is_footer_btn = !has_cue_list && !is_go && c.bordered && ry >= (h as i32) - 42;
                    let rx = if is_footer_btn && c.title == "Import..." {
                        8
                    } else if is_footer_btn && c.title == "Export..." {
                        132
                    } else if is_footer_btn && c.title == "Done" {
                        (w as i32) - rw - 10
                    } else {
                        rx
                    };
                    let btn_h = if is_go {
                        58
                    } else if is_footer_btn || is_cue_toolbar_btn || (c.bordered && rh >= 24 && rh <= 34) {
                        24
                    } else if rh > 22 {
                        (rh - 4).max(18)
                    } else {
                        rh.max(14)
                    };
                    let btn_y = if is_go {
                        8
                    } else if is_footer_btn {
                        (h as i32) - 30
                    } else if is_cue_toolbar_btn && ry <= 98 {
                        74
                    } else if is_cue_toolbar_btn {
                        ry + ((rh - 24) / 2).max(0)
                    } else if c.bordered && rh >= 24 && rh <= 34 {
                        ry + (rh - 24) / 2
                    } else if rh > 22 {
                        ry + 2
                    } else {
                        ry
                    };
                    if has_cue_list
                        && !is_go
                        && (c.class_name == "CueRowButton"
                            || c.class_name == "CueRowDisclosureButton"
                            || (ry >= 150 && ry <= 380 && rw <= 44 && rh <= 32))
                    {
                        continue;
                    }
                    if is_go {
                        // Single clean rounded lavender-grey GO button aligned flush with standby + notes boxes
                        let gx = 12;
                        let gw = 124;
                        let fill = [0x8E, 0x82, 0x86, 0xFF];
                        fill_rect_bgra(&mut pixels, w, h, gx + 2, btn_y, gw - 4, btn_h, fill);
                        fill_rect_bgra(&mut pixels, w, h, gx, btn_y + 2, gw, btn_h - 4, fill);
                        fill_rect_bgra(&mut pixels, w, h, gx + 1, btn_y + 1, gw - 2, btn_h - 2, fill);
                        let has_cues = OUTLINE_ROW_DISPLAY
                            .lock()
                            .unwrap()
                            .as_ref()
                            .is_some_and(|m| m.values().any(|v| !v.is_empty()));
                        if has_cues {
                            // macOS QLab green ready border on GO button (#38C838 in BGRA)
                            stroke_rect_bgra(&mut pixels, w, h, gx, btn_y, gw, btn_h, [0x38, 0xC8, 0x38, 0xFF]);
                            stroke_rect_bgra(&mut pixels, w, h, gx + 1, btn_y + 1, gw - 2, btn_h - 2, [0x38, 0xC8, 0x38, 0xFF]);
                        }
                    } else if c.bordered {
                        let fill = if is_primary {
                            [0xFF, 0x84, 0x0A, 0xFF] // macOS default Return button #0A84FF in BGRA
                        } else if is_cue_toolbar_btn {
                            [0x42, 0x3F, 0x3F, 0xFF]
                        } else {
                            [0x4A, 0x44, 0x44, 0xFF]
                        };
                        let border = if is_primary {
                            [0xFF, 0x9F, 0x38, 0xFF]
                        } else if is_cue_toolbar_btn {
                            [0x54, 0x50, 0x50, 0xFF]
                        } else {
                            [0x6A, 0x64, 0x64, 0xFF]
                        };
                        fill_rect_bgra(&mut pixels, w, h, rx, btn_y, rw, btn_h, fill);
                        stroke_rect_bgra(&mut pixels, w, h, rx, btn_y, rw, btn_h, border);
                    }
                    let drew_panel_icon = if !is_go && c.title.is_empty() && !c.image_name.is_empty() && rw >= 16 && rh >= 14 {
                        let lower = c.image_name.to_ascii_lowercase();
                        let col = [0xDC, 0xD8, 0xD8, 0xFF];
                        let ix = rx + (rw - 14) / 2;
                        let iy = ry + (rh - 14) / 2;
                        if lower.contains("toolbox") || lower.contains("left") {
                            stroke_rect_bgra(&mut pixels, w, h, ix, iy, 14, 14, col);
                            fill_rect_bgra(&mut pixels, w, h, ix + 2, iy + 2, 4, 10, col);
                            true
                        } else if lower.contains("deck") || lower.contains("top") {
                            stroke_rect_bgra(&mut pixels, w, h, ix, iy, 14, 14, col);
                            fill_rect_bgra(&mut pixels, w, h, ix + 2, iy + 2, 10, 4, col);
                            true
                        } else if lower.contains("inspector") || lower.contains("bottom") {
                            stroke_rect_bgra(&mut pixels, w, h, ix, iy, 14, 14, col);
                            fill_rect_bgra(&mut pixels, w, h, ix + 2, iy + 8, 10, 4, col);
                            true
                        } else if lower.contains("list") || lower.contains("right") || lower.contains("sidebar") {
                            stroke_rect_bgra(&mut pixels, w, h, ix, iy, 14, 14, col);
                            fill_rect_bgra(&mut pixels, w, h, ix + 8, iy + 2, 4, 10, col);
                            true
                        } else if lower.contains("gear") || lower.contains("setting") {
                            // Crisp 12x12 gear icon
                            let gx = rx + (rw - 12) / 2;
                            let gy = ry + (rh - 12) / 2;
                            fill_rect_bgra(&mut pixels, w, h, gx + 5, gy, 2, 12, col);
                            fill_rect_bgra(&mut pixels, w, h, gx, gy + 5, 12, 2, col);
                            fill_rect_bgra(&mut pixels, w, h, gx + 2, gy + 2, 8, 8, col);
                            fill_rect_bgra(&mut pixels, w, h, gx + 4, gy + 4, 4, 4, [0x26, 0x23, 0x23, 0xFF]);
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    let icon_label = if drew_panel_icon {
                        ""
                    } else if is_go {
                        "GO"
                    } else if !c.title.is_empty() {
                        c.title.as_str()
                    } else if !c.image_name.is_empty() {
                        let lower = c.image_name.to_ascii_lowercase();
                        if lower.contains("panic") { "Panic" }
                        else if lower.contains("stop") { "Stop" }
                        else if lower.contains("pause") { "Pause" }
                        else if lower.contains("resume") || lower.contains("play") { "Play" }
                        else if lower.contains("gear") || lower.contains("setting") { "*" }
                        else if lower.contains("warning") || lower.contains("status") { "!" }
                        else { "" }
                    } else {
                        ""
                    };
                    let is_radio_btn = !is_go
                        && !c.bordered
                        && !has_cue_list
                        && !icon_label.is_empty()
                        && (matches!(icon_label, "Small" | "Medium" | "Large")
                            || c.image_name.to_ascii_lowercase().contains("radio"));
                    let is_checkbox_btn = !is_go
                        && !is_radio_btn
                        && !c.bordered
                        && !has_cue_list
                        && rw >= 80
                        && rh <= 28
                        && !icon_label.is_empty()
                        && !icon_label.contains("Check for Updates")
                        && !icon_label.contains("Documentation")
                        && !icon_label.contains("Tutorials")
                        && !icon_label.contains("Support")
                        && !icon_label.contains("->");
                    let car_btn_img = if !is_go && !drew_panel_icon && !is_checkbox_btn && !is_radio_btn {
                        lookup_car_image(&c.image_name).or_else(|| {
                            if is_cue_toolbar_btn && !icon_label.is_empty() {
                                let mapped = match icon_label {
                                    "MIDI File" => "midi-file",
                                    "GoTo" => "goto",
                                    other => other,
                                };
                                lookup_car_image(mapped)
                            } else {
                                None
                            }
                        })
                    } else {
                        None
                    };
                    let drew_car_btn_icon = if let Some(img) = car_btn_img {
                        let scale_div = if img.scale >= 200 { 2.0 } else { 1.0 };
                        let nat_w = ((img.width as f64) / scale_div).max(1.0);
                        let nat_h = ((img.height as f64) / scale_div).max(1.0);
                        let max_w = ((rw - 4).max(12)) as f64;
                        let max_h = ((btn_h - 4).max(12)) as f64;
                        let fit = (max_w / nat_w).min(max_h / nat_h).min(1.0);
                        let iw = (nat_w * fit).round().max(10.0) as i32;
                        let ih = (nat_h * fit).round().max(10.0) as i32;
                        let ix = rx + (rw - iw) / 2;
                        let iy = btn_y + (btn_h - ih) / 2;
                        darwin_gui::coregraphics::blit_bgra_scaled_alpha(
                            &mut pixels,
                            w,
                            h,
                            ix,
                            iy,
                            iw,
                            ih,
                            &img.bgra,
                            img.width,
                            img.height,
                        );
                        true
                    } else {
                        false
                    };
                    let drew_cue_icon = drew_car_btn_icon
                        || (is_cue_toolbar_btn
                            && !icon_label.is_empty()
                            && draw_cue_toolbar_icon(
                                &mut pixels,
                                w,
                                h,
                                rx + rw / 2,
                                btn_y + btn_h / 2,
                                [0xDC, 0xD8, 0xD8, 0xFF],
                                icon_label,
                            ));
                    if !icon_label.is_empty() && !drew_cue_icon {
                        let short_owned: String;
                        let draw_lbl = if !is_go && rw <= 44 && icon_label.len() > 3 {
                            short_owned = match icon_label {
                                "Group" => "Grp".into(),
                                "Audio" => "Aud".into(),
                                "Mic" => "Mic".into(),
                                "Video" => "Vid".into(),
                                "Camera" => "Cam".into(),
                                "Text" => "Txt".into(),
                                "Light" => "Lgt".into(),
                                "Fade" => "Fad".into(),
                                "Network" => "Net".into(),
                                "MIDI" => "MID".into(),
                                "MIDI File" => "MF".into(),
                                "Timecode" => "TC".into(),
                                "Start" => ">".into(),
                                "Stop" => "[]".into(),
                                "Pause" => "||".into(),
                                "Load" => "Ld".into(),
                                "Reset" => "Rs".into(),
                                "Devamp" => "Dv".into(),
                                "GoTo" => "->".into(),
                                "Target" => "Tg".into(),
                                "Arm" => "Ar".into(),
                                "Disarm" => "Di".into(),
                                "Wait" => "Wt".into(),
                                "Memo" => "Me".into(),
                                "Script" => "Sc".into(),
                                other => other.chars().take(3).collect(),
                            };
                            short_owned.as_str()
                        } else {
                            icon_label
                        };
                        let is_checkbox = !is_go
                            && !is_radio_btn
                            && !c.bordered
                            && !has_cue_list
                            && rw >= 100
                            && rh <= 28
                            && !draw_lbl.contains("Check for Updates")
                            && !draw_lbl.contains("Documentation")
                            && !draw_lbl.contains("Tutorials")
                            && !draw_lbl.contains("Support")
                            && !draw_lbl.contains("->");
                        if is_radio_btn {
                            let checked = BUTTON_STATES
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|m| m.get(&c.view).copied())
                                .unwrap_or(0) != 0;
                            let rcx = rx + rw / 2;
                            let rcy = ry + 9;
                            let outer = if checked { [0xFF, 0x84, 0x0A, 0xFF] } else { [0x82, 0x7E, 0x7E, 0xFF] };
                            let fill_c = if checked { [0xFF, 0x84, 0x0A, 0xFF] } else { [0x26, 0x23, 0x23, 0xFF] };
                            for dy in -6i32..=6 {
                                for dx in -6i32..=6 {
                                    let d2 = dx * dx + dy * dy;
                                    if d2 <= 36 {
                                        let col = if d2 >= 25 { outer } else if checked && d2 <= 6 { [0xFF, 0xFF, 0xFF, 0xFF] } else { fill_c };
                                        fill_rect_bgra(&mut pixels, w, h, rcx + dx, rcy + dy, 1, 1, col);
                                    }
                                }
                            }
                            let tw = darwin_gui::coretext::measure_text_px(11.5, draw_lbl);
                            darwin_gui::coretext::draw_text_bgra(
                                &mut pixels,
                                w,
                                h,
                                rx + ((rw - tw) / 2).max(1),
                                ry + rh - 4,
                                11.5,
                                if btn_disabled { [0x7A, 0x76, 0x7A, 0xFF] } else { [0xEC, 0xEC, 0xF0, 0xFF] },
                                draw_lbl,
                            );
                            continue;
                        }
                        if is_checkbox {
                            let cbx = rx + 2;
                            let cby = ry + (rh - 13) / 2;
                            let checked = BUTTON_STATES
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|m| m.get(&c.view).copied())
                                .unwrap_or(0) != 0;
                            if checked {
                                let cb_fill = if btn_disabled { [0x88, 0x58, 0x2A, 0xFF] } else { [0xFF, 0x84, 0x0A, 0xFF] };
                                let cb_brd = if btn_disabled { [0x9A, 0x6C, 0x3C, 0xFF] } else { [0xFF, 0x9F, 0x38, 0xFF] };
                                fill_rect_bgra(&mut pixels, w, h, cbx, cby, 13, 13, cb_fill);
                                stroke_rect_bgra(&mut pixels, w, h, cbx, cby, 13, 13, cb_brd);
                                // Clean thin 1px diagonal checkmark
                                for &(dx, dy) in &[(3,6),(4,7),(5,8),(6,7),(7,6),(8,5),(9,4),(10,3),(4,6),(5,7),(6,8),(7,7),(8,6),(9,5)] {
                                    fill_rect_bgra(&mut pixels, w, h, cbx + dx, cby + dy, 1, 1, [0xFF, 0xFF, 0xFF, 0xFF]);
                                }
                            } else {
                                fill_rect_bgra(&mut pixels, w, h, cbx, cby, 13, 13, [0x26, 0x23, 0x23, 0xFF]);
                                let cb_brd = if btn_disabled { [0x4C, 0x48, 0x48, 0xFF] } else { [0x76, 0x72, 0x72, 0xFF] };
                                stroke_rect_bgra(&mut pixels, w, h, cbx, cby, 13, 13, cb_brd);
                            }
                        }
                        let font_sz = if is_go {
                            28.0
                        } else if c.font_size > 4.0 && rw > 36 {
                            c.font_size.clamp(10.0, 16.0)
                        } else if rw <= 36 {
                            10.5
                        } else {
                            12.0
                        };
                        let draw_lbl = if !c.bordered && c.alignment == 1 {
                            draw_lbl.trim_end()
                        } else {
                            draw_lbl
                        };
                        let measured_w = darwin_gui::coretext::measure_text_px(font_sz, draw_lbl);
                        let is_popup_btn = c.class_name.contains("PopUpButton") && c.bordered && rw >= 48;
                        let tx = if is_go {
                            12 + (124 - measured_w) / 2
                        } else if is_checkbox {
                            rx + 22
                        } else if is_popup_btn {
                            let avail_pw = (rw - 22).max(12);
                            if measured_w + 10 >= avail_pw {
                                rx + 6
                            } else {
                                rx + 8
                            }
                        } else if !c.bordered && c.alignment == 1 {
                            rx + (rw - measured_w - 2).max(2)
                        } else if !c.bordered && c.alignment == 0 {
                            rx + 2
                        } else {
                            rx + ((rw - measured_w) / 2).max(2)
                        };
                        let ty = btn_y + btn_h / 2 + (if is_go { 10 } else { 4 });
                        let lbl_col = if btn_disabled {
                            [0x7A, 0x76, 0x7A, 0xFF]
                        } else {
                            [0xFF, 0xFF, 0xFF, 0xFF]
                        };
                        darwin_gui::coretext::draw_text_bgra(
                            &mut pixels,
                            w,
                            h,
                            tx,
                            ty,
                            font_sz,
                            lbl_col,
                            draw_lbl,
                        );
                        if c.class_name.contains("PopUpButton") && c.bordered && rw >= 48 {
                            // Draw crisp macOS popup dropdown indicator on the right edge
                            let chx = rx + rw - 12;
                            let chy = btn_y + btn_h / 2;
                            fill_rect_bgra(&mut pixels, w, h, chx - 3, chy - 2, 7, 1, lbl_col);
                            fill_rect_bgra(&mut pixels, w, h, chx - 2, chy - 1, 5, 1, lbl_col);
                            fill_rect_bgra(&mut pixels, w, h, chx - 1, chy, 3, 1, lbl_col);
                            fill_rect_bgra(&mut pixels, w, h, chx, chy + 1, 1, 1, lbl_col);
                        }
                    }
                }
            }
        }

        if !has_cue_list && controls.iter().any(|c| c.class_name == "SettingsListView") {
            fill_rect_bgra(&mut pixels, w, h, 0, (h as i32) - 38, w as i32, 1, [0x4E, 0x4A, 0x4A, 0xFF]);
        }
        if has_cue_list {
            let live_outline = active_cue_list_outline();
            if let Some((live_tv, rows)) = live_outline {
                let list_top = controls
                    .iter()
                    .find(|c| c.class_name == "CueListOutlineView")
                    .map(|c| (h as f64 - (c.y + c.h)).round() as i32)
                    .or_else(|| {
                        controls
                            .iter()
                            .find(|c| c.class_name == "CueListHeaderView")
                            .map(|c| (h as f64 - c.y).round() as i32)
                    })
                    .unwrap_or(185);
                let split_y = WORKSPACE_SPLIT_Y
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&nswin).copied())
                    .unwrap_or_else(|| ((h as i32) * 55 / 100).clamp(list_top + 60, (h as i32 - 120).max(list_top + 60)));
                let list_h = (split_y - list_top).max(48);
                fill_rect_bgra(&mut pixels, w, h, 0, list_top, w as i32, list_h, [0x24, 0x22, 0x22, 0xFF]);

                let sel_row = TABLE_SELECTED_ROW
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&live_tv).copied())
                    .filter(|&r| r >= 0 && (r as usize) < rows.len())
                    .unwrap_or((rows.len() - 1) as isize) as usize;

                let row_h = 24;
                let mut row_y = list_top;
                let mut row_idx = 0usize;
                while row_y + 4 < list_top + list_h {
                    let rh_clip = (list_top + list_h - row_y).min(row_h);
                    let is_sel = row_idx < rows.len() && row_idx == sel_row;
                    let rcol = if is_sel {
                        [0x86, 0x2E, 0x82, 0xFF] // QLab purple selection #822E86 (BGRA)
                    } else if row_idx % 2 == 0 {
                        [0x26, 0x24, 0x24, 0xFF]
                    } else {
                        [0x2E, 0x2B, 0x2B, 0xFF]
                    };
                    fill_rect_bgra(&mut pixels, w, h, 0, row_y, w as i32, rh_clip, rcol);
                    if let Some(orow) = rows.get(row_idx) {
                        if rh_clip >= 16 {
                            let tcol = if is_sel { [0xFF, 0xFF, 0xFF, 0xFF] } else { [0xDC, 0xDC, 0xE0, 0xFF] };
                            let dim_col = if is_sel { [0xF0, 0xE8, 0xF0, 0xFF] } else { [0x88, 0x84, 0x84, 0xFF] };
                            if is_sel {
                                // White playhead triangle at far left of selected row
                                fill_rect_bgra(&mut pixels, w, h, 2, row_y + 6, 4, 12, [0xFF, 0xFF, 0xFF, 0xFF]);
                            }
                            let row_icon_key = if !orow.q_type.is_empty() {
                                match orow.q_type.as_str() {
                                    "MIDI File" => "midi-file",
                                    "GoTo" => "goto",
                                    other => other,
                                }
                            } else if orow.is_group {
                                "Group"
                            } else {
                                ""
                            };
                            if !row_icon_key.is_empty() {
                                if let Some(img) = lookup_car_image(row_icon_key) {
                                    let iw = (img.width as i32 / if img.scale >= 200 { 2 } else { 1 }).clamp(12, 16);
                                    let ih = (img.height as i32 / if img.scale >= 200 { 2 } else { 1 }).clamp(12, 16);
                                    darwin_gui::coregraphics::blit_bgra_scaled_alpha(
                                        &mut pixels,
                                        w,
                                        h,
                                        36 - iw / 2,
                                        row_y + (rh_clip - ih) / 2,
                                        iw,
                                        ih,
                                        &img.bgra,
                                        img.width,
                                        img.height,
                                    );
                                } else {
                                    draw_cue_toolbar_icon(&mut pixels, w, h, 36, row_y + 12, tcol, orow.q_type.as_str());
                                }
                            }
                            if orow.is_group {
                                stroke_rect_bgra(&mut pixels, w, h, 130, row_y + 2, 348, rh_clip - 4, [0x38, 0xA8, 0x38, 0xFF]);
                            }
                            darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, 68, row_y + 17, 12.5, tcol, &orow.number);
                            let nm = if orow.name.is_empty() {
                                if orow.is_group { "(Untitled Group Cue)" } else { "(Untitled Cue)" }
                            } else {
                                orow.name.as_str()
                            };
                            darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, 140, row_y + 17, 12.5, tcol, nm);
                            if !orow.target.is_empty() {
                                let tgt_disp: String = if orow.target.chars().count() > 9 {
                                    let mut t: String = orow.target.chars().take(8).collect();
                                    t.push('…');
                                    t
                                } else {
                                    orow.target.clone()
                                };
                                darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, 490, row_y + 17, 11.5, dim_col, &tgt_disp);
                            }
                            darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, 558, row_y + 17, 12.0, dim_col, &orow.pre_wait);
                            darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, 656, row_y + 17, 12.0, tcol, &orow.duration);
                            darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, 754, row_y + 17, 12.0, dim_col, &orow.post_wait);
                        }
                    }
                    row_y += row_h;
                    row_idx += 1;
                }

                // Redraw split-view divider handle on top
                let dragging = *ACTIVE_SPLIT_DRAG.lock().unwrap() == Some(nswin);
                fill_rect_bgra(&mut pixels, w, h, 0, split_y, w as i32, 5, [0x22, 0x20, 0x20, 0xFF]);
                if dragging {
                    fill_rect_bgra(&mut pixels, w, h, 0, split_y + 1, w as i32, 2, [0xFF, 0x84, 0x0A, 0xFF]);
                }
                fill_rect_bgra(
                    &mut pixels,
                    w,
                    h,
                    (w as i32) / 2 - 8,
                    split_y + 1,
                    16,
                    3,
                    if dragging { [0xFF, 0xFF, 0xFF, 0xFF] } else { [0xCC, 0xC8, 0xC8, 0xFF] },
                );

                // Fallback Rust Inspector is active whenever QLab's InspectorContainerView still only shows "No Cue Selected".
                let guest_has_inspector = !controls.iter().any(|c| c.title == "No Cue Selected")
                    && controls.iter().any(|c| c.class_name == "InspectorContainerView");
                if !guest_has_inspector {
                    let iry = split_y + 5;
                    let irh = ((h as i32) - 34 - iry).max(48);
                    fill_rect_bgra(&mut pixels, w, h, 0, iry, w as i32, irh, [0x2A, 0x27, 0x27, 0xFF]);
                    if let Some(sel_cue) = rows.get(sel_row) {
                        draw_qlab_cue_inspector(&mut pixels, w, h, 0, iry, w as i32, irh, sel_cue);
                    }
                }
            }
        }

        if !cg_ctx.is_null() {
            CURRENT_NS_GRAPHICS_CTX.with(|c| c.set(prev_gctx));
            darwin_gui::coregraphics::cg_context_release(cg_ctx);
        }

        darwin_gui::x11_backend::present_bgra(
            wid,
            w as u32,
            h as u32,
            (w * 4) as u32,
            pixels.as_mut_ptr(),
        );
        if menubar::has_menubar(wid) {
            menubar::draw_menubar_for_window(wid, w as u32);
        }
    }
}

fn dispatch_control_action(action: usize, target: usize, sender: usize) {
    if action == 0 {
        return;
    }
    let send_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    send_fn(
        nsapp_ptr(),
        sel_register_name(c"sendAction:to:from:".as_ptr()),
        action as *mut c_void,
        target as *mut c_void,
        sender as *mut c_void,
    );
}

fn notify_table_selection_changed(table_ptr: usize, is_outline: bool) {
    let del = WINDOW_DELEGATES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&table_ptr).copied())
        .or_else(|| {
            TABLE_DATASOURCES
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&table_ptr).copied())
        })
        .unwrap_or(0);
    let notif_name = if is_outline {
        "NSOutlineViewSelectionDidChangeNotification"
    } else {
        "NSTableViewSelectionDidChangeNotification"
    };
    let sel_cstr = if is_outline {
        c"outlineViewSelectionDidChange:"
    } else {
        c"tableViewSelectionDidChange:"
    };
    let mut candidates = Vec::new();
    if del != 0 {
        candidates.push(del);
    }
    if let Some(win) = VIEW_TO_WINDOW.lock().unwrap().as_ref().and_then(|m| m.get(&table_ptr).copied()) {
        if let Some(wdel) = WINDOW_DELEGATES.lock().unwrap().as_ref().and_then(|m| m.get(&win).copied()) {
            if wdel != 0 && !candidates.contains(&wdel) {
                candidates.push(wdel);
            }
        }
    }
    let sels = if is_outline {
        [sel_cstr, c"tableViewSelectionDidChange:"]
    } else {
        [sel_cstr, c"outlineViewSelectionDidChange:"]
    };
    'outer: for cand in candidates {
        for cand_sel in sels {
            let sel = sel_register_name(cand_sel.as_ptr());
            let imp = resolve_macho_imp(cand as *mut c_void, sel);
            if imp != 0 {
                let notif = NsNotificationObj {
                    isa: &raw const OBJC_CLASS_NSNOTIFICATION,
                    name: cf::create_cf_string_from_str(notif_name),
                    object: table_ptr as *mut c_void,
                    user_info: core::ptr::null_mut(),
                };
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                    unsafe { core::mem::transmute(imp) };
                f(cand as *mut c_void, sel, (&raw const notif) as *mut c_void);
                break 'outer;
            }
        }
    }
    post_ns_notification(notif_name, table_ptr as *mut c_void);
}

fn hit_test_and_dispatch_nib_click(nswin: usize, x: f64, cocoa_y: f64) -> bool {
    let frame = window_frame_or_default(nswin);
    let w = (frame.size.width.round() as usize).clamp(100, 4096) as f64;
    let h = (frame.size.height.round() as usize).clamp(60, 4096) as f64;
    let controls = collect_live_controls_for_window(nswin, w, h);

    // 1. Check editable TextField (bordered) / TextView first -> focus for live keyboard editing
    //    (skip unbordered static labels so they never intercept Settings sidebar table clicks!)
    if let Some(tf) = controls.iter().rev().find(|c| {
        (c.kind == crate::nib::NibViewKind::TextView
            || (c.kind == crate::nib::NibViewKind::TextField && c.bordered))
            && !c.class_name.contains("ListTextField")
            && x >= c.x
            && x <= c.x + c.w
            && cocoa_y >= c.y
            && cocoa_y <= c.y + c.h
    }) {
        WINDOW_FIRST_RESPONDER
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(nswin, tf.view);
        mark_window_dirty(nswin);
        return true;
    }

    // Clear text-field focus when clicking outside a text field
    if let Some(m) = WINDOW_FIRST_RESPONDER.lock().unwrap().as_mut() {
        m.remove(&nswin);
    }

    // 2. Check Button / SegmentedControl / PopUpButton / Checkbox using exact laid-out control bounds
    if let Some(btn) = controls
        .iter()
        .rev()
        .find(|c| {
            c.kind == crate::nib::NibViewKind::Button
                && x >= c.x
                && x <= c.x + c.w
                && cocoa_y >= c.y
                && cocoa_y <= c.y + c.h
                && !VIEW_DISABLED
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|s| s.contains(&c.view))
        })
        .cloned()
    {
        if appkit_trace() {
            eprintln!(
                "[macrun-appkit] nib button click '{}' (cls={}, action=0x{:x}, target=0x{:x})",
                btn.title, btn.class_name, btn.action, btn.target
            );
        }
        if !btn.segments.is_empty() {
            let nseg = btn.segments.len();
            let seg_w = (btn.w / (nseg as f64)).max(1.0);
            let si = (((x - btn.x) / seg_w).floor() as isize).clamp(0, (nseg - 1) as isize);
            SEGMENTED_SELECTED
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(btn.view, si);
            dispatch_control_action(btn.action, btn.target, btn.view);
            mark_window_dirty(nswin);
            return true;
        }
        let attached_menu = VIEW_MENUS
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&btn.view).copied())
            .filter(|&m| m != 0);
        if let Some(menu_ptr) = attached_menu {
            if let Some(wid) = win_id_for_window(nswin) {
                let inset = darwin_gui::x11_backend::window_top_inset(wid) as i32;
                menubar::open_context_menu(
                    nswin,
                    wid,
                    menu_ptr,
                    x as i32,
                    (h - cocoa_y) as i32 + inset,
                    notify_menu_will_open,
                    notify_menu_did_close,
                );
                mark_window_dirty(nswin);
                return true;
            }
        }
        if btn.class_name.contains("PopUpButton") {
            let count = POPUP_ITEMS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&btn.view).map(|v| v.len()))
                .unwrap_or(0);
            if count > 0 {
                let cur = POPUP_SELECTED
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&btn.view).copied())
                    .unwrap_or(0);
                let next = (cur + 1) % count;
                let sel_idx = sel_register_name(c"selectItemAtIndex:".as_ptr());
                let _ = msg_send1(btn.view as *mut c_void, sel_idx, next as *mut c_void);
            }
            dispatch_control_action(btn.action, btn.target, btn.view);
            mark_window_dirty(nswin);
            return true;
        }
        let is_radio = !btn.bordered
            && !btn.title.is_empty()
            && matches!(btn.title.as_str(), "Small" | "Medium" | "Large");
        if is_radio {
            let mut g = BUTTON_STATES.lock().unwrap();
            let map = g.get_or_insert_with(HashMap::new);
            for other in &controls {
                if other.kind == crate::nib::NibViewKind::Button
                    && !other.bordered
                    && matches!(other.title.as_str(), "Small" | "Medium" | "Large")
                    && (other.y - btn.y).abs() <= 8.0
                {
                    map.insert(other.view, if other.view == btn.view { 1 } else { 0 });
                }
            }
            drop(g);
            dispatch_control_action(btn.action, btn.target, btn.view);
            mark_window_dirty(nswin);
            return true;
        }
        let is_checkbox = !btn.bordered
            && btn.w >= 100.0
            && btn.h <= 28.0
            && !btn.title.is_empty()
            && !btn.class_name.contains("GoButton");
        if is_checkbox {
            let mut g = BUTTON_STATES.lock().unwrap();
            let entry = g.get_or_insert_with(HashMap::new).entry(btn.view).or_insert(0);
            *entry = if *entry == 0 { 1 } else { 0 };
            drop(g);
            dispatch_control_action(btn.action, btn.target, btn.view);
            mark_window_dirty(nswin);
            return true;
        }
        if btn.class_name.contains("GoButton") {
            dispatch_control_action(btn.action, btn.target, btn.view);
            trigger_selected_cue_media_playback();
            mark_window_dirty(nswin);
            return true;
        }
        if btn.action == 0 {
            return false;
        }
        dispatch_control_action(btn.action, btn.target, btn.view);
        mark_window_dirty(nswin);
        return true;
    }

    // 2.5. Check QLab TabBarView tab click -> -[TabBarView tabAtIndex:] + -[TabBarView qlabTabViewClicked:]
    if let Some(tb) = controls
        .iter()
        .rev()
        .find(|c| {
            c.class_name.contains("TabBarView")
                && c.w >= 80.0
                && c.h >= 16.0
                && x >= c.x
                && x <= c.x + c.w
                && cocoa_y >= c.y
                && cocoa_y <= c.y + c.h
        })
        .cloned()
    {
        let tc_sel = sel_register_name(c"tabCount".as_ptr());
        let tc_imp = resolve_macho_imp(tb.view as *mut c_void, tc_sel);
        let tai_sel = sel_register_name(c"tabAtIndex:".as_ptr());
        let tai_imp = resolve_macho_imp(tb.view as *mut c_void, tai_sel);
        let clk_sel = sel_register_name(c"qlabTabViewClicked:".as_ptr());
        let clk_imp = resolve_macho_imp(tb.view as *mut c_void, clk_sel);
        if tc_imp != 0 && tai_imp != 0 && clk_imp != 0 {
            let tc_fn: extern "C" fn(*mut c_void, *const c_char) -> usize =
                unsafe { core::mem::transmute(tc_imp) };
            let n = tc_fn(tb.view as *mut c_void, tc_sel);
            if n > 0 && n <= 32 {
                let tab_w = (tb.w / (n as f64)).max(1.0);
                let tidx = (((x - tb.x) / tab_w).floor() as usize).min(n - 1);
                let tai_fn: extern "C" fn(*mut c_void, *const c_char, usize) -> *mut c_void =
                    unsafe { core::mem::transmute(tai_imp) };
                let tab_obj = tai_fn(tb.view as *mut c_void, tai_sel, tidx);
                if !tab_obj.is_null() {
                    let clk_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                        unsafe { core::mem::transmute(clk_imp) };
                    clk_fn(tb.view as *mut c_void, clk_sel, tab_obj);
                    mark_window_dirty(nswin);
                    return true;
                }
            }
        }
    }

    // 3. Check NSTableView / NSOutlineView row click -> select row + notify delegate
    let click_y = h - cocoa_y;
    if let Some(tbl) = controls
        .iter()
        .rev()
        .find(|c| {
            let is_tbl = c.kind == crate::nib::NibViewKind::Panel
                && (c.class_name.contains("TableView")
                    || c.class_name.contains("OutlineView")
                    || !c.columns.is_empty())
                && c.class_name != "CueListHeaderView";
            if !is_tbl {
                return false;
            }
            x >= c.x && x <= c.x + c.w && cocoa_y >= c.y && cocoa_y <= c.y + c.h
        })
        .cloned()
    {
        let hdr_h = if tbl.columns.iter().any(|(t, _)| !t.is_empty()) { 22.0 } else { 0.0 };
        let tbl_top = h - (tbl.y + tbl.h);
        let offset_from_top = if tbl.class_name == "CueListOutlineView" {
            click_y - tbl_top
        } else {
            (tbl.y + tbl.h - hdr_h) - cocoa_y
        };
        if offset_from_top >= 0.0 {
            let mut target_tv = tbl.view;
            let mut row_count = TABLE_ROW_COUNT
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&target_tv).copied())
                .unwrap_or(0);
            if tbl.class_name == "CueListOutlineView" && row_count == 0 {
                if let Some((live_tv, live_rows)) = active_cue_list_outline() {
                    target_tv = live_tv;
                    row_count = live_rows.len();
                }
            }
            let tbl_ds_or_del = TABLE_DATASOURCES
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&target_tv).copied())
                .or_else(|| {
                    WINDOW_DELEGATES
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&target_tv).copied())
                })
                .unwrap_or(0);
            if row_count == 0 && tbl_ds_or_del != 0 && is_valid_ptr(tbl_ds_or_del) {
                let nrows_sel = sel_register_name(c"numberOfRowsInTableView:".as_ptr());
                let nrows_imp = resolve_macho_imp(tbl_ds_or_del as *mut c_void, nrows_sel);
                if nrows_imp != 0 {
                    let nf: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> isize =
                        unsafe { core::mem::transmute(nrows_imp) };
                    let n = nf(tbl_ds_or_del as *mut c_void, nrows_sel, target_tv as *mut c_void);
                    if n > 0 && n < 10000 {
                        row_count = n as usize;
                        TABLE_ROW_COUNT
                            .lock()
                            .unwrap()
                            .get_or_insert_with(HashMap::new)
                            .insert(target_tv, row_count);
                    }
                }
            }
            if row_count == 0 {
                row_count = TABLE_ROW_TEXTS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&tbl.view).map(|v| v.len()))
                    .unwrap_or(0);
            }
            // Compute clicked row using delegate tableView:heightOfRow: when implemented
            let mut row = (offset_from_top / 24.0).floor() as usize;
            let tbl_del = WINDOW_DELEGATES
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&target_tv).copied())
                .unwrap_or(tbl_ds_or_del);
            if row_count > 0 && row_count <= 200 && tbl_del != 0 && is_valid_ptr(tbl_del) {
                let h_sel = sel_register_name(c"tableView:heightOfRow:".as_ptr());
                let h_imp = resolve_macho_imp(tbl_del as *mut c_void, h_sel);
                if h_imp != 0 {
                    let hf: extern "C" fn(*mut c_void, *const c_char, *mut c_void, isize) -> f64 =
                        unsafe { core::mem::transmute(h_imp) };
                    let mut acc = 0.0f64;
                    row = row_count;
                    for r in 0..row_count {
                        let rh = hf(tbl_del as *mut c_void, h_sel, target_tv as *mut c_void, r as isize);
                        let step = if rh.is_finite() && rh >= 12.0 && rh <= 200.0 { rh.round() } else { 24.0 };
                        if offset_from_top < acc + step {
                            row = r;
                            break;
                        }
                        acc += step;
                    }
                }
            }
            if row < row_count {
                TABLE_CLICKED_ROW
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(target_tv, row as isize);
                TABLE_SELECTED_ROW
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(target_tv, row as isize);
                *INSPECTOR_ACTIVE_FIELD.lock().unwrap() = None;
                let mut iset = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
                INDEX_SETS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(iset as usize, vec![row]);
                if tbl_del != 0 && is_valid_ptr(tbl_del) {
                    let prop_sel = sel_register_name(c"tableView:selectionIndexesForProposedSelection:".as_ptr());
                    let prop_imp = resolve_macho_imp(tbl_del as *mut c_void, prop_sel);
                    if prop_imp != 0 {
                        let pf: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> *mut c_void =
                            unsafe { core::mem::transmute(prop_imp) };
                        let approved = pf(tbl_del as *mut c_void, prop_sel, target_tv as *mut c_void, iset);
                        if !approved.is_null() {
                            iset = approved;
                        }
                    }
                    // QLab SettingsController: containerForRow: + setSelectedContainer:
                    let cfr_sel = sel_register_name(c"containerForRow:".as_ptr());
                    let cfr_imp = resolve_macho_imp(tbl_del as *mut c_void, cfr_sel);
                    let ssc_sel = sel_register_name(c"setSelectedContainer:".as_ptr());
                    let ssc_imp = resolve_macho_imp(tbl_del as *mut c_void, ssc_sel);
                    if cfr_imp != 0 && ssc_imp != 0 {
                        let cfr_fn: extern "C" fn(*mut c_void, *const c_char, isize) -> *mut c_void =
                            unsafe { core::mem::transmute(cfr_imp) };
                        let cont = cfr_fn(tbl_del as *mut c_void, cfr_sel, row as isize);
                        if !cont.is_null() {
                            let ssc_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                                unsafe { core::mem::transmute(ssc_imp) };
                            ssc_fn(tbl_del as *mut c_void, ssc_sel, cont);
                        }
                    }
                }
                let sel_rows = sel_register_name(c"selectRowIndexes:byExtendingSelection:".as_ptr());
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, u8) =
                    unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                f(target_tv as *mut c_void, sel_rows, iset, 0);
                let is_outline = tbl.class_name.contains("OutlineView");
                if is_cue_list_outline_view(target_tv) {
                    let cfi_sel = sel_register_name(c"cueForIndex:".as_ptr());
                    let cfi_imp = resolve_macho_imp(target_tv as *mut c_void, cfi_sel);
                    let sc_sel = sel_register_name(c"selectCue:".as_ptr());
                    let sc_imp = resolve_macho_imp(target_tv as *mut c_void, sc_sel);
                    if cfi_imp != 0 && sc_imp != 0 {
                        let cfi_fn: extern "C" fn(*mut c_void, *const c_char, isize) -> *mut c_void =
                            unsafe { core::mem::transmute(cfi_imp) };
                        let cue = cfi_fn(target_tv as *mut c_void, cfi_sel, row as isize);
                        if !cue.is_null() {
                            let sc_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                                unsafe { core::mem::transmute(sc_imp) };
                            sc_fn(target_tv as *mut c_void, sc_sel, cue);
                        }
                    }
                }
                WINDOW_FIRST_RESPONDER
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(nswin, target_tv);
                notify_table_selection_changed(target_tv, is_outline);
                dispatch_control_action(tbl.action, tbl.target, target_tv);
                // Also notify guest mouseUp: if implemented (e.g. CueListOutlineView refreshInspectorControllerWithCurrentlySelectedCues)
                let mu_sel = sel_register_name(c"mouseUp:".as_ptr());
                let mu_imp = resolve_macho_imp(target_tv as *mut c_void, mu_sel);
                if mu_imp != 0 {
                    let ev_ptr = CURRENT_EVENT.load(Ordering::Acquire) as *mut c_void;
                    let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                        unsafe { core::mem::transmute(mu_imp) };
                    f(target_tv as *mut c_void, mu_sel, ev_ptr);
                }
                mark_window_dirty(nswin);
                return true;
            }
        }
    }

    false
}

fn mark_window_dirty(win: usize) {
    if !is_valid_ptr(win) {
        return;
    }
    let has_nib = NIB_WINDOW_CONTROLS
        .lock()
        .unwrap()
        .as_ref()
        .is_some_and(|m| m.contains_key(&win))
        || WINDOW_VIEWS
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|m| m.contains_key(&win));
    if has_nib {
        NIB_WINDOWS_DIRTY
            .lock()
            .unwrap()
            .get_or_insert_with(HashSet::new)
            .insert(win);
    }
    if let Some(v) = view_for_window(win) {
        let layer = ensure_view_layer(v as *mut c_void);
        if !layer.is_null() {
            mark_layer_dirty(layer as usize);
        }
    }
}

pub fn flush_dirty_layers() {
    if FLUSHING_LAYERS.swap(true, Ordering::AcqRel) {
        return;
    }
    let layers: Vec<usize> = {
        let mut dirty = DIRTY_LAYERS.lock().unwrap();
        core::mem::take(&mut *dirty)
    };
    let display_sel = sel_register_name(c"displayLayer:".as_ptr());
    for layer in layers {
        let view = LAYER_TO_VIEW
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&layer).copied())
            .or_else(|| {
                LAYER_DELEGATES
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&layer).copied())
            });
        let Some(v) = view else {
            continue;
        };
        let win = VIEW_TO_WINDOW
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&v).copied());
        let visible = win.is_some_and(|w| {
            WINDOW_VISIBLE
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&w).copied())
                == Some(true)
        });
        let hidden = VIEW_HIDDEN
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&v).copied())
            .unwrap_or(false);
        if !visible || hidden {
            continue;
        }
        let imp = resolve_macho_imp(v as *mut c_void, display_sel);
        if imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                unsafe { core::mem::transmute(imp) };
            f(v as *mut c_void, display_sel, layer as *mut c_void);
        }
    }
    FLUSHING_LAYERS.store(false, Ordering::Release);
    render_dirty_nib_windows();
}

fn find_nswin_by_win_id(win_id: u64) -> Option<usize> {
    WINDOW_IDS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.iter().find_map(|(&ns, &id)| if id == win_id { Some(ns) } else { None }))
}

fn view_for_window(nswin: usize) -> Option<usize> {
    WINDOW_VIEWS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&nswin).copied())
}

fn win_id_for_window(nswin: usize) -> Option<u64> {
    WINDOW_IDS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&nswin).copied())
}

/// View that received the last `mouseDown:` (AppKit routes drags/up to the same view).
static MOUSE_DOWN_VIEW: AtomicUsize = AtomicUsize::new(0);

/// AppKit-style `hitTest:`: topmost live control under the point whose guest class
/// implements `sel` (e.g. QLab's `CueBarIcon -mouseDown:`/`-mouseUp:`).
fn hit_test_guest_view(nswin: usize, x: f64, cocoa_y: f64, sel_cstr: &CStr) -> Option<usize> {
    let frame = window_frame_or_default(nswin);
    let w = (frame.size.width.round() as usize).clamp(100, 4096) as f64;
    let h = (frame.size.height.round() as usize).clamp(60, 4096) as f64;
    let controls = collect_live_controls_for_window(nswin, w, h);
    let sel = sel_register_name(sel_cstr.as_ptr());
    controls
        .iter()
        .rev()
        .filter(|c| c.view != 0 && x >= c.x && x <= c.x + c.w && cocoa_y >= c.y && cocoa_y <= c.y + c.h)
        .find(|c| {
            let cls = unsafe { *(c.view as *const *const MachOObjcClass) };
            lookup_imp_from_class(cls, sel_str(sel)) != 0
        })
        .map(|c| c.view)
}

fn dispatch_view_event(view: usize, sel_cstr: &CStr, ev_ptr: *mut c_void) {
    let sel = sel_register_name(sel_cstr.as_ptr());
    let imp = resolve_macho_imp(view as *mut c_void, sel);
    if imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
            unsafe { core::mem::transmute(imp) };
        f(view as *mut c_void, sel, ev_ptr);
    }
}

fn window_frame_or_default(nswin: usize) -> darwin_gui::coregraphics::CGRect {
    WINDOW_FRAMES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&nswin).copied())
        .unwrap_or(darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
            size: darwin_gui::coregraphics::CGSize {
                width: 1280.0,
                height: 800.0,
            },
        })
}

#[inline]
fn is_ns_menu(obj: *mut c_void) -> bool {
    let addr = obj as usize;
    menubar::is_menu(addr)
        || (!obj.is_null()
            && !is_objc_class(obj)
            && objc_opt_is_kind_of_class(obj, (&raw const OBJC_CLASS_NSMENU) as *const c_void) != 0)
}

#[inline]
fn is_ns_menu_item(obj: *mut c_void) -> bool {
    let addr = obj as usize;
    menubar::is_menu_item(addr)
        || (!obj.is_null()
            && !is_objc_class(obj)
            && objc_opt_is_kind_of_class(obj, (&raw const OBJC_CLASS_NSMENUITEM) as *const c_void)
                != 0)
}

#[inline]
fn window_style_mask(nswin: usize) -> usize {
    WINDOW_STYLE_MASKS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&nswin).copied())
        .unwrap_or(0xf)
}

#[inline]
fn window_is_popup(nswin: usize) -> bool {
    (window_style_mask(nswin) & menubar::NS_WINDOW_STYLE_MASK_TITLED) == 0
}

fn window_can_become_key(nswin: usize) -> bool {
    if nswin == 0 {
        return false;
    }
    let mask = window_style_mask(nswin);
    if (mask & menubar::NS_WINDOW_STYLE_MASK_NONACTIVATING_PANEL) != 0
        || (mask & menubar::NS_WINDOW_STYLE_MASK_TITLED) == 0
    {
        return false;
    }
    let sel = sel_register_name(c"canBecomeKeyWindow".as_ptr());
    let imp = resolve_macho_imp(nswin as *mut c_void, sel);
    if imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char) -> u8 =
            unsafe { core::mem::transmute(imp) };
        return f(nswin as *mut c_void, sel) != 0;
    }
    true
}

#[inline]
fn cocoa_rect_to_x11_pos(r: darwin_gui::coregraphics::CGRect, top_inset: u32) -> (i32, i32) {
    let (_sw, sh) = darwin_gui::x11_backend::screen_dimensions();
    let x = r.origin.x.round() as i32;
    let content_y = (sh - (r.origin.y + r.size.height)).round() as i32;
    (x, content_y - top_inset as i32)
}

fn sync_window_origin_from_x11(nswin: usize) {
    let Some(wid) = win_id_for_window(nswin) else {
        return;
    };
    let Some((rx, ry)) = darwin_gui::x11_backend::get_window_root_pos(wid) else {
        return;
    };
    let inset = darwin_gui::x11_backend::window_top_inset(wid);
    let (_sw, sh) = darwin_gui::x11_backend::screen_dimensions();
    let mut guard = WINDOW_FRAMES.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    if let Some(frame) = map.get_mut(&nswin) {
        frame.origin.x = rx as f64;
        frame.origin.y = sh - (ry as f64 + inset as f64 + frame.size.height);
    }
}

fn invoke_window_delegate_sel(nswin: usize, sel_cstr: &CStr) {
    let del = WINDOW_DELEGATES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&nswin).copied());
    if let Some(d) = del {
        let sel = sel_register_name(sel_cstr.as_ptr());
        let imp = resolve_macho_imp(d as *mut c_void, sel);
        if imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                unsafe { core::mem::transmute(imp) };
            f(d as *mut c_void, sel, nswin as *mut c_void);
        }
    }
}

fn attach_transient_parent_if_dialog(nswin: usize) {
    if nswin == 0 || window_is_popup(nswin) {
        return;
    }
    let Some(wid) = win_id_for_window(nswin) else {
        return;
    };
    if menubar::has_menubar(wid) {
        return;
    }
    let parent = KEY_WINDOW.load(Ordering::Acquire);
    if parent == 0 || parent == nswin {
        return;
    }
    let Some(parent_wid) = win_id_for_window(parent) else {
        return;
    };
    let is_modal = MODAL_SESSIONS
        .lock()
        .unwrap()
        .iter()
        .any(|&(_, w)| w == nswin);
    let is_panel = objc_opt_is_kind_of_class(
        nswin as *const c_void,
        (&raw const OBJC_CLASS_NSPANEL) as *const c_void,
    ) != 0;
    if is_modal || is_panel || !menubar::has_menubar(wid) {
        darwin_gui::x11_backend::set_transient_for(wid, parent_wid);
    }
}

fn app_delegate() -> usize {
    WINDOW_DELEGATES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| {
            m.get(&(nsapp_ptr() as usize))
                .or_else(|| m.get(&((&raw const NSAPP_SINGLETON) as usize)))
                .copied()
        })
        .unwrap_or(0)
}

/// Resolve an Objective-C menu/control target using AppKit's responder chain when `target == 0`.
pub fn resolve_action_target(target: usize, action: *const c_char) -> *mut c_void {
    if target != 0 {
        return target as *mut c_void;
    }
    if action.is_null() {
        return nsapp_ptr();
    }
    let key_win = KEY_WINDOW.load(Ordering::Acquire);
    let win_del = if key_win != 0 {
        WINDOW_DELEGATES
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&key_win).copied())
            .unwrap_or(0)
    } else {
        0
    };
    let app_del = app_delegate();
    let app_ptr = nsapp_ptr() as usize;
    let candidates = [key_win, win_del, app_del, app_ptr];

    for obj in candidates {
        if obj != 0 && resolve_macho_imp(obj as *mut c_void, action) != 0 {
            return obj as *mut c_void;
        }
    }
    for obj in candidates {
        if obj != 0 && objc_opt_responds_to_selector(obj as *const c_void, action as *const c_void) != 0
        {
            return obj as *mut c_void;
        }
    }
    app_ptr as *mut c_void
}

fn validate_nsapp_menu_item(item_ptr: usize) -> bool {
    let act = menubar::item_action(item_ptr);
    if act != 0 && sel_str(act as *const c_char) == "unhideAllApplications:" {
        // No windows are hidden individually in macrun; match macOS where "Show All" is disabled.
        return false;
    }
    act != 0 || menubar::item_submenu(item_ptr) != 0
}

fn validate_menu_items(menu_ptr: usize) {
    if !menubar::menu_autoenables_items(menu_ptr) {
        return;
    }
    let validate_sel = sel_register_name(c"validateMenuItem:".as_ptr());
    let app_del = app_delegate();
    let app_ptr = nsapp_ptr() as usize;
    let items = menubar::menu_items(menu_ptr);

    for item_ptr in items {
        if item_ptr == 0 || menubar::item_is_separator(item_ptr) || menubar::item_hidden(item_ptr) {
            continue;
        }
        let action = menubar::item_action(item_ptr);
        let target = menubar::item_target(item_ptr);
        let submenu = menubar::item_submenu(item_ptr);
        let act_name = if action != 0 {
            sel_str(action as *const c_char)
        } else {
            ""
        };

        if submenu != 0 && (action == 0 || act_name == "submenuAction:") {
            let validator = if target != 0 { target } else { app_del };
            let imp = if validator != 0 {
                resolve_macho_imp(validator as *mut c_void, validate_sel)
            } else {
                0
            };
            if imp != 0 {
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> u8 =
                    unsafe { core::mem::transmute(imp) };
                let ok = f(validator as *mut c_void, validate_sel, item_ptr as *mut c_void) != 0;
                menubar::set_item_enabled(item_ptr, ok);
            } else {
                menubar::set_item_enabled(item_ptr, true);
            }
            continue;
        }

        if action != 0 {
            let validator = resolve_action_target(target, action as *const c_char) as usize;
            let imp = resolve_macho_imp(validator as *mut c_void, validate_sel);
            if imp != 0 {
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> u8 =
                    unsafe { core::mem::transmute(imp) };
                let ok = f(validator as *mut c_void, validate_sel, item_ptr as *mut c_void) != 0;
                menubar::set_item_enabled(item_ptr, ok);
            } else if validator == app_ptr {
                menubar::set_item_enabled(item_ptr, validate_nsapp_menu_item(item_ptr));
            } else if resolve_macho_imp(validator as *mut c_void, action as *const c_char) != 0 {
                menubar::set_item_enabled(item_ptr, true);
            }
        }
    }
}

fn notify_menu_will_open(menu_ptr: usize) {
    let del = menubar::menu_delegate(menu_ptr);
    if del != 0 {
        for sel_name in [c"menuNeedsUpdate:", c"menuWillOpen:"] {
            let sel = sel_register_name(sel_name.as_ptr());
            let imp = resolve_macho_imp(del as *mut c_void, sel);
            if imp != 0 {
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                    unsafe { core::mem::transmute(imp) };
                f(del as *mut c_void, sel, menu_ptr as *mut c_void);
            }
        }
        let update_sel = sel_register_name(c"menu:updateItem:atIndex:shouldCancel:".as_ptr());
        let update_imp = resolve_macho_imp(del as *mut c_void, update_sel);
        if update_imp != 0 {
            let items = menubar::menu_items(menu_ptr);
            let f: extern "C" fn(
                *mut c_void,
                *const c_char,
                *mut c_void,
                *mut c_void,
                usize,
                u8,
            ) -> u8 = unsafe { core::mem::transmute(update_imp) };
            for (idx, item_ptr) in items.into_iter().enumerate() {
                if f(
                    del as *mut c_void,
                    update_sel,
                    menu_ptr as *mut c_void,
                    item_ptr as *mut c_void,
                    idx,
                    0,
                ) == 0
                {
                    break;
                }
            }
        }
    }
    validate_menu_items(menu_ptr);
    if std::env::var("MACRUN_TRACE_GUI").is_ok() {
        let mtitle = menubar::menu_title(menu_ptr);
        let items: Vec<String> = menubar::menu_items(menu_ptr)
            .into_iter()
            .map(|p| {
                if menubar::item_is_separator(p) {
                    "---".to_string()
                } else {
                    let act = menubar::item_action(p);
                    let act_s = if act != 0 {
                        sel_str(act as *const c_char)
                    } else {
                        "-"
                    };
                    format!(
                        "{:?}(en={},hid={},act={},sub=0x{:x})",
                        menubar::item_title(p),
                        menubar::item_enabled(p),
                        menubar::item_hidden(p),
                        act_s,
                        menubar::item_submenu(p)
                    )
                }
            })
            .collect();
        eprintln!("[macrun-gui] open menu {mtitle:?} (0x{menu_ptr:x}): {items:?}");
    }
}

fn notify_menu_did_close(menu_ptr: usize) {
    let del = menubar::menu_delegate(menu_ptr);
    if del == 0 {
        return;
    }
    let sel = sel_register_name(c"menuDidClose:".as_ptr());
    let imp = resolve_macho_imp(del as *mut c_void, sel);
    if imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
            unsafe { core::mem::transmute(imp) };
        f(del as *mut c_void, sel, menu_ptr as *mut c_void);
    }
}

fn invoke_menu_action(item_ptr: usize, target: usize, action: usize) {
    if action == 0 {
        return;
    }
    let recv = resolve_action_target(target, action as *const c_char);
    let send_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    send_fn(recv, action as *const c_char, item_ptr as *mut c_void);
    let kw = KEY_WINDOW.load(Ordering::Acquire);
    if kw != 0 {
        mark_window_dirty(kw);
    }
}

fn send_drag_dest_op(view: usize, sel_cstr: &CStr, drag_info: usize) -> usize {
    if view == 0 || drag_info == 0 {
        return 0;
    }
    let sel = sel_register_name(sel_cstr.as_ptr());
    let imp = resolve_macho_imp(view as *mut c_void, sel);
    if imp == 0 {
        return 0;
    }
    let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> usize =
        unsafe { core::mem::transmute(imp) };
    f(view as *mut c_void, sel, drag_info as *mut c_void)
}

fn send_drag_ended(
    source_view: usize,
    session_obj: usize,
    screen_pt: darwin_gui::coregraphics::CGPoint,
    final_op: usize,
) {
    if source_view == 0 || session_obj == 0 {
        return;
    }
    let sel = sel_register_name(c"draggingSession:endedAtPoint:operation:".as_ptr());
    let imp = resolve_macho_imp(source_view as *mut c_void, sel);
    if imp == 0 {
        return;
    }
    let f: extern "C" fn(
        *mut c_void,
        *const c_char,
        *mut c_void,
        darwin_gui::coregraphics::CGPoint,
        usize,
    ) = unsafe { core::mem::transmute(imp) };
    f(
        source_view as *mut c_void,
        sel,
        session_obj as *mut c_void,
        screen_pt,
        final_op,
    );
}

fn start_drag_session(source_view: usize, pasteboard: usize, start_win: usize) -> *mut c_void {
    let session_obj = objc_alloc((&raw const OBJC_CLASS_NSDRAGGINGSESSION) as *mut c_void);
    let pb = if pasteboard != 0 {
        pasteboard
    } else {
        (&raw const NSPASTEBOARD_DRAG_SINGLETON) as usize
    };
    let mask_sel =
        sel_register_name(c"draggingSession:sourceOperationMaskForDraggingContext:".as_ptr());
    let mask_imp = if source_view != 0 {
        resolve_macho_imp(source_view as *mut c_void, mask_sel)
    } else {
        0
    };
    let source_op_mask = if mask_imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, usize) -> usize =
            unsafe { core::mem::transmute(mask_imp) };
        f(source_view as *mut c_void, mask_sel, session_obj, 1)
    } else {
        0xffff_ffffusize
    };

    let cur_ev = CURRENT_EVENT.load(Ordering::Acquire);
    let start_loc = if is_ns_event(cur_ev as *mut c_void) {
        unsafe { (*(cur_ev as *const NsEventObj)).location_in_window }
    } else {
        darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 }
    };
    let start_screen = *LAST_SCREEN_MOUSE.lock().unwrap();
    let seq = NEXT_DRAG_SEQ.fetch_add(1, Ordering::Relaxed);

    *ACTIVE_DRAG.lock().unwrap() = Some(ActiveDragState {
        source_view,
        session_obj: session_obj as usize,
        pasteboard: pb,
        source_op_mask,
        current_dest_view: 0,
        current_dest_win: start_win,
        last_op: 0,
        location_in_window: start_loc,
        last_screen_pt: start_screen,
        sequence_number: seq,
    });
    if std::env::var("MACRUN_TRACE_GUI").is_ok() {
        eprintln!(
            "[macrun-gui] drag start(source=0x{source_view:x}, op_mask=0x{source_op_mask:x}, session=0x{:x})",
            session_obj as usize
        );
    }
    session_obj
}

fn handle_drag_mouse_move(nswin: usize, x: i32, y: i32, mods: usize) {
    let frame = window_frame_or_default(nswin);
    let cocoa_y = (frame.size.height - y as f64).max(0.0);
    let loc = darwin_gui::coregraphics::CGPoint {
        x: x as f64,
        y: cocoa_y,
    };
    let screen_pt = darwin_gui::coregraphics::CGPoint {
        x: frame.origin.x + x as f64,
        y: frame.origin.y + cocoa_y,
    };
    *LAST_SCREEN_MOUSE.lock().unwrap() = screen_pt;
    CURRENT_MODIFIER_FLAGS.store(mods, Ordering::Relaxed);
    let ev_ptr = alloc_ns_event(NsEventObj {
        isa: &raw const OBJC_CLASS_NSEVENT,
        event_type: 6,
        window: nswin as *mut c_void,
        location_in_window: loc,
        button_number: 0,
        click_count: 1,
        modifier_flags: mods,
        key_code: 0,
        chars_cf: empty_cf_string(),
        delta_y: 0.0,
        timestamp: event_timestamp_secs(),
    });
    CURRENT_EVENT.store(ev_ptr as usize, Ordering::Release);

    let dest_view = view_for_window(nswin).unwrap_or(0);
    let (session_obj, old_dest_view) = {
        let mut g = ACTIVE_DRAG.lock().unwrap();
        let Some(ref mut st) = *g else {
            return;
        };
        st.location_in_window = loc;
        st.last_screen_pt = screen_pt;
        st.current_dest_win = nswin;
        (st.session_obj, st.current_dest_view)
    };

    if dest_view != old_dest_view {
        if old_dest_view != 0 {
            send_drag_dest_op(old_dest_view, c"draggingExited:", session_obj);
        }
        let op = if dest_view != 0 {
            send_drag_dest_op(dest_view, c"draggingEntered:", session_obj)
        } else {
            0
        };
        if let Some(ref mut st) = *ACTIVE_DRAG.lock().unwrap() {
            st.current_dest_view = dest_view;
            st.last_op = op;
        }
    } else if dest_view != 0 {
        let op = send_drag_dest_op(dest_view, c"draggingUpdated:", session_obj);
        if let Some(ref mut st) = *ACTIVE_DRAG.lock().unwrap() {
            st.last_op = op;
        }
    }
    mark_window_dirty(nswin);
}

fn finish_active_drag(nswin_opt: Option<(usize, i32, i32, usize)>, cancelled: bool) {
    if !cancelled {
        if let Some((nswin, x, y, mods)) = nswin_opt {
            let frame = window_frame_or_default(nswin);
            let cocoa_y = (frame.size.height - y as f64).max(0.0);
            let loc = darwin_gui::coregraphics::CGPoint {
                x: x as f64,
                y: cocoa_y,
            };
            let screen_pt = darwin_gui::coregraphics::CGPoint {
                x: frame.origin.x + x as f64,
                y: frame.origin.y + cocoa_y,
            };
            *LAST_SCREEN_MOUSE.lock().unwrap() = screen_pt;
            CURRENT_MODIFIER_FLAGS.store(mods, Ordering::Relaxed);
            let ev_ptr = alloc_ns_event(NsEventObj {
                isa: &raw const OBJC_CLASS_NSEVENT,
                event_type: 2,
                window: nswin as *mut c_void,
                location_in_window: loc,
                button_number: 0,
                click_count: 1,
                modifier_flags: mods,
                key_code: 0,
                chars_cf: empty_cf_string(),
                delta_y: 0.0,
                timestamp: event_timestamp_secs(),
            });
            CURRENT_EVENT.store(ev_ptr as usize, Ordering::Release);
            if let Some(ref mut st) = *ACTIVE_DRAG.lock().unwrap() {
                st.location_in_window = loc;
                st.last_screen_pt = screen_pt;
                st.current_dest_win = nswin;
            }
        }
    }

    let snap = ACTIVE_DRAG.lock().unwrap().clone();
    let Some(st) = snap else {
        return;
    };
    let dest_win = nswin_opt.map(|(w, _, _, _)| w).unwrap_or(st.current_dest_win);
    let dest_view = if !cancelled && dest_win != 0 {
        view_for_window(dest_win).unwrap_or(st.current_dest_view)
    } else {
        st.current_dest_view
    };

    let final_op = if !cancelled && dest_view != 0 {
        let op = if dest_view != st.current_dest_view {
            if st.current_dest_view != 0 {
                send_drag_dest_op(st.current_dest_view, c"draggingExited:", st.session_obj);
            }
            send_drag_dest_op(dest_view, c"draggingEntered:", st.session_obj)
        } else {
            send_drag_dest_op(dest_view, c"draggingUpdated:", st.session_obj)
        };
        if let Some(ref mut cur) = *ACTIVE_DRAG.lock().unwrap() {
            cur.current_dest_view = dest_view;
            cur.last_op = op;
        }
        if op != 0 {
            let ok = send_drag_dest_op(dest_view, c"performDragOperation:", st.session_obj);
            if (ok & 0xff) != 0 { op } else { 0 }
        } else {
            0
        }
    } else {
        if st.current_dest_view != 0 {
            send_drag_dest_op(st.current_dest_view, c"draggingExited:", st.session_obj);
        }
        0
    };

    let end_pt = ACTIVE_DRAG
        .lock()
        .unwrap()
        .as_ref()
        .map(|cur| cur.last_screen_pt)
        .unwrap_or(st.last_screen_pt);
    // Clear ACTIVE_DRAG before notifying the drag source so endedAtPoint: can exit any modal loop cleanly.
    *ACTIVE_DRAG.lock().unwrap() = None;

    if std::env::var("MACRUN_TRACE_GUI").is_ok() {
        eprintln!(
            "[macrun-gui] drag finish(cancelled={cancelled}, dest=0x{dest_view:x}, final_op=0x{final_op:x})"
        );
    }
    send_drag_ended(st.source_view, st.session_obj, end_pt, final_op);
    if dest_win != 0 {
        mark_window_dirty(dest_win);
    }
    let kw = KEY_WINDOW.load(Ordering::Acquire);
    if kw != 0 && kw != dest_win {
        mark_window_dirty(kw);
    }
}

fn attach_menubar_to_eligible_windows() {
    if menubar::main_menu() == 0 {
        return;
    }
    if std::env::var("MACRUN_TRACE_GUI").is_ok() {
        let titles: Vec<String> = menubar::compute_top_bar_items()
            .into_iter()
            .map(|s| s.title)
            .collect();
        eprintln!("[macrun-gui] menubar slots: {titles:?}");
    }
    let win_list: Vec<(usize, u64)> = {
        let guard = WINDOW_IDS.lock().unwrap();
        guard
            .as_ref()
            .map(|m| m.iter().map(|(&k, &v)| (k, v)).collect())
            .unwrap_or_default()
    };
    let visible_set: HashSet<usize> = WINDOW_VISIBLE
        .lock()
        .unwrap()
        .as_ref()
        .map(|m| m.iter().filter(|(_, v)| **v).map(|(&k, _)| k).collect())
        .unwrap_or_default();
    for (nswin, wid) in win_list {
        if !visible_set.contains(&nswin) {
            continue;
        }
        if is_primary_menubar_window(nswin) {
            if !menubar::has_menubar(wid) {
                menubar::mark_window_has_menubar(wid);
                darwin_gui::x11_backend::set_window_top_inset(wid, menubar::MENU_BAR_HEIGHT);
                mark_window_dirty(nswin);
            }
            if let Some((w, _)) = darwin_gui::x11_backend::window_content_size(wid) {
                menubar::draw_menubar_for_window(wid, w);
            }
        }
    }
}

fn is_secondary_controller_class(obj: usize) -> bool {
    if obj == 0 || !is_valid_ptr(obj) {
        return false;
    }
    let cptr = object_get_class_name(obj as *const *const ObjcClass);
    if cptr.is_null() {
        return false;
    }
    let cls = unsafe { CStr::from_ptr(cptr) }.to_string_lossy();
    cls.contains("Settings")
        || cls.contains("Prefs")
        || cls.contains("Preferences")
        || cls.contains("Inspector")
        || cls.contains("Warnings")
        || cls.contains("Audition")
        || cls.contains("Status")
        || cls.contains("Editor")
        || cls.contains("Patch")
}

fn is_primary_menubar_window(nswin: usize) -> bool {
    let mask = window_style_mask(nswin);
    let is_panel =
        objc_opt_is_kind_of_class(nswin as *const c_void, (&raw const OBJC_CLASS_NSPANEL) as *const c_void)
            != 0;
    if !menubar::window_eligible_for_menubar(mask, is_panel) {
        return false;
    }
    // Exclude utility/HUD windows (NSWindowStyleMaskUtilityWindow=1<<4, HUD=1<<13)
    if (mask & ((1 << 4) | (1 << 13))) != 0 {
        return false;
    }
    // Exclude secondary windows by delegate or NSWindowController class name
    let del = WINDOW_DELEGATES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&nswin).copied())
        .unwrap_or(0);
    let ctrl = WINDOW_TO_CTRL
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&nswin).copied())
        .unwrap_or(0);
    if is_secondary_controller_class(del) || is_secondary_controller_class(ctrl) {
        return false;
    }
    // If another visible window already owns the menubar, only allow a new primary workspace
    // window (one containing a CueListOutlineView) to also get the menubar; secondary dialogs
    // like Settings/Preferences stay menubar-free (top_inset = 0).
    let other_visible_has_menubar = {
        let vis = WINDOW_VISIBLE.lock().unwrap();
        let ids = WINDOW_IDS.lock().unwrap();
        match (vis.as_ref(), ids.as_ref()) {
            (Some(vm), Some(im)) => vm.iter().any(|(w, v)| {
                *v && *w != nswin && im.get(w).is_some_and(|&id| menubar::has_menubar(id))
            }),
            _ => false,
        }
    };
    if other_visible_has_menubar {
        let has_workspace_cuelist = NIB_WINDOW_CONTROLS
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&nswin))
            .is_some_and(|v| v.iter().any(|c| c.class_name == "CueListOutlineView"));
        if !has_workspace_cuelist {
            return false;
        }
    }
    true
}

fn sync_primary_menubar_on_show(nswin: usize) {
    if menubar::main_menu() == 0 {
        return;
    }
    let Some(wid) = win_id_for_window(nswin) else {
        return;
    };
    if !is_primary_menubar_window(nswin) {
        if menubar::has_menubar(wid) {
            menubar::unmark_window_menubar(wid);
            darwin_gui::x11_backend::set_window_top_inset(wid, 0);
        }
        return;
    }
    if !menubar::has_menubar(wid) {
        menubar::mark_window_has_menubar(wid);
        darwin_gui::x11_backend::set_window_top_inset(wid, menubar::MENU_BAR_HEIGHT);
    }
    if let Some((w, _)) = darwin_gui::x11_backend::window_content_size(wid) {
        menubar::draw_menubar_for_window(wid, w);
    }
}

fn sync_primary_menubar_on_hide(nswin: usize) {
    if let Some(wid) = win_id_for_window(nswin) {
        if menubar::has_menubar(wid) {
            menubar::unmark_window_menubar(wid);
            darwin_gui::x11_backend::set_window_top_inset(wid, 0);
            attach_menubar_to_eligible_windows();
        }
    }
}

/// Drain X11 events, synthesize Cocoa `NSEvent` objects, and forward them into AppKit/Qt views.
/// Debug hook: `MACRUN_AUTOCLICK="x,y;x,y"` (window content coords, top-left origin) injects
/// synthetic left clicks into the key window after `MACRUN_AUTOCLICK_DELAY_MS` (default 2500ms).
static AUTOCLICK_STATE: Mutex<Option<(std::time::Instant, Vec<(i32, i32)>)>> = Mutex::new(None);

fn take_autoclick_events() -> Vec<darwin_gui::x11_backend::X11Event> {
    let mut g = AUTOCLICK_STATE.lock().unwrap();
    if g.is_none() {
        let Ok(spec) = std::env::var("MACRUN_AUTOCLICK") else {
            *g = Some((std::time::Instant::now(), Vec::new()));
            return Vec::new();
        };
        let delay = std::env::var("MACRUN_AUTOCLICK_DELAY_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(2500);
        let pts: Vec<(i32, i32)> = spec
            .split(';')
            .filter_map(|p| {
                let mut it = p.split(',');
                Some((it.next()?.trim().parse().ok()?, it.next()?.trim().parse().ok()?))
            })
            .collect();
        *g = Some((std::time::Instant::now() + std::time::Duration::from_millis(delay), pts));
    }
    let Some((when, pts)) = g.as_mut() else {
        return Vec::new();
    };
    if pts.is_empty() || std::time::Instant::now() < *when {
        return Vec::new();
    }
    let (x, y) = pts.remove(0);
    *when = std::time::Instant::now() + std::time::Duration::from_millis(600);
    drop(g);
    let kw = KEY_WINDOW.load(Ordering::Acquire);
    let Some(win_id) = win_id_for_window(kw) else {
        return Vec::new();
    };
    let yy = if menubar::has_menubar(win_id) { y + menubar::MENU_BAR_HEIGHT as i32 } else { y };
    eprintln!("[macrun-autoclick] click win=0x{kw:x} at ({x},{y})");
    vec![
        darwin_gui::x11_backend::X11Event::MouseDown { win_id, button: 1, x, y: yy, state: 0 },
        darwin_gui::x11_backend::X11Event::MouseUp { win_id, button: 1, x, y: yy, state: 0 },
    ]
}

type MainSelectorJob = (
    usize,
    usize,
    usize,
    Option<std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>>,
);
static MAIN_THREAD_SELECTOR_QUEUE: Mutex<std::collections::VecDeque<MainSelectorJob>> =
    Mutex::new(std::collections::VecDeque::new());
static MAIN_THREAD_HOOK_ONCE: std::sync::Once = std::sync::Once::new();

pub fn drain_main_thread_selectors() -> usize {
    let mut fired = 0usize;
    loop {
        let job = MAIN_THREAD_SELECTOR_QUEUE.lock().unwrap().pop_front();
        let Some((target, sel_ptr, arg, done_pair)) = job else {
            break;
        };
        if target != 0 && sel_ptr != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
                unsafe { core::mem::transmute(objc_msg_send as *const ()) };
            let _ = f(target as *mut c_void, sel_ptr as *const c_char, arg as *mut c_void);
            fired += 1;
        }
        if target != 0 && is_valid_ptr(target) {
            objc_release(target as *mut c_void);
        }
        if arg != 0 && is_valid_ptr(arg) {
            objc_release(arg as *mut c_void);
        }
        if let Some(pair) = done_pair {
            let (lock, cv) = &*pair;
            let mut g = lock.lock().unwrap();
            *g = true;
            cv.notify_all();
        }
    }
    fired
}

pub fn ensure_main_thread_selector_hook() {
    MAIN_THREAD_HOOK_ONCE.call_once(|| {
        cf::register_main_thread_drain_hook(drain_main_thread_selectors);
    });
}

pub fn pump_x11_events() -> usize {
    ensure_main_thread_selector_hook();
    let _ = drain_main_thread_selectors();
    let mut events = darwin_gui::x11_backend::pump_events();
    events.extend(take_autoclick_events());
    let count = events.len();
    for ev in events {
        if ACTIVE_DRAG.lock().unwrap().is_some() {
            match ev {
                darwin_gui::x11_backend::X11Event::MouseMove {
                    win_id,
                    x,
                    y,
                    state,
                } => {
                    if let Some(nswin) = find_nswin_by_win_id(win_id) {
                        let adj_y = if menubar::has_menubar(win_id) {
                            y - menubar::MENU_BAR_HEIGHT as i32
                        } else {
                            y
                        };
                        handle_drag_mouse_move(nswin, x, adj_y, map_x11_modifiers(state));
                    }
                    continue;
                }
                darwin_gui::x11_backend::X11Event::MouseUp {
                    win_id,
                    button,
                    x,
                    y,
                    state,
                } => {
                    let btn_bit = 1usize << (button.saturating_sub(1).min(7));
                    CURRENT_PRESSED_BUTTONS.fetch_and(!btn_bit, Ordering::Relaxed);
                    let mods = map_x11_modifiers(state);
                    let target = find_nswin_by_win_id(win_id).map(|nswin| {
                        let adj_y = if menubar::has_menubar(win_id) {
                            y - menubar::MENU_BAR_HEIGHT as i32
                        } else {
                            y
                        };
                        (nswin, x, adj_y, mods)
                    });
                    finish_active_drag(target, false);
                    continue;
                }
                darwin_gui::x11_backend::X11Event::KeyDown { keysym: 0xff1b, .. } => {
                    finish_active_drag(None, true);
                    continue;
                }
                _ => {}
            }
        }
        let effective_ev = match menubar::handle_x11_event(
            &ev,
            find_nswin_by_win_id,
            notify_menu_will_open,
            notify_menu_did_close,
        ) {
            menubar::MenuEventAction::Consumed => continue,
            menubar::MenuEventAction::InvokeItem {
                item_ptr,
                target,
                action,
            } => {
                invoke_menu_action(item_ptr, target, action);
                continue;
            }
            menubar::MenuEventAction::PassThrough => ev,
            menubar::MenuEventAction::ForwardAdjustedY { y: adj_y } => match ev {
                darwin_gui::x11_backend::X11Event::MouseDown {
                    win_id,
                    button,
                    x,
                    state,
                    ..
                } => darwin_gui::x11_backend::X11Event::MouseDown {
                    win_id,
                    button,
                    x,
                    y: adj_y,
                    state,
                },
                darwin_gui::x11_backend::X11Event::MouseUp {
                    win_id,
                    button,
                    x,
                    state,
                    ..
                } => darwin_gui::x11_backend::X11Event::MouseUp {
                    win_id,
                    button,
                    x,
                    y: adj_y,
                    state,
                },
                darwin_gui::x11_backend::X11Event::MouseMove {
                    win_id, x, state, ..
                } => darwin_gui::x11_backend::X11Event::MouseMove {
                    win_id,
                    x,
                    y: adj_y,
                    state,
                },
                darwin_gui::x11_backend::X11Event::Scroll {
                    win_id,
                    x,
                    delta_y,
                    state,
                    ..
                } => darwin_gui::x11_backend::X11Event::Scroll {
                    win_id,
                    x,
                    y: adj_y,
                    delta_y,
                    state,
                },
                other => other,
            },
        };
        match effective_ev {
            darwin_gui::x11_backend::X11Event::Expose { win_id } => {
                if let Some(nswin) = find_nswin_by_win_id(win_id) {
                    mark_window_dirty(nswin);
                }
            }
            darwin_gui::x11_backend::X11Event::Moved { win_id, x, y } => {
                if let Some(nswin) = find_nswin_by_win_id(win_id) {
                    let inset = darwin_gui::x11_backend::window_top_inset(win_id);
                    let (_sw, sh) = darwin_gui::x11_backend::screen_dimensions();
                    {
                        let mut guard = WINDOW_FRAMES.lock().unwrap();
                        let map = guard.get_or_insert_with(HashMap::new);
                        if let Some(frame) = map.get_mut(&nswin) {
                            frame.origin.x = x as f64;
                            frame.origin.y = sh - (y as f64 + inset as f64 + frame.size.height);
                        }
                    }
                    post_ns_notification("NSWindowDidMoveNotification", nswin as *mut c_void);
                    invoke_window_delegate_sel(nswin, c"windowDidMove:");
                }
            }
            darwin_gui::x11_backend::X11Event::Resize {
                win_id,
                width,
                height,
            } => {
                if let Some(nswin) = find_nswin_by_win_id(win_id) {
                    let view = WINDOW_VIEWS
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&nswin).copied());
                    let old_cv_size = {
                        let mut guard = WINDOW_FRAMES.lock().unwrap();
                        let map = guard.get_or_insert_with(HashMap::new);
                        let prev_cv = view.and_then(|v| map.get(&v).map(|r| r.size));
                        let entry = map.entry(nswin).or_insert(darwin_gui::coregraphics::CGRect {
                            origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                            size: darwin_gui::coregraphics::CGSize {
                                width: width as f64,
                                height: height as f64,
                            },
                        });
                        entry.size.width = width as f64;
                        entry.size.height = height as f64;
                        if let Some(v) = view {
                            map.insert(
                                v,
                                darwin_gui::coregraphics::CGRect {
                                    origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                                    size: darwin_gui::coregraphics::CGSize {
                                        width: width as f64,
                                        height: height as f64,
                                    },
                                },
                            );
                        }
                        prev_cv
                    };
                    if let Some(v) = view {
                        if let Some(old_sz) = old_cv_size {
                            propagate_view_resize(
                                v,
                                old_sz,
                                darwin_gui::coregraphics::CGSize {
                                    width: width as f64,
                                    height: height as f64,
                                },
                            );
                        }
                        sync_view_subtree_gl_rects(v);
                        invoke_window_delegate_sel(nswin, c"windowDidResize:");
                    }
                    if let Some(m) = WORKSPACE_SPLIT_Y.lock().unwrap().as_mut() {
                        m.remove(&nswin);
                    }
                    post_ns_notification("NSWindowDidResizeNotification", nswin as *mut c_void);
                    mark_window_dirty(nswin);
                }
            }
            darwin_gui::x11_backend::X11Event::MouseDown {
                win_id,
                button,
                x,
                y,
                state,
            } => {
                let Some(nswin) = find_nswin_by_win_id(win_id) else {
                    continue;
                };
                if window_can_become_key(nswin) {
                    set_key_window(nswin);
                }
                let mods = map_x11_modifiers(state);
                CURRENT_MODIFIER_FLAGS.store(mods, Ordering::Relaxed);
                let btn_bit = 1usize << (button.saturating_sub(1).min(7));
                CURRENT_PRESSED_BUTTONS.fetch_or(btn_bit, Ordering::Relaxed);

                let frame = window_frame_or_default(nswin);
                let cocoa_y = (frame.size.height - y as f64).max(0.0);
                *LAST_SCREEN_MOUSE.lock().unwrap() = darwin_gui::coregraphics::CGPoint {
                    x: frame.origin.x + x as f64,
                    y: frame.origin.y + cocoa_y,
                };
                let now = event_timestamp_secs();
                let click_cnt = next_click_count(win_id, button, x, y, now);
                let (ev_type, btn_num, sel): (usize, isize, &CStr) = match button {
                    3 => (3, 1, c"rightMouseDown:"),
                    2 => (25, 2, c"otherMouseDown:"),
                    _ => (1, 0, c"mouseDown:"),
                };
                let ev_ptr = alloc_ns_event(NsEventObj {
                    isa: &raw const OBJC_CLASS_NSEVENT,
                    event_type: ev_type,
                    window: nswin as *mut c_void,
                    location_in_window: darwin_gui::coregraphics::CGPoint {
                        x: x as f64,
                        y: cocoa_y,
                    },
                    button_number: btn_num,
                    click_count: click_cnt,
                    modifier_flags: mods,
                    key_code: 0,
                    chars_cf: empty_cf_string(),
                    delta_y: 0.0,
                    timestamp: now,
                });
                CURRENT_EVENT.store(ev_ptr as usize, Ordering::Release);
                if button == 1 {
                    let hit_split = WORKSPACE_SPLIT_Y
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&nswin).copied())
                        .is_some_and(|sy| y >= sy - 5 && y <= sy + 4);
                    if hit_split {
                        *ACTIVE_SPLIT_DRAG.lock().unwrap() = Some(nswin);
                        mark_window_dirty(nswin);
                        continue;
                    }
                    // When the fallback Rust Cue Inspector is rendered (guest InspectorController has not populated pane views),
                    // handle clicks on Inspector tabs, 'Choose File...' target picker, fields, Continue mode, and checkboxes.
                    let guest_has_insp = {
                        let ctrls = collect_live_controls_for_window(nswin, frame.size.width, frame.size.height);
                        !ctrls.iter().any(|c| c.title == "No Cue Selected")
                            && ctrls.iter().any(|c| c.class_name == "InspectorContainerView")
                    };
                    if !guest_has_insp {
                        if let Some((live_tv, rows)) = active_cue_list_outline() {
                            let split_y = WORKSPACE_SPLIT_Y
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|m| m.get(&nswin).copied())
                                .unwrap_or_else(|| ((frame.size.height as i32) * 55 / 100).clamp(180, (frame.size.height as i32 - 120).max(200)));
                            let iry = split_y + 5;
                            let body_y = iry + 26 + 10;
                            let irw = frame.size.width as i32;
                            let irh = ((frame.size.height as i32) - 34 - iry).max(48);
                            let mx = 216;
                            let mw = (irw - 398).max(160);
                            if y >= iry && y <= iry + 26 {
                                let mut tx = 6;
                                for tidx in 0..4usize {
                                    if x >= tx && x <= tx + 66 {
                                        INSPECTOR_ACTIVE_TAB.store(tidx, Ordering::Relaxed);
                                        *INSPECTOR_ACTIVE_FIELD.lock().unwrap() = None;
                                        mark_window_dirty(nswin);
                                        break;
                                    }
                                    tx += 70;
                                }
                                continue;
                            }
                            let active_tab = INSPECTOR_ACTIVE_TAB.load(Ordering::Relaxed).min(3);
                            let sr_tmp = TABLE_SELECTED_ROW
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|sm| sm.get(&live_tv).copied())
                                .filter(|&r| r >= 0 && (r as usize) < rows.len())
                                .unwrap_or((rows.len() - 1) as isize) as usize;
                            let cue_ptr_tmp = active_selected_cue_ptr(live_tv);
                            if active_tab == 0 && cue_ptr_tmp != 0 && is_valid_ptr(cue_ptr_tmp) {
                                // Target 'Choose File...' button (Audio / Video / MIDI File cues)
                                let row_ref = rows.get(sr_tmp);
                                let supports_file = row_ref.is_some_and(|r| {
                                    r.has_file_targets || matches!(r.q_type.as_str(), "Video" | "Audio" | "MIDI File")
                                });
                                let ty = body_y + 26;
                                let mbox_x = mx + 46;
                                let mbox_w = mw - 46;
                                if supports_file && y >= ty && y <= ty + 24 && x >= mbox_x && x <= mbox_x + mbox_w {
                                    let qt = row_ref.map(|r| r.q_type.clone()).unwrap_or_default();
                                    attach_file_target_to_cue(live_tv, cue_ptr_tmp, &qt);
                                    mark_window_dirty(nswin);
                                    continue;
                                }
                                // Continue mode popup
                                if y >= body_y + 104 && y <= body_y + 128 && x >= 78 && x <= 198 {
                                    let next_mode = (row_ref.map(|c| c.continue_mode).unwrap_or(0) + 1) % 3;
                                    let sel = sel_register_name(c"setContinueMode:".as_ptr());
                                    let imp = resolve_macho_imp(cue_ptr_tmp as *mut c_void, sel);
                                    if imp != 0 {
                                        let f: extern "C" fn(*mut c_void, *const c_char, usize) =
                                            unsafe { core::mem::transmute(imp) };
                                        f(cue_ptr_tmp as *mut c_void, sel, next_mode);
                                    }
                                    let _ = reload_outline_view_rows(live_tv);
                                    mark_window_dirty(nswin);
                                    continue;
                                }
                                // Checkboxes (Flagged, Auto-load, Armed)
                                let cbx = irw - 28;
                                if x >= cbx - 6 && x <= cbx + 18 {
                                    let mut handled_cb = false;
                                    if y >= body_y + 24 && y <= body_y + 44 {
                                        let nv = !row_ref.map(|c| c.flagged).unwrap_or(false);
                                        let sel = sel_register_name(c"setFlagged:".as_ptr());
                                        let imp = resolve_macho_imp(cue_ptr_tmp as *mut c_void, sel);
                                        if imp != 0 {
                                            let f: extern "C" fn(*mut c_void, *const c_char, u8) = unsafe { core::mem::transmute(imp) };
                                            f(cue_ptr_tmp as *mut c_void, sel, nv as u8);
                                        }
                                        handled_cb = true;
                                    } else if y >= body_y + 48 && y <= body_y + 68 {
                                        let nv = !row_ref.map(|c| c.auto_load).unwrap_or(false);
                                        let sel = sel_register_name(c"setAutoLoad:".as_ptr());
                                        let imp = resolve_macho_imp(cue_ptr_tmp as *mut c_void, sel);
                                        if imp != 0 {
                                            let f: extern "C" fn(*mut c_void, *const c_char, u8) = unsafe { core::mem::transmute(imp) };
                                            f(cue_ptr_tmp as *mut c_void, sel, nv as u8);
                                        }
                                        handled_cb = true;
                                    } else if y >= body_y + 72 && y <= body_y + 92 {
                                        let nv = !row_ref.map(|c| c.armed).unwrap_or(true);
                                        let sel = sel_register_name(c"setArmed:".as_ptr());
                                        let imp = resolve_macho_imp(cue_ptr_tmp as *mut c_void, sel);
                                        if imp != 0 {
                                            let f: extern "C" fn(*mut c_void, *const c_char, u8) = unsafe { core::mem::transmute(imp) };
                                            f(cue_ptr_tmp as *mut c_void, sel, nv as u8);
                                        }
                                        handled_cb = true;
                                    }
                                    if handled_cb {
                                        let _ = reload_outline_view_rows(live_tv);
                                        mark_window_dirty(nswin);
                                        continue;
                                    }
                                }
                                let hit_field: Option<(InspectorField, String)> = if y >= body_y && y <= body_y + 22 && x >= mbox_x && x <= mbox_x + mbox_w {
                                    let cur = row_ref.map(|c| c.name.as_str()).unwrap_or("");
                                    let init = if cur.starts_with("(Untitled") { String::new() } else { cur.to_string() };
                                    Some((InspectorField::Name, init))
                                } else if y >= body_y && y <= body_y + 22 && x >= 78 && x <= 198 {
                                    Some((InspectorField::Number, row_ref.map(|c| c.number.clone()).unwrap_or_default()))
                                } else if y >= body_y + 26 && y <= body_y + 48 && x >= 78 && x <= 198 {
                                    Some((InspectorField::Duration, row_ref.map(|c| c.duration.clone()).unwrap_or_default()))
                                } else if y >= body_y + 52 && y <= body_y + 74 && x >= 78 && x <= 198 {
                                    Some((InspectorField::PreWait, row_ref.map(|c| c.pre_wait.clone()).unwrap_or_default()))
                                } else if y >= body_y + 78 && y <= body_y + 100 && x >= 78 && x <= 198 {
                                    Some((InspectorField::PostWait, row_ref.map(|c| c.post_wait.clone()).unwrap_or_default()))
                                } else if y >= body_y + 52 && y <= (iry + irh - 8) && x >= mbox_x && x <= mbox_x + mbox_w {
                                    let cur_notes = read_guest_string_prop(cue_ptr_tmp, c"notes");
                                    Some((InspectorField::Notes, cur_notes))
                                } else {
                                    None
                                };
                                if let Some((fld, init_val)) = hit_field {
                                    *INSPECTOR_ACTIVE_FIELD.lock().unwrap() = Some((nswin, live_tv, cue_ptr_tmp, fld, init_val));
                                    mark_window_dirty(nswin);
                                    continue;
                                } else if INSPECTOR_ACTIVE_FIELD.lock().unwrap().take().is_some() {
                                    mark_window_dirty(nswin);
                                }
                            }
                        }
                    }
                }
                let mut target = hit_test_guest_view(nswin, x as f64, cocoa_y, sel).or_else(|| view_for_window(nswin));
                if button == 3 {
                    let split_y = WORKSPACE_SPLIT_Y
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&nswin).copied())
                        .unwrap_or_else(|| ((frame.size.height as i32) * 45 / 100).clamp(180, (frame.size.height as i32 - 120).max(200)));
                    if y >= 132 && y <= split_y {
                        if let Some((live_tv, live_len)) = any_cue_list_outline_tv() {
                            let row = ((y - 132) / 24).max(0) as usize;
                            if row < live_len {
                                TABLE_CLICKED_ROW
                                    .lock()
                                    .unwrap()
                                    .get_or_insert_with(HashMap::new)
                                    .insert(live_tv, row as isize);
                                TABLE_SELECTED_ROW
                                    .lock()
                                    .unwrap()
                                    .get_or_insert_with(HashMap::new)
                                    .insert(live_tv, row as isize);
                                *INSPECTOR_ACTIVE_FIELD.lock().unwrap() = None;
                            }
                            target = Some(live_tv);
                        }
                    }
                }
                MOUSE_DOWN_VIEW.store(target.unwrap_or(0), Ordering::Release);
                if let Some(view) = target {
                    if std::env::var("MACRUN_TRACE_GUI").is_ok() {
                        eprintln!(
                            "[macrun-gui] mouseDown(win_id={win_id}, btn={button}, x11=({x},{y}), cocoa_y={cocoa_y:.1}, view=0x{view:x})"
                        );
                    }
                    dispatch_view_event(view, sel, ev_ptr);
                    if button == 3 && !menubar::has_active_dropdown() {
                        let mfe_sel = sel_register_name(c"menuForEvent:".as_ptr());
                        let mfe_imp = resolve_macho_imp(view as *mut c_void, mfe_sel);
                        let menu_ptr = if mfe_imp != 0 {
                            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
                                unsafe { core::mem::transmute(mfe_imp) };
                            f(view as *mut c_void, mfe_sel, ev_ptr) as usize
                        } else {
                            msg_send0(view as *mut c_void, c"menu") as usize
                        };
                        if menu_ptr != 0 {
                            menubar::open_context_menu(
                                nswin,
                                win_id,
                                menu_ptr,
                                x,
                                y,
                                notify_menu_will_open,
                                notify_menu_did_close,
                            );
                        }
                    }
                    mark_window_dirty(nswin);
                }
            }
            darwin_gui::x11_backend::X11Event::MouseUp {
                win_id,
                button,
                x,
                y,
                state,
            } => {
                let Some(nswin) = find_nswin_by_win_id(win_id) else {
                    continue;
                };
                let mods = map_x11_modifiers(state);
                CURRENT_MODIFIER_FLAGS.store(mods, Ordering::Relaxed);
                let btn_bit = 1usize << (button.saturating_sub(1).min(7));
                CURRENT_PRESSED_BUTTONS.fetch_and(!btn_bit, Ordering::Relaxed);

                let frame = window_frame_or_default(nswin);
                let cocoa_y = (frame.size.height - y as f64).max(0.0);
                *LAST_SCREEN_MOUSE.lock().unwrap() = darwin_gui::coregraphics::CGPoint {
                    x: frame.origin.x + x as f64,
                    y: frame.origin.y + cocoa_y,
                };
                let (ev_type, btn_num, sel): (usize, isize, &CStr) = match button {
                    3 => (4, 1, c"rightMouseUp:"),
                    2 => (26, 2, c"otherMouseUp:"),
                    _ => (2, 0, c"mouseUp:"),
                };
                let ev_ptr = alloc_ns_event(NsEventObj {
                    isa: &raw const OBJC_CLASS_NSEVENT,
                    event_type: ev_type,
                    window: nswin as *mut c_void,
                    location_in_window: darwin_gui::coregraphics::CGPoint {
                        x: x as f64,
                        y: cocoa_y,
                    },
                    button_number: btn_num,
                    click_count: current_click_count(win_id, button),
                    modifier_flags: mods,
                    key_code: 0,
                    chars_cf: empty_cf_string(),
                    delta_y: 0.0,
                    timestamp: event_timestamp_secs(),
                });
                CURRENT_EVENT.store(ev_ptr as usize, Ordering::Release);
                let down_view = MOUSE_DOWN_VIEW.swap(0, Ordering::AcqRel);
                let guest_up = (down_view != 0 && Some(down_view) != view_for_window(nswin)).then(|| {
                    let cls = unsafe { *(down_view as *const *const MachOObjcClass) };
                    lookup_imp_from_class(cls, sel_str(sel_register_name(sel.as_ptr()))) != 0
                }) == Some(true);
                if button == 1 {
                    let mut drag = ACTIVE_SPLIT_DRAG.lock().unwrap();
                    if *drag == Some(nswin) {
                        *drag = None;
                        drop(drag);
                        mark_window_dirty(nswin);
                        continue;
                    }
                }
                if button == 1 && hit_test_and_dispatch_nib_click(nswin, x as f64, cocoa_y) {
                    continue;
                }
                if guest_up {
                    if std::env::var("MACRUN_TRACE_GUI").is_ok() {
                        eprintln!("[macrun-gui] mouseUp -> guest view 0x{down_view:x}");
                    }
                    let before_rows: usize = TABLE_ROW_COUNT
                        .lock()
                        .unwrap()
                        .as_ref()
                        .map(|m| m.values().sum())
                        .unwrap_or(0);
                    dispatch_view_event(down_view, sel, ev_ptr);
                    let mut all_tvs: Vec<usize> = TABLE_DATASOURCES
                        .lock()
                        .unwrap()
                        .as_ref()
                        .map(|m| m.keys().copied().collect())
                        .unwrap_or_default();
                    if let Some(m) = NIB_VIEW_META.lock().unwrap().as_ref() {
                        for (&v, md) in m {
                            if md.class_name == "CueListOutlineView" && !all_tvs.contains(&v) {
                                all_tvs.push(v);
                            }
                        }
                    }
                    let tvs: Vec<usize> = all_tvs
                        .into_iter()
                        .filter(|&tv| is_cue_list_outline_view(tv))
                        .collect();
                    for tv in tvs {
                        let _ = reload_outline_view_rows(tv);
                    }
                    let after_rows: usize = TABLE_ROW_COUNT
                        .lock()
                        .unwrap()
                        .as_ref()
                        .map(|m| m.values().sum())
                        .unwrap_or(0);
                    if button == 1 && after_rows == before_rows {
                        let is_cue_bar_icon = NIB_VIEW_META
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|m| m.get(&down_view))
                            .is_some_and(|md| md.class_name == "CueBarIcon");
                        if is_cue_bar_icon {
                            let ctrl = msg_send0(down_view as *mut c_void, c"cueBarController");
                            let ccls = msg_send0(down_view as *mut c_void, c"cueClass");
                            if !ctrl.is_null() && !ccls.is_null() {
                                let bsel = sel_register_name(c"buildCueOfType:".as_ptr());
                                let bimp = resolve_macho_imp(ctrl, bsel);
                                if bimp != 0 {
                                    let bf: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
                                        unsafe { core::mem::transmute(bimp) };
                                    let _ = bf(ctrl, bsel, ccls);
                                }
                            }
                        }
                    }
                    mark_window_dirty(nswin);
                    continue;
                }
                if let Some(view) = view_for_window(nswin) {
                    if std::env::var("MACRUN_TRACE_GUI").is_ok() {
                        eprintln!(
                            "[macrun-gui] mouseUp(win_id={win_id}, btn={button}, x11=({x},{y}), cocoa_y={cocoa_y:.1}, view=0x{view:x})"
                        );
                    }
                    dispatch_view_event(view, sel, ev_ptr);
                    mark_window_dirty(nswin);
                    if !window_can_become_key(nswin) {
                        let kw = KEY_WINDOW.load(Ordering::Acquire);
                        if kw != 0 {
                            mark_window_dirty(kw);
                        }
                    }
                }
            }
            darwin_gui::x11_backend::X11Event::MouseMove {
                win_id,
                x,
                y,
                state,
            } => {
                let Some(nswin) = find_nswin_by_win_id(win_id) else {
                    continue;
                };
                let mods = map_x11_modifiers(state);
                CURRENT_MODIFIER_FLAGS.store(mods, Ordering::Relaxed);
                let pressed = CURRENT_PRESSED_BUTTONS.load(Ordering::Relaxed);
                if (pressed & 1) != 0 && *ACTIVE_SPLIT_DRAG.lock().unwrap() == Some(nswin) {
                    let frame = window_frame_or_default(nswin);
                    let max_y = (frame.size.height as i32 - 90).max(190);
                    let clamped = y.clamp(165, max_y);
                    WORKSPACE_SPLIT_Y
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(nswin, clamped);
                    mark_window_dirty(nswin);
                    continue;
                }
                let (ev_type, btn_num, sel): (usize, isize, &CStr) = if (pressed & 1) != 0 {
                    (6, 0, c"mouseDragged:")
                } else if (pressed & 4) != 0 {
                    (7, 1, c"rightMouseDragged:")
                } else if (pressed & 2) != 0 {
                    (27, 2, c"otherMouseDragged:")
                } else {
                    (5, 0, c"mouseMoved:")
                };
                let frame = window_frame_or_default(nswin);
                let cocoa_y = (frame.size.height - y as f64).max(0.0);
                *LAST_SCREEN_MOUSE.lock().unwrap() = darwin_gui::coregraphics::CGPoint {
                    x: frame.origin.x + x as f64,
                    y: frame.origin.y + cocoa_y,
                };
                let ev_ptr = alloc_ns_event(NsEventObj {
                    isa: &raw const OBJC_CLASS_NSEVENT,
                    event_type: ev_type,
                    window: nswin as *mut c_void,
                    location_in_window: darwin_gui::coregraphics::CGPoint {
                        x: x as f64,
                        y: cocoa_y,
                    },
                    button_number: btn_num,
                    click_count: 1,
                    modifier_flags: mods,
                    key_code: 0,
                    chars_cf: empty_cf_string(),
                    delta_y: 0.0,
                    timestamp: event_timestamp_secs(),
                });
                CURRENT_EVENT.store(ev_ptr as usize, Ordering::Release);
                let down_view = MOUSE_DOWN_VIEW.load(Ordering::Acquire);
                let target = if pressed != 0 && down_view != 0 {
                    Some(down_view)
                } else {
                    view_for_window(nswin)
                };
                if let Some(view) = target {
                    dispatch_view_event(view, sel, ev_ptr);
                    if pressed != 0 {
                        mark_window_dirty(nswin);
                    }
                }
            }
            darwin_gui::x11_backend::X11Event::Scroll {
                win_id,
                x,
                y,
                delta_y,
                state,
            } => {
                let Some(nswin) = find_nswin_by_win_id(win_id) else {
                    continue;
                };
                let mods = map_x11_modifiers(state);
                CURRENT_MODIFIER_FLAGS.store(mods, Ordering::Relaxed);
                let frame = window_frame_or_default(nswin);
                let cocoa_y = (frame.size.height - y as f64).max(0.0);
                *LAST_SCREEN_MOUSE.lock().unwrap() = darwin_gui::coregraphics::CGPoint {
                    x: frame.origin.x + x as f64,
                    y: frame.origin.y + cocoa_y,
                };
                let ev_ptr = alloc_ns_event(NsEventObj {
                    isa: &raw const OBJC_CLASS_NSEVENT,
                    event_type: 22,
                    window: nswin as *mut c_void,
                    location_in_window: darwin_gui::coregraphics::CGPoint {
                        x: x as f64,
                        y: cocoa_y,
                    },
                    button_number: 0,
                    click_count: 1,
                    modifier_flags: mods,
                    key_code: 0,
                    chars_cf: empty_cf_string(),
                    delta_y,
                    timestamp: event_timestamp_secs(),
                });
                CURRENT_EVENT.store(ev_ptr as usize, Ordering::Release);
                if let Some(view) = view_for_window(nswin) {
                    dispatch_view_event(view, c"scrollWheel:", ev_ptr);
                    mark_window_dirty(nswin);
                }
            }
            darwin_gui::x11_backend::X11Event::KeyDown {
                win_id,
                keycode,
                keysym,
                chars,
                state,
            } => {
                let Some(nswin) = find_nswin_by_win_id(win_id) else {
                    continue;
                };
                let mods = map_x11_modifiers(state);
                CURRENT_MODIFIER_FLAGS.store(mods, Ordering::Relaxed);
                let (mac_code, text) = map_x11_keycode_and_chars(keycode, keysym, &chars);
                let chars_cf = if text.is_empty() {
                    empty_cf_string()
                } else {
                    cf::create_cf_string_from_str(&text)
                };
                let ev_ptr = alloc_ns_event(NsEventObj {
                    isa: &raw const OBJC_CLASS_NSEVENT,
                    event_type: 10,
                    window: nswin as *mut c_void,
                    location_in_window: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                    button_number: 0,
                    click_count: 1,
                    modifier_flags: mods,
                    key_code: mac_code,
                    chars_cf,
                    delta_y: 0.0,
                    timestamp: event_timestamp_secs(),
                });
                CURRENT_EVENT.store(ev_ptr as usize, Ordering::Release);
                let active_insp = INSPECTOR_ACTIVE_FIELD
                    .lock()
                    .unwrap()
                    .as_ref()
                    .filter(|(w_id, _, _, _, _)| *w_id == nswin)
                    .cloned();
                if let Some((_, live_tv, cue_ptr, fld, mut buf)) = active_insp {
                    match keysym {
                        0xff1b => {
                            *INSPECTOR_ACTIVE_FIELD.lock().unwrap() = None;
                            mark_window_dirty(nswin);
                            continue;
                        }
                        0xff0d | 0xff8d => {
                            commit_inspector_field_to_cue(live_tv, cue_ptr, fld, &buf);
                            *INSPECTOR_ACTIVE_FIELD.lock().unwrap() = None;
                            mark_window_dirty(nswin);
                            continue;
                        }
                        0xff08 => {
                            buf.pop();
                            commit_inspector_field_to_cue(live_tv, cue_ptr, fld, &buf);
                            *INSPECTOR_ACTIVE_FIELD.lock().unwrap() = Some((nswin, live_tv, cue_ptr, fld, buf));
                            mark_window_dirty(nswin);
                            continue;
                        }
                        _ => {
                            if !text.is_empty() && text.chars().all(|c| !c.is_control()) {
                                buf.push_str(&text);
                                commit_inspector_field_to_cue(live_tv, cue_ptr, fld, &buf);
                                *INSPECTOR_ACTIVE_FIELD.lock().unwrap() = Some((nswin, live_tv, cue_ptr, fld, buf));
                                mark_window_dirty(nswin);
                                continue;
                            }
                        }
                    }
                }
                let focused_tf = WINDOW_FIRST_RESPONDER
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&nswin).copied())
                    .filter(|&v| {
                        NIB_VIEW_META
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|mp| mp.get(&v))
                            .is_some_and(|md| {
                                matches!(
                                    md.kind,
                                    crate::nib::NibViewKind::TextField
                                        | crate::nib::NibViewKind::TextView
                                )
                            })
                    });
                if let Some(tf_view) = focused_tf {
                    let has_cmd = (mods & (1 << 20)) != 0;
                    if !has_cmd {
                        let (mut edited, mut committed) = (false, false);
                        if keysym == 0xff1b {
                            if let Some(m) = WINDOW_FIRST_RESPONDER.lock().unwrap().as_mut() {
                                m.remove(&nswin);
                            }
                            mark_window_dirty(nswin);
                            continue;
                        } else if keysym == 0xff08 {
                            if let Some(m) = NIB_VIEW_META.lock().unwrap().as_mut().and_then(|mp| mp.get_mut(&tf_view)) {
                                m.title.pop();
                                edited = true;
                            }
                        } else if keysym == 0xff0d || keysym == 0xff8d {
                            committed = true;
                        } else if !text.is_empty() && !text.chars().any(|ch| ch.is_control()) {
                            if let Some(m) = NIB_VIEW_META.lock().unwrap().as_mut().and_then(|mp| mp.get_mut(&tf_view)) {
                                m.title.push_str(&text);
                                edited = true;
                            }
                        }
                        if edited {
                            post_ns_notification("NSControlTextDidChangeNotification", tf_view as *mut c_void);
                            mark_window_dirty(nswin);
                            continue;
                        }
                        if committed {
                            let (act, tgt) = NIB_VIEW_META
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|mp| mp.get(&tf_view))
                                .map(|m| (m.action, m.target))
                                .unwrap_or((0, 0));
                            dispatch_control_action(act, tgt, tf_view);
                            post_ns_notification("NSControlTextDidEndEditingNotification", tf_view as *mut c_void);
                            mark_window_dirty(nswin);
                            continue;
                        }
                    }
                }
                let responder = {
                    let fr = WINDOW_FIRST_RESPONDER
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&nswin).copied())
                        .unwrap_or(0);
                    let mut cur = fr;
                    let mut found = None;
                    let kd_sel = sel_register_name(c"keyDown:".as_ptr());
                    for _ in 0..24 {
                        if cur == 0 || !is_valid_ptr(cur) {
                            break;
                        }
                        if resolve_macho_imp(cur as *mut c_void, kd_sel) != 0 {
                            found = Some(cur);
                            break;
                        }
                        cur = VIEW_TO_SUPER
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|m| m.get(&cur).copied())
                            .unwrap_or(0);
                    }
                    found.or_else(|| view_for_window(nswin))
                };
                if keysym == 0xff1b {
                    crate::video_player::panic_or_hard_stop(1.0);
                } else if keysym == 0x20 && active_cue_list_outline().is_some() {
                    trigger_selected_cue_media_playback();
                } else if (keysym == 0x70 || keysym == 0x50) && (mods & (1 << 20)) == 0 && active_cue_list_outline().is_some() {
                    crate::video_player::toggle_pause_all();
                }
                if let Some(view) = responder {
                    if std::env::var("MACRUN_TRACE_GUI").is_ok() {
                        eprintln!(
                            "[macrun-gui] keyDown(win_id={win_id}, keycode={keycode}, keysym=0x{keysym:x}, mac=0x{mac_code:x}, text={text:?}, view=0x{view:x})"
                        );
                    }
                    dispatch_view_event(view, c"keyDown:", ev_ptr);
                    mark_window_dirty(nswin);
                }
            }
            darwin_gui::x11_backend::X11Event::KeyUp {
                win_id,
                keycode,
                keysym,
                chars,
                state,
            } => {
                let Some(nswin) = find_nswin_by_win_id(win_id) else {
                    continue;
                };
                let mods = map_x11_modifiers(state);
                CURRENT_MODIFIER_FLAGS.store(mods, Ordering::Relaxed);
                let (mac_code, text) = map_x11_keycode_and_chars(keycode, keysym, &chars);
                let chars_cf = if text.is_empty() {
                    empty_cf_string()
                } else {
                    cf::create_cf_string_from_str(&text)
                };
                let ev_ptr = alloc_ns_event(NsEventObj {
                    isa: &raw const OBJC_CLASS_NSEVENT,
                    event_type: 11,
                    window: nswin as *mut c_void,
                    location_in_window: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                    button_number: 0,
                    click_count: 1,
                    modifier_flags: mods,
                    key_code: mac_code,
                    chars_cf,
                    delta_y: 0.0,
                    timestamp: event_timestamp_secs(),
                });
                CURRENT_EVENT.store(ev_ptr as usize, Ordering::Release);
                let responder = {
                    let fr = WINDOW_FIRST_RESPONDER
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&nswin).copied())
                        .unwrap_or(0);
                    let mut cur = fr;
                    let mut found = None;
                    let ku_sel = sel_register_name(c"keyUp:".as_ptr());
                    for _ in 0..24 {
                        if cur == 0 || !is_valid_ptr(cur) {
                            break;
                        }
                        if resolve_macho_imp(cur as *mut c_void, ku_sel) != 0 {
                            found = Some(cur);
                            break;
                        }
                        cur = VIEW_TO_SUPER
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|m| m.get(&cur).copied())
                            .unwrap_or(0);
                    }
                    found.or_else(|| view_for_window(nswin))
                };
                if let Some(view) = responder {
                    if std::env::var("MACRUN_TRACE_GUI").is_ok() {
                        eprintln!(
                            "[macrun-gui] keyUp(win_id={win_id}, keycode={keycode}, keysym=0x{keysym:x}, mac=0x{mac_code:x}, text={text:?}, view=0x{view:x})"
                        );
                    }
                    dispatch_view_event(view, c"keyUp:", ev_ptr);
                    mark_window_dirty(nswin);
                }
            }
            darwin_gui::x11_backend::X11Event::CloseRequested { win_id } => {
                if crate::video_player::handle_stage_window_close(win_id) {
                    continue;
                }
                let Some(nswin) = find_nswin_by_win_id(win_id) else {
                    continue;
                };
                let is_modal = MODAL_SESSIONS
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|&(_, w)| w == nswin);
                if is_modal {
                    MODAL_STOP_CODE.store(-1001, Ordering::Release); // NSModalResponseAbort
                    MODAL_STOPPED.store(true, Ordering::Release);
                    WINDOW_VISIBLE
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(nswin, false);
                    darwin_gui::x11_backend::hide_window(win_id);
                    continue;
                }
                let del = WINDOW_DELEGATES
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&nswin).copied());
                let should_close = if let Some(d) = del {
                    let sel = sel_register_name(c"windowShouldClose:".as_ptr());
                    let imp = resolve_macho_imp(d as *mut c_void, sel);
                    if imp != 0 {
                        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> u8 =
                            unsafe { core::mem::transmute(imp) };
                        f(d as *mut c_void, sel, nswin as *mut c_void) != 0
                    } else {
                        true
                    }
                } else {
                    true
                };
                if should_close {
                    WINDOW_VISIBLE
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(nswin, false);
                    WINDOW_IDS.lock().unwrap().as_mut().map(|m| m.remove(&nswin));
                    menubar::unmark_window_menubar(win_id);
                    darwin_gui::x11_backend::destroy_window(win_id);
                    let any_visible = WINDOW_VISIBLE
                        .lock()
                        .unwrap()
                        .as_ref()
                        .is_some_and(|m| m.values().any(|&v| v));
                    let any_modal = !MODAL_SESSIONS.lock().unwrap().is_empty();
                    if !any_visible && !any_modal {
                        std::process::exit(0);
                    }
                }
            }
        }
    }
    count
}

pub fn trace_objc() -> bool {
    static CACHED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CACHED.get_or_init(|| std::env::var_os("MACRUN_TRACE_OBJC").is_some())
}

pub extern "C" fn objc_msg_send_builtin(
    self_obj: *mut c_void,
    sel: *const c_char,
    a1: *mut c_void,
    a2: usize,
    a3: usize,
    a4: usize,
    xmm0: f64,
    xmm1: f64,
    xmm2: f64,
    xmm3: f64,
    stack_rect: darwin_gui::coregraphics::CGRect,
) -> *mut c_void {
    if self_obj.is_null() || sel.is_null() {
        return core::ptr::null_mut();
    }
    let sname = sel_str(sel);
    if trace_objc() {
        let cname = unsafe { CStr::from_ptr(object_get_class_name(self_obj as *const *const ObjcClass)) }
            .to_str()
            .unwrap_or("?");
        eprintln!(
            "[macrun-objc] [{cname} {sname}] (self=0x{:x} a1=0x{:x})",
            self_obj as usize, a1 as usize
        );
    }
    if let Some(res) = crate::avfoundation::try_dispatch_selector(self_obj, sname, a1, a2, a3) {
        return res;
    }
    match sname {
        "getCharacters:range:" => {
            cf::cf_string_get_characters(
                self_obj,
                cf::CfRange {
                    location: a2 as isize,
                    length: a3 as isize,
                },
                a1 as *mut u16,
            );
            core::ptr::null_mut()
        }
        "processInfo" => (&raw const NSPROCESSINFO_SINGLETON) as *mut c_void,
        "operatingSystemVersionString" => {
            cf::create_cf_string_from_str(darwin_sys::os_version::active_os_strings().os_version_str())
        }
        "mainBundle" | "bundleForClass:" => (&raw const NSBUNDLE_MAIN_SINGLETON) as *mut c_void,
        "localizedStringForKey:value:table:" => {
            let val_ptr = a2 as *mut c_void;
            if let Some(s) = cf::read_cf_string(val_ptr) {
                if !s.is_empty() {
                    return val_ptr;
                }
            }
            a1
        }
        "defaultCenter" => (&raw const NSNOTIFICATIONCENTER_SINGLETON) as *mut c_void,
        "standardUserDefaults" => (&raw const NSUSERDEFAULTS_SINGLETON) as *mut c_void,
        "defaultManager" => (&raw const NSFILEMANAGER_SINGLETON) as *mut c_void,
        "bundlePath" => {
            let exe = crate::get_executable_path();
            let root = exe
                .rfind("/Contents/MacOS/")
                .map(|i| &exe[..i])
                .unwrap_or("/");
            cf::create_cf_string_from_str(root)
        }
        "bundleIdentifier" => {
            let root = main_bundle_root();
            let info = std::fs::read_to_string(root.join("Contents/Info.plist")).unwrap_or_default();
            let id = info_plist_string(&info, "CFBundleIdentifier")
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "dev.macrun.app".to_string());
            cf::create_cf_string_from_str(&id)
        }
        "infoDictionary" => {
            let url = cf::cf_bundle_copy_bundle_url(self_obj);
            let dict = cf::cf_bundle_copy_info_dictionary_in_directory(url);
            if dict.is_null() {
                cf::cf_dictionary_create(
                    core::ptr::null(),
                    core::ptr::null(),
                    core::ptr::null(),
                    0,
                    core::ptr::null(),
                    core::ptr::null(),
                )
            } else {
                dict
            }
        }
        "objectForInfoDictionaryKey:" => {
            let url = cf::cf_bundle_copy_bundle_url(self_obj);
            let dict = cf::cf_bundle_copy_info_dictionary_in_directory(url);
            if !dict.is_null() {
                let v = cf::cf_dictionary_get_value(dict, a1);
                if !v.is_null() {
                    return v as *mut c_void;
                }
            }
            cf::cf_bundle_get_value_for_info_key(self_obj, a1) as *mut c_void
        }
        "executablePath" => cf::create_cf_string_from_str(&crate::get_executable_path()),
        "resourcePath" => {
            let exe = crate::get_executable_path();
            let root = exe
                .rfind("/Contents/MacOS/")
                .map(|i| &exe[..i])
                .unwrap_or("/");
            cf::create_cf_string_from_str(&format!("{root}/Contents/Resources"))
        }
        "bundleURL" => cf::cf_bundle_copy_bundle_url(self_obj),
        "executableURL" => cf::cf_bundle_copy_executable_url(self_obj),
        "resourceURL" => cf::cf_bundle_copy_resources_url(self_obj),
        "path" => cf::cf_url_copy_file_system_path(self_obj, 0),
        "absoluteString" => cf::cf_url_get_string(self_obj),
        "fileSystemRepresentation" => {
            let s = cf::cf_url_copy_file_system_path(self_obj, 0);
            cf::cf_string_get_cstring_ptr(s, 0x0800_0100) as *mut c_void
        }
        "UTF8String" => cf::cf_string_get_cstring_ptr(self_obj, 0x0800_0100) as *mut c_void,
        "length" => {
            if cf::cf_get_type_id(self_obj) == cf::cf_data_get_type_id() {
                cf::cf_data_get_length(self_obj) as usize as *mut c_void
            } else {
                cf::cf_string_get_length(self_obj) as usize as *mut c_void
            }
        }
        "bytes" => cf::cf_data_get_byte_ptr(self_obj) as *mut c_void,
        "dataWithBytes:length:" | "initWithBytes:length:" => {
            cf::cf_data_create(core::ptr::null(), a1 as *const u8, a2 as isize)
        }
        "countByEnumeratingWithState:objects:count:" => {
            // NSFastEnumerationState: { state: usize, itemsPtr: *const *const c_void, mutationsPtr: *const usize, extra: [usize; 5] }
            #[repr(C)]
            struct FastEnumState {
                state: usize,
                items_ptr: *const *const c_void,
                mutations_ptr: *const usize,
                extra: [usize; 5],
            }
            static MUTATION_SENTINEL: usize = 1;
            if a1.is_null() {
                return core::ptr::null_mut();
            }
            let st = unsafe { &mut *(a1 as *mut FastEnumState) };
            let set_items: Option<Vec<usize>> = MUTABLE_SETS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).cloned())
                .or_else(|| {
                    ENUMERATORS
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&(self_obj as usize)).map(|(v, _)| v.clone()))
                })
                .or_else(|| {
                    if !self_obj.is_null()
                        && cf::cf_get_type_id(self_obj) == cf::cf_dictionary_get_type_id()
                    {
                        let n = cf::cf_dictionary_get_count(self_obj).max(0) as usize;
                        if n == 0 {
                            return Some(Vec::new());
                        }
                        let mut keys = vec![core::ptr::null::<c_void>(); n];
                        cf::cf_dictionary_get_keys_and_values(
                            self_obj,
                            keys.as_mut_ptr(),
                            core::ptr::null_mut(),
                        );
                        Some(keys.into_iter().map(|p| p as usize).collect())
                    } else {
                        None
                    }
                });
            let total = if let Some(ref items) = set_items {
                items.len()
            } else {
                cf::cf_array_get_count(self_obj).max(0) as usize
            };
            if st.state >= total || total == 0 {
                return core::ptr::null_mut();
            }
            let buf = a2 as *mut *const c_void;
            let cap = a3;
            if buf.is_null() || cap == 0 {
                return core::ptr::null_mut();
            }
            let take = (total - st.state).min(cap);
            for i in 0..take {
                let item = if let Some(ref items) = set_items {
                    items[st.state + i] as *const c_void
                } else {
                    cf::cf_array_get_value_at_index(self_obj, (st.state + i) as isize)
                };
                unsafe { *buf.add(i) = item };
            }
            st.items_ptr = buf;
            st.mutations_ptr = &raw const MUTATION_SENTINEL;
            st.state += take;
            take as *mut c_void
        }
        "count" => {
            let set_len = MUTABLE_SETS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).map(|v| v.len()));
            let idx_len = if set_len.is_none() {
                INDEX_SETS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).map(|v| v.len()))
            } else {
                None
            };
            set_len
                .or(idx_len)
                .unwrap_or_else(|| {
                    if !self_obj.is_null()
                        && cf::cf_get_type_id(self_obj) == cf::cf_dictionary_get_type_id()
                    {
                        cf::cf_dictionary_get_count(self_obj).max(0) as usize
                    } else {
                        cf::cf_array_get_count(self_obj).max(0) as usize
                    }
                }) as *mut c_void
        }
        "indexOfObjectWithOptions:passingTest:" => {
            const NS_NOT_FOUND: usize = 0x7fff_ffff_ffff_ffff;
            #[repr(C)]
            struct ObjcBlockLiteral {
                _isa: *const c_void,
                _flags: i32,
                _reserved: i32,
                invoke: usize,
            }
            let block_ptr = a2;
            if !is_valid_ptr(block_ptr) {
                return NS_NOT_FOUND as *mut c_void;
            }
            let invoke = unsafe { (*(block_ptr as *const ObjcBlockLiteral)).invoke };
            if invoke == 0 {
                return NS_NOT_FOUND as *mut c_void;
            }
            let count = cf::cf_array_get_count(self_obj).max(0) as usize;
            if count == 0 {
                return NS_NOT_FOUND as *mut c_void;
            }
            let predicate: extern "C" fn(*mut c_void, *const c_void, usize, *mut u8) -> u8 =
                unsafe { core::mem::transmute(invoke) };
            let reverse = ((a1 as usize) & 2) != 0;
            let mut stop: u8 = 0;
            if reverse {
                for idx in (0..count).rev() {
                    let elem = cf::cf_array_get_value_at_index(self_obj, idx as isize);
                    if predicate(block_ptr as *mut c_void, elem, idx, &mut stop) != 0 {
                        return idx as *mut c_void;
                    }
                    if stop != 0 {
                        break;
                    }
                }
            } else {
                for idx in 0..count {
                    let elem = cf::cf_array_get_value_at_index(self_obj, idx as isize);
                    if predicate(block_ptr as *mut c_void, elem, idx, &mut stop) != 0 {
                        return idx as *mut c_void;
                    }
                    if stop != 0 {
                        break;
                    }
                }
            }
            NS_NOT_FOUND as *mut c_void
        }
        "set" | "setWithCapacity:" => {
            if sname == "set" {
                if let Some([r, g, b, a]) = read_ns_color_rgba(self_obj) {
                    let ctx = current_cg_context();
                    if !ctx.is_null() {
                        darwin_gui::coregraphics::cg_context_set_rgb_fill_color(ctx, r, g, b, a);
                        darwin_gui::coregraphics::cg_context_set_rgb_stroke_color(ctx, r, g, b, a);
                    }
                    return core::ptr::null_mut();
                }
            }
            let obj = objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void);
            if !obj.is_null() {
                MUTABLE_SETS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(obj as usize, Vec::new());
            }
            obj
        }
        "array" | "arrayWithCapacity:" => {
            if sname == "array" && !self_obj.is_null() && !is_objc_class(self_obj) {
                if let Some(items) = MUTABLE_SETS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)))
                {
                    let ptrs: Vec<*const c_void> =
                        items.iter().map(|&p| p as *const c_void).collect();
                    return cf::cf_array_create(
                        core::ptr::null(),
                        ptrs.as_ptr(),
                        ptrs.len() as isize,
                        core::ptr::null(),
                    );
                }
            }
            cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null())
        }
        "dictionary" | "dictionaryWithCapacity:" => cf::cf_dictionary_create_mutable(
            core::ptr::null(),
            0,
            core::ptr::null(),
            core::ptr::null(),
        ),
        "addObject:" => {
            let handled_set = {
                let mut g = MUTABLE_SETS.lock().unwrap();
                let map = g.get_or_insert_with(HashMap::new);
                if let Some(items) = map.get_mut(&(self_obj as usize)) {
                    let item = a1 as usize;
                    if item != 0 && !items.contains(&item) {
                        items.push(item);
                    }
                    true
                } else {
                    false
                }
            };
            if !handled_set {
                cf::cf_array_append_value(self_obj, a1 as *const c_void);
            }
            core::ptr::null_mut()
        }
        "removeObject:" | "removeObjectIdenticalTo:" => {
            if let Some(items) = MUTABLE_SETS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.get_mut(&(self_obj as usize)))
            {
                items.retain(|&x| x != a1 as usize);
                return core::ptr::null_mut();
            }
            let identical = sname == "removeObjectIdenticalTo:";
            let mut i = cf::cf_array_get_count(self_obj).max(0) as isize - 1;
            while i >= 0 {
                let v = cf::cf_array_get_value_at_index(self_obj, i);
                if v == a1 as *const c_void || (!identical && !v.is_null() && !a1.is_null() && cf::cf_equal(v, a1) != 0) {
                    cf::cf_array_remove_value_at_index(self_obj, i);
                }
                i -= 1;
            }
            core::ptr::null_mut()
        }
        // NSMutableArray mutators (QLab GroupCue/CueList storage).
        "insertObject:atIndex:" => {
            let n = cf::cf_array_get_count(self_obj).max(0) as usize;
            let idx = a2.min(n);
            cf::cf_array_insert_value_at_index(self_obj, idx as isize, a1 as *const c_void);
            core::ptr::null_mut()
        }
        "removeObjectAtIndex:" => {
            cf::cf_array_remove_value_at_index(self_obj, a1 as isize);
            core::ptr::null_mut()
        }
        "removeLastObject" => {
            let n = cf::cf_array_get_count(self_obj);
            if n > 0 {
                cf::cf_array_remove_value_at_index(self_obj, n - 1);
            }
            core::ptr::null_mut()
        }
        "replaceObjectAtIndex:withObject:" | "setObject:atIndexedSubscript:" => {
            let (idx, obj) = if sname == "setObject:atIndexedSubscript:" {
                (a2 as isize, a1 as *const c_void)
            } else {
                (a1 as isize, a2 as *const c_void)
            };
            let n = cf::cf_array_get_count(self_obj);
            if idx >= 0 && idx < n {
                let p = obj;
                cf::cf_array_replace_values(
                    self_obj,
                    cf::CfRange { location: idx, length: 1 },
                    &raw const p,
                    1,
                );
            } else if idx == n {
                cf::cf_array_append_value(self_obj, obj);
            }
            core::ptr::null_mut()
        }
        "exchangeObjectAtIndex:withObjectAtIndex:" => {
            cf::cf_array_exchange_values_at_indices(self_obj, a1 as isize, a2 as isize);
            core::ptr::null_mut()
        }
        "addObjectsFromArray:" => {
            if !a1.is_null() {
                let n = cf::cf_array_get_count(a1 as *const c_void);
                for i in 0..n {
                    let v = cf::cf_array_get_value_at_index(a1 as *const c_void, i);
                    msg_send1(self_obj, sel_register_name(c"addObject:".as_ptr()), v as *mut c_void);
                }
            }
            core::ptr::null_mut()
        }
        "removeObjectsInArray:" => {
            if !a1.is_null() {
                let n = cf::cf_array_get_count(a1 as *const c_void);
                for i in 0..n {
                    let v = cf::cf_array_get_value_at_index(a1 as *const c_void, i);
                    msg_send1(self_obj, sel_register_name(c"removeObject:".as_ptr()), v as *mut c_void);
                }
            }
            core::ptr::null_mut()
        }
        "indexOfObject:" | "indexOfObjectIdenticalTo:" => {
            const NS_NOT_FOUND: usize = 0x7fff_ffff_ffff_ffff;
            let identical = sname == "indexOfObjectIdenticalTo:";
            let n = cf::cf_array_get_count(self_obj).max(0) as isize;
            for i in 0..n {
                let v = cf::cf_array_get_value_at_index(self_obj, i);
                if v == a1 as *const c_void || (!identical && !v.is_null() && !a1.is_null() && cf::cf_equal(v, a1) != 0) {
                    return i as usize as *mut c_void;
                }
            }
            NS_NOT_FOUND as *mut c_void
        }
        "containsObject:" => {
            if let Some(items) = MUTABLE_SETS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
            {
                let has = items.contains(&(a1 as usize));
                return (if has { 1usize } else { 0usize }) as *mut c_void;
            }
            let cnt = cf::cf_array_get_count(self_obj).max(0) as isize;
            for i in 0..cnt {
                if cf::cf_array_get_value_at_index(self_obj, i) == a1 as *const c_void {
                    return 1usize as *mut c_void;
                }
            }
            core::ptr::null_mut()
        }
        "objectAtIndex:" | "objectAtIndexedSubscript:" => {
            cf::cf_array_get_value_at_index(self_obj, a1 as isize) as *mut c_void
        }
        "firstObject" => cf::cf_array_get_value_at_index(self_obj, 0) as *mut c_void,
        "lastObject" => {
            let n = cf::cf_array_get_count(self_obj);
            if n > 0 {
                cf::cf_array_get_value_at_index(self_obj, n - 1) as *mut c_void
            } else {
                core::ptr::null_mut()
            }
        }
        "hasPrefix:" => {
            let ok = match (cf::read_cf_string(self_obj), cf::read_cf_string(a1)) {
                (Some(s), Some(p)) => !p.is_empty() && s.starts_with(&p),
                _ => false,
            };
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "hasSuffix:" => {
            let ok = match (cf::read_cf_string(self_obj), cf::read_cf_string(a1)) {
                (Some(s), Some(p)) => !p.is_empty() && s.ends_with(&p),
                _ => false,
            };
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "componentsJoinedByString:" => {
            let sep = cf::read_cf_string(a1).unwrap_or_default();
            let n = cf::cf_array_get_count(self_obj).max(0) as isize;
            let mut joined = String::new();
            for i in 0..n {
                let item = cf::cf_array_get_value_at_index(self_obj, i);
                if let Some(s) = cf::read_cf_string(item) {
                    if !joined.is_empty() {
                        joined.push_str(&sep);
                    }
                    joined.push_str(&s);
                }
            }
            cf::create_cf_string_from_str(&joined)
        }
        "componentsSeparatedByString:" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            let sep = cf::read_cf_string(a1).unwrap_or_default();
            let parts: Vec<*const c_void> = if sep.is_empty() {
                vec![cf::create_cf_string_from_str(&s) as *const c_void]
            } else {
                s.split(&sep)
                    .map(|p| cf::create_cf_string_from_str(p) as *const c_void)
                    .collect()
            };
            cf::cf_array_create(
                core::ptr::null(),
                parts.as_ptr(),
                parts.len() as isize,
                core::ptr::null(),
            )
        }
        "setWithObjects:" => {
            let sw: [usize; 4] = unsafe { core::mem::transmute(stack_rect) };
            let raw = [a1 as usize, a2, a3, a4, sw[0], sw[1], sw[2], sw[3]];
            let mut items = Vec::new();
            for p in raw {
                if p == 0 {
                    break;
                }
                if !items.contains(&p) {
                    items.push(p);
                }
            }
            let obj = objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void);
            MUTABLE_SETS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(obj as usize, items);
            obj
        }
        "weakObjectsHashTable" | "hashTableWithOptions:" => {
            let obj = objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void);
            MUTABLE_SETS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(obj as usize, Vec::new());
            obj
        }
        "initWithOptions:capacity:" => {
            if !self_obj.is_null() {
                MUTABLE_SETS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, Vec::new());
            }
            self_obj
        }
        "indexSet" | "mutableIndexSet" => {
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            INDEX_SETS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(obj as usize, Vec::new());
            obj
        }
        "indexSetWithIndex:" | "initWithIndex:" => {
            let obj = if sname == "initWithIndex:" && !self_obj.is_null() {
                self_obj
            } else {
                objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void)
            };
            INDEX_SETS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(obj as usize, vec![a1 as usize]);
            obj
        }
        "indexSetWithIndexesInRange:" | "initWithIndexesInRange:" => {
            let obj = if sname == "initWithIndexesInRange:" && !self_obj.is_null() {
                self_obj
            } else {
                objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void)
            };
            let loc = a1 as usize;
            let len = a2.min(4096);
            let vals: Vec<usize> = (loc..loc.saturating_add(len)).collect();
            INDEX_SETS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(obj as usize, vals);
            obj
        }
        "firstIndex" => {
            const NS_NOT_FOUND: usize = 0x7fff_ffff_ffff_ffff;
            INDEX_SETS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .and_then(|v| v.first().copied())
                .unwrap_or(NS_NOT_FOUND) as *mut c_void
        }
        "lastIndex" => {
            const NS_NOT_FOUND: usize = 0x7fff_ffff_ffff_ffff;
            INDEX_SETS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .and_then(|v| v.last().copied())
                .unwrap_or(NS_NOT_FOUND) as *mut c_void
        }
        "containsIndex:" => {
            let has = INDEX_SETS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .is_some_and(|v| v.contains(&(a1 as usize)));
            (if has { 1usize } else { 0usize }) as *mut c_void
        }
        "addIndex:" => {
            if let Some(v) = INDEX_SETS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.get_mut(&(self_obj as usize)))
            {
                let idx = a1 as usize;
                if let Err(pos) = v.binary_search(&idx) {
                    v.insert(pos, idx);
                }
            }
            core::ptr::null_mut()
        }
        "removeIndex:" => {
            if let Some(v) = INDEX_SETS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.get_mut(&(self_obj as usize)))
            {
                if let Ok(pos) = v.binary_search(&(a1 as usize)) {
                    v.remove(pos);
                }
            }
            core::ptr::null_mut()
        }
        "removeAllIndexes" => {
            if let Some(v) = INDEX_SETS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.get_mut(&(self_obj as usize)))
            {
                v.clear();
            }
            core::ptr::null_mut()
        }
        "enumerateIndexesUsingBlock:" => {
            let block = a1 as usize;
            if is_valid_ptr(block) {
                let invoke = unsafe { *((block + 16) as *const usize) };
                if invoke != 0 {
                    let vals = INDEX_SETS
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&(self_obj as usize)).cloned())
                        .unwrap_or_default();
                    let f: extern "C" fn(*mut c_void, usize, *mut u8) =
                        unsafe { core::mem::transmute(invoke) };
                    let mut stop: u8 = 0;
                    for idx in vals {
                        f(block as *mut c_void, idx, &raw mut stop);
                        if stop != 0 {
                            break;
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "orderedSet" | "orderedSetWithCapacity:" => {
            let obj = objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void);
            MUTABLE_SETS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(obj as usize, Vec::new());
            obj
        }
        "orderedSetWithArray:" | "orderedSetWithSet:" | "orderedSetWithObject:" => {
            let mut items: Vec<usize> = Vec::new();
            if sname == "orderedSetWithObject:" {
                if !a1.is_null() {
                    items.push(a1 as usize);
                }
            } else if !a1.is_null() {
                if let Some(existing) = MUTABLE_SETS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(a1 as usize)).cloned())
                {
                    items = existing;
                } else if cf::cf_get_type_id(a1) == cf::cf_array_get_type_id() {
                    let n = cf::cf_array_get_count(a1).max(0);
                    for i in 0..n {
                        let v = cf::cf_array_get_value_at_index(a1, i) as usize;
                        if !items.contains(&v) {
                            items.push(v);
                        }
                    }
                }
            }
            let obj = objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void);
            MUTABLE_SETS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(obj as usize, items);
            obj
        }
        "indexesOfObjectsPassingTest:" | "indexesOfObjectsWithOptions:passingTest:" => {
            let block = if sname == "indexesOfObjectsPassingTest:" {
                a1 as usize
            } else {
                a2
            };
            let mut matched: Vec<usize> = Vec::new();
            if !self_obj.is_null() && is_valid_ptr(block) {
                let invoke = unsafe { *((block + 16) as *const usize) };
                if invoke != 0 {
                    let mut items: Vec<*mut c_void> = Vec::new();
                    if cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                        let n = cf::cf_array_get_count(self_obj).max(0);
                        for i in 0..n {
                            items.push(cf::cf_array_get_value_at_index(self_obj, i) as *mut c_void);
                        }
                    } else if is_valid_ptr(self_obj as usize)
                        && unsafe { *(self_obj as *const usize) } == (&raw const OBJC_CLASS_NSCONSTANTARRAY) as usize
                    {
                        let count = unsafe { *((self_obj as usize + 8) as *const usize) }.min(4096);
                        let ptrs = unsafe { *((self_obj as usize + 16) as *const *const *mut c_void) };
                        if !ptrs.is_null() {
                            for i in 0..count {
                                items.push(unsafe { *ptrs.add(i) });
                            }
                        }
                    }
                    let f: extern "C" fn(*mut c_void, *mut c_void, usize, *mut u8) -> u8 =
                        unsafe { core::mem::transmute(invoke) };
                    let mut stop: u8 = 0;
                    for (idx, item) in items.into_iter().enumerate() {
                        if f(block as *mut c_void, item, idx, &raw mut stop) != 0 {
                            matched.push(idx);
                        }
                        if stop != 0 {
                            break;
                        }
                    }
                }
            }
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            INDEX_SETS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(obj as usize, matched);
            obj
        }
        "indexOfObjectPassingTest:" => {
            let block = a1 as usize;
            if !self_obj.is_null() && is_valid_ptr(block) {
                let invoke = unsafe { *((block + 16) as *const usize) };
                if invoke != 0 {
                    let mut items: Vec<*mut c_void> = Vec::new();
                    if cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                        let n = cf::cf_array_get_count(self_obj).max(0);
                        for i in 0..n {
                            items.push(cf::cf_array_get_value_at_index(self_obj, i) as *mut c_void);
                        }
                    } else if is_valid_ptr(self_obj as usize)
                        && unsafe { *(self_obj as *const usize) } == (&raw const OBJC_CLASS_NSCONSTANTARRAY) as usize
                    {
                        let count = unsafe { *((self_obj as usize + 8) as *const usize) }.min(4096);
                        let ptrs = unsafe { *((self_obj as usize + 16) as *const *const *mut c_void) };
                        if !ptrs.is_null() {
                            for i in 0..count {
                                items.push(unsafe { *ptrs.add(i) });
                            }
                        }
                    }
                    let f: extern "C" fn(*mut c_void, *mut c_void, usize, *mut u8) -> u8 =
                        unsafe { core::mem::transmute(invoke) };
                    let mut stop: u8 = 0;
                    for (idx, item) in items.into_iter().enumerate() {
                        if f(block as *mut c_void, item, idx, &raw mut stop) != 0 {
                            return idx as *mut c_void;
                        }
                        if stop != 0 {
                            break;
                        }
                    }
                }
            }
            usize::MAX as *mut c_void
        }
        "enumerateObjectsUsingBlock:" | "enumerateObjectsWithOptions:usingBlock:" => {
            let block = if sname == "enumerateObjectsUsingBlock:" {
                a1 as usize
            } else {
                a2
            };
            if !self_obj.is_null() && is_valid_ptr(block) {
                let invoke = unsafe { *((block + 16) as *const usize) };
                if invoke != 0 {
                    let mut items: Vec<*mut c_void> = Vec::new();
                    let set_items = MUTABLE_SETS
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&(self_obj as usize)).cloned());
                    if let Some(s) = set_items {
                        items = s.into_iter().map(|p| p as *mut c_void).collect();
                    } else if cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                        let n = cf::cf_array_get_count(self_obj).max(0);
                        for i in 0..n {
                            items.push(cf::cf_array_get_value_at_index(self_obj, i) as *mut c_void);
                        }
                    }
                    let f: extern "C" fn(*mut c_void, *mut c_void, usize, *mut u8) =
                        unsafe { core::mem::transmute(invoke) };
                    let mut stop: u8 = 0;
                    for (idx, item) in items.into_iter().enumerate() {
                        f(block as *mut c_void, item, idx, &raw mut stop);
                        if stop != 0 {
                            break;
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "addObserver:forKeyPath:options:context:" => {
            if !self_obj.is_null() && !a1.is_null() {
                if let Some(kp) = cf::read_cf_string(a2 as *mut c_void) {
                    let entry = KvoObserver {
                        observer: a1 as usize,
                        key_path: kp.clone(),
                        context: a4,
                    };
                    KVO_OBSERVERS
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .entry(self_obj as usize)
                        .or_default()
                        .push(entry.clone());
                    // NSKeyValueObservingOptionInitial == 0x4
                    if (a3 & 0x4) != 0 {
                        dispatch_kvo_notify(self_obj, &kp, &[entry]);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "removeObserver:forKeyPath:" | "removeObserver:forKeyPath:context:" => {
            let check_ctx = sname == "removeObserver:forKeyPath:context:";
            let kp = cf::read_cf_string(a2 as *mut c_void).unwrap_or_default();
            if let Some(list) = KVO_OBSERVERS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.get_mut(&(self_obj as usize)))
            {
                list.retain(|o| {
                    !(o.observer == a1 as usize
                        && (kp.is_empty() || o.key_path == kp)
                        && (!check_ctx || o.context == a3))
                });
            }
            core::ptr::null_mut()
        }
        "willChangeValueForKey:" => core::ptr::null_mut(),
        "didChangeValueForKey:" => {
            if !self_obj.is_null() {
                if let Some(kp) = cf::read_cf_string(a1) {
                    let matching: Vec<KvoObserver> = KVO_OBSERVERS
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&(self_obj as usize)))
                        .map(|list| {
                            list.iter()
                                .filter(|o| o.key_path == kp)
                                .cloned()
                                .collect()
                        })
                        .unwrap_or_default();
                    if !matching.is_empty() {
                        dispatch_kvo_notify(self_obj, &kp, &matching);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "valueForKeyPath:" => {
            let kp = cf::read_cf_string(a1).unwrap_or_default();
            let mut cur = self_obj;
            for part in kp.split('.') {
                if cur.is_null() || part.is_empty() {
                    return core::ptr::null_mut();
                }
                if let Ok(cs) = CString::new(part) {
                    let gsel = sel_register_name(cs.as_ptr());
                    let imp = resolve_macho_imp(cur, gsel);
                    if imp != 0 {
                        let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
                            unsafe { core::mem::transmute(imp) };
                        cur = f(cur, gsel);
                        continue;
                    }
                }
                if cf::cf_get_type_id(cur) == cf::cf_dictionary_get_type_id() {
                    cur = cf::cf_dictionary_get_value(cur, cf::create_cf_string_from_str(part)) as *mut c_void;
                } else {
                    return core::ptr::null_mut();
                }
            }
            cur
        }
        "setValue:forKey:" => {
            if !self_obj.is_null() {
                if let Some(k) = cf::read_cf_string(a2 as *mut c_void) {
                    if cf::cf_get_type_id(self_obj) == cf::cf_dictionary_get_type_id() {
                        if a1.is_null() {
                            cf::cf_dictionary_remove_value(self_obj, a2 as *const c_void);
                        } else {
                            cf::cf_dictionary_set_value(self_obj, a2 as *const c_void, a1 as *const c_void);
                        }
                        return core::ptr::null_mut();
                    }
                    let mut chars = k.chars();
                    if let Some(first) = chars.next() {
                        let setter = format!("set{}{}:", first.to_uppercase(), chars.as_str());
                        if let Ok(cs) = CString::new(setter) {
                            let ssel = sel_register_name(cs.as_ptr());
                            if resolve_macho_imp(self_obj, ssel) != 0 {
                                let _ = msg_send1(self_obj, ssel, a1);
                            }
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "setValue:forKeyPath:" => {
            if !self_obj.is_null() {
                if let Some(kp) = cf::read_cf_string(a2 as *mut c_void) {
                    if let Some((prefix, last)) = kp.rsplit_once('.') {
                        let vkp_sel = sel_register_name(c"valueForKeyPath:".as_ptr());
                        let target = msg_send1(self_obj, vkp_sel, cf::create_cf_string_from_str(prefix));
                        if !target.is_null() {
                            let svk_sel = sel_register_name(c"setValue:forKey:".as_ptr());
                            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) =
                                unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                            f(target, svk_sel, a1, cf::create_cf_string_from_str(last));
                        }
                    } else {
                        let svk_sel = sel_register_name(c"setValue:forKey:".as_ptr());
                        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) =
                            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                        f(self_obj, svk_sel, a1, a2 as *mut c_void);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "predicateWithBlock:" => {
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            if !a1.is_null() {
                PREDICATE_BLOCKS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(obj as usize, a1 as usize);
            }
            obj
        }
        "evaluateWithObject:" => {
            let blk = PREDICATE_BLOCKS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                .unwrap_or(0);
            if blk != 0 && is_valid_ptr(blk) {
                let inv = unsafe { *((blk + 16) as *const usize) };
                if inv != 0 {
                    let f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> u8 =
                        unsafe { core::mem::transmute(inv) };
                    return (f(blk as *mut c_void, a1, core::ptr::null_mut()) as usize) as *mut c_void;
                }
            }
            core::ptr::null_mut()
        }
        "filteredArrayUsingPredicate:" => {
            let out = cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null());
            if !self_obj.is_null() && !a1.is_null() && cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                let n = cf::cf_array_get_count(self_obj).max(0);
                let eval_sel = sel_register_name(c"evaluateWithObject:".as_ptr());
                for i in 0..n {
                    let v = cf::cf_array_get_value_at_index(self_obj, i) as *mut c_void;
                    if (msg_send1(a1, eval_sel, v) as usize & 0xff) != 0 {
                        cf::cf_array_append_value(out, v as *const c_void);
                    }
                }
            }
            out
        }
        "sortUsingComparator:" => {
            let blk = a1 as usize;
            if !self_obj.is_null() && is_valid_ptr(blk) && cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                let inv = unsafe { *((blk + 16) as *const usize) };
                if inv != 0 {
                    let n = cf::cf_array_get_count(self_obj).max(0);
                    if n > 1 {
                        let mut items: Vec<*const c_void> = (0..n)
                            .map(|i| cf::cf_array_get_value_at_index(self_obj, i))
                            .collect();
                        let f: extern "C" fn(*mut c_void, *const c_void, *const c_void) -> isize =
                            unsafe { core::mem::transmute(inv) };
                        items.sort_by(|&x, &y| {
                            let ord = f(blk as *mut c_void, x, y);
                            if ord < 0 { std::cmp::Ordering::Less }
                            else if ord > 0 { std::cmp::Ordering::Greater }
                            else { std::cmp::Ordering::Equal }
                        });
                        cf::cf_array_remove_all_values(self_obj);
                        for v in items {
                            cf::cf_array_append_value(self_obj, v);
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "conformsToProtocol:" => {
            // Check ObjC protocol struct { isa, const char *name, ... }
            let ok = if is_valid_ptr(a1 as usize) {
                let name_ptr = unsafe { *((a1 as usize + 8) as *const *const c_char) };
                if is_valid_ptr(name_ptr as usize) {
                    let pname = unsafe { CStr::from_ptr(name_ptr) }.to_str().unwrap_or("");
                    matches!(pname, "NSCoding" | "NSSecureCoding" | "NSCopying" | "NSMutableCopying" | "NSObject")
                } else {
                    false
                }
            } else {
                false
            };
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "methodForSelector:" => {
            if !self_obj.is_null() && !a1.is_null() {
                let imp = resolve_macho_imp(self_obj, a1 as *const c_char);
                if imp != 0 {
                    return imp as *mut c_void;
                }
            }
            core::ptr::null_mut()
        }
        // --- Tier 2: NSUndoManager, NSDateFormatter, NSBundle ---
        "beginUndoGrouping" => {
            let mut g = UNDO_MANAGERS.lock().unwrap();
            let st = g.get_or_insert_with(HashMap::new).entry(self_obj as usize).or_default();
            st.grouping_level += 1;
            core::ptr::null_mut()
        }
        "endUndoGrouping" => {
            if let Some(st) = UNDO_MANAGERS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&(self_obj as usize))) {
                st.grouping_level = st.grouping_level.saturating_sub(1);
            }
            core::ptr::null_mut()
        }
        "groupingLevel" => UNDO_MANAGERS
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(self_obj as usize)).map(|st| st.grouping_level))
            .unwrap_or(0) as *mut c_void,
        "setGroupsByEvent:" => {
            let mut g = UNDO_MANAGERS.lock().unwrap();
            let st = g.get_or_insert_with(HashMap::new).entry(self_obj as usize).or_default();
            st.groups_by_event = (a1 as usize & 0xff) != 0;
            core::ptr::null_mut()
        }
        "groupsByEvent" => {
            let b = UNDO_MANAGERS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).map(|st| st.groups_by_event))
                .unwrap_or(true);
            (if b { 1usize } else { 0usize }) as *mut c_void
        }
        "setActionName:" => {
            let name = cf::read_cf_string(a1).unwrap_or_default();
            let mut g = UNDO_MANAGERS.lock().unwrap();
            let st = g.get_or_insert_with(HashMap::new).entry(self_obj as usize).or_default();
            st.pending_name = name.clone();
            if let Some(last) = st.undo_stack.last_mut() {
                last.name = name;
            }
            core::ptr::null_mut()
        }
        "undoActionName" => {
            let name = UNDO_MANAGERS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).and_then(|st| st.undo_stack.last().map(|a| a.name.clone())))
                .unwrap_or_default();
            cf::create_cf_string_from_str(&name)
        }
        "registerUndoWithTarget:selector:object:" => {
            let mut g = UNDO_MANAGERS.lock().unwrap();
            let st = g.get_or_insert_with(HashMap::new).entry(self_obj as usize).or_default();
            let name = st.pending_name.clone();
            st.undo_stack.push(UndoAction {
                target: a1 as usize,
                selector: a2,
                arg: a3,
                name,
            });
            st.redo_stack.clear();
            core::ptr::null_mut()
        }
        "canUndo" => {
            let ok = UNDO_MANAGERS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).map(|st| !st.undo_stack.is_empty()))
                .unwrap_or(false);
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "canRedo" => {
            let ok = UNDO_MANAGERS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).map(|st| !st.redo_stack.is_empty()))
                .unwrap_or(false);
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "undo" => {
            let act = UNDO_MANAGERS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.get_mut(&(self_obj as usize)).and_then(|st| st.undo_stack.pop()));
            if let Some(act) = act {
                if act.target != 0 && act.selector != 0 {
                    let _ = msg_send1(act.target as *mut c_void, act.selector as *const c_char, act.arg as *mut c_void);
                }
                if let Some(st) = UNDO_MANAGERS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&(self_obj as usize))) {
                    st.redo_stack.push(act);
                }
            }
            core::ptr::null_mut()
        }
        "redo" => {
            let act = UNDO_MANAGERS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.get_mut(&(self_obj as usize)).and_then(|st| st.redo_stack.pop()));
            if let Some(act) = act {
                if act.target != 0 && act.selector != 0 {
                    let _ = msg_send1(act.target as *mut c_void, act.selector as *const c_char, act.arg as *mut c_void);
                }
                if let Some(st) = UNDO_MANAGERS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&(self_obj as usize))) {
                    st.undo_stack.push(act);
                }
            }
            core::ptr::null_mut()
        }
        "removeAllActions" | "removeAllActionsWithTarget:" => {
            if let Some(st) = UNDO_MANAGERS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&(self_obj as usize))) {
                if sname == "removeAllActions" {
                    st.undo_stack.clear();
                    st.redo_stack.clear();
                } else {
                    st.undo_stack.retain(|a| a.target != a1 as usize);
                    st.redo_stack.retain(|a| a.target != a1 as usize);
                }
            }
            core::ptr::null_mut()
        }
        "stringFromDate:" => {
            let ts = ns_date_abs_time(a1 as usize).unwrap_or_else(current_cf_absolute_time);
            let unix = (ts + NSDATE_EPOCH_OFFSET) as i64;
            cf::create_cf_string_from_str(&format!("{unix}"))
        }
        "bundleWithIdentifier:" => (&raw const NSBUNDLE_MAIN_SINGLETON) as *mut c_void,
        // --- Tier 3: NSLayoutConstraint Auto Layout & CALayer / CATransaction ---
        "constraintWithItem:attribute:relatedBy:toItem:attribute:multiplier:constant:" => {
            let sw: [usize; 4] = unsafe { core::mem::transmute(stack_rect) };
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            let mult = if xmm0.is_finite() && xmm0 != 0.0 { xmm0 } else { 1.0 };
            let constant = if xmm1.is_finite() { xmm1 } else { 0.0 };
            crate::layout::insert_constraint(
                obj as usize,
                crate::layout::ConstraintSpec {
                    holder: 0,
                    first_item: a1 as usize,
                    first_attr: a2 as isize,
                    relation: a3 as isize,
                    second_item: a4,
                    second_attr: sw[0] as isize,
                    multiplier: mult,
                    constant,
                    priority: 1000.0,
                    active: false,
                },
            );
            LAYOUT_CONSTRAINTS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(
                    obj as usize,
                    LayoutConstraintSpec {
                        first_item: a1 as usize,
                        first_attr: a2 as isize,
                        relation: a3 as isize,
                        second_item: a4,
                        second_attr: sw[0] as isize,
                        multiplier: mult,
                        constant,
                        active: false,
                    },
                );
            obj
        }
        "activateConstraints:" | "deactivateConstraints:" => {
            let activate = sname == "activateConstraints:";
            if !a1.is_null() && cf::cf_get_type_id(a1) == cf::cf_array_get_type_id() {
                let n = cf::cf_array_get_count(a1).max(0);
                let mut ptrs = Vec::with_capacity(n as usize);
                {
                    let mut g = LAYOUT_CONSTRAINTS.lock().unwrap();
                    let map = g.get_or_insert_with(HashMap::new);
                    for i in 0..n {
                        let p = cf::cf_array_get_value_at_index(a1, i) as usize;
                        let _ = crate::layout::set_constraint_active(p, activate);
                        if let Some(c) = map.get_mut(&p) {
                            c.active = activate;
                            ptrs.push(p);
                        }
                    }
                }
                if activate && !ptrs.is_empty() {
                    let mut containers = HashSet::new();
                    for &p in &ptrs {
                        if let Some(cs) = crate::layout::get_constraint(p) {
                            if cs.holder != 0 {
                                containers.insert(cs.holder);
                            } else if let Some(sup) = VIEW_TO_SUPER
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|m| m.get(&cs.first_item).copied())
                            {
                                containers.insert(sup);
                            }
                        }
                    }
                    if containers.is_empty() {
                        apply_active_layout_constraints(&ptrs);
                    } else {
                        for c in containers {
                            solve_container_layout(c);
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "setActive:" => {
            let act = (a1 as usize & 0xff) != 0;
            let mut ran = false;
            let cspec = crate::layout::set_constraint_active(self_obj as usize, act);
            if let Some(c) = LAYOUT_CONSTRAINTS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&(self_obj as usize))) {
                c.active = act;
                ran = act;
            }
            if ran || (act && cspec.is_some()) {
                let container = cspec.and_then(|cs| {
                    if cs.holder != 0 {
                        Some(cs.holder)
                    } else {
                        VIEW_TO_SUPER
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|m| m.get(&cs.first_item).copied())
                    }
                });
                if let Some(c) = container {
                    solve_container_layout(c);
                } else {
                    apply_active_layout_constraints(&[self_obj as usize]);
                }
            }
            core::ptr::null_mut()
        }
        "setBackgroundColor:" | "setBorderColor:" => {
            let is_bg = sname == "setBackgroundColor:";
            let mut g = CA_LAYERS.lock().unwrap();
            let st = g.get_or_insert_with(HashMap::new).entry(self_obj as usize).or_default();
            if is_bg {
                st.bg_rgba = Some([0x28, 0x25, 0x25, 0xFF]);
            } else {
                st.border_rgba = Some([0x54, 0x50, 0x50, 0xFF]);
            }
            core::ptr::null_mut()
        }
        "setCornerRadius:" => {
            let mut g = CA_LAYERS.lock().unwrap();
            let st = g.get_or_insert_with(HashMap::new).entry(self_obj as usize).or_default();
            st.corner_radius = if xmm0.is_finite() { xmm0 } else { 0.0 };
            core::ptr::null_mut()
        }
        "setBorderWidth:" => {
            let mut g = CA_LAYERS.lock().unwrap();
            let st = g.get_or_insert_with(HashMap::new).entry(self_obj as usize).or_default();
            st.border_width = if xmm0.is_finite() { xmm0 } else { 0.0 };
            core::ptr::null_mut()
        }
        "setOpacity:" => {
            let mut g = CA_LAYERS.lock().unwrap();
            let st = g.get_or_insert_with(HashMap::new).entry(self_obj as usize).or_default();
            st.opacity = if xmm0.is_finite() { xmm0 } else { 1.0 };
            core::ptr::null_mut()
        }
        "addSublayer:" => {
            if !a1.is_null() {
                let mut g = CA_LAYERS.lock().unwrap();
                let st = g.get_or_insert_with(HashMap::new).entry(self_obj as usize).or_default();
                if !st.sublayers.contains(&(a1 as usize)) {
                    st.sublayers.push(a1 as usize);
                }
            }
            core::ptr::null_mut()
        }
        "begin" | "commit" | "setNeedsLayout" | "setNeedsLayout:" | "setNeedsUpdateConstraints:" => {
            core::ptr::null_mut()
        }
        "translatesAutoresizingMaskIntoConstraints" => {
            let v = crate::layout::get_view_layout_props(self_obj as usize).translates_autoresizing_mask;
            (if v { 1usize } else { 0usize }) as *mut c_void
        }
        "setTranslatesAutoresizingMaskIntoConstraints:" => {
            crate::layout::set_translates_autoresizing_mask(self_obj as usize, (a1 as usize & 0xff) != 0);
            core::ptr::null_mut()
        }
        "autoresizingMask" => {
            (crate::layout::get_view_layout_props(self_obj as usize).autoresizing_mask as usize) as *mut c_void
        }
        "setAutoresizingMask:" => {
            crate::layout::set_autoresizing_mask(self_obj as usize, a1 as u32);
            core::ptr::null_mut()
        }
        "autoresizesSubviews" => {
            let v = crate::layout::get_view_layout_props(self_obj as usize).autoresizes_subviews;
            (if v { 1usize } else { 0usize }) as *mut c_void
        }
        "setAutoresizesSubviews:" => {
            crate::layout::set_autoresizes_subviews(self_obj as usize, (a1 as usize & 0xff) != 0);
            core::ptr::null_mut()
        }
        "setConstant:" => {
            if let Some(c) = crate::layout::set_constraint_constant(self_obj as usize, xmm0) {
                if c.holder != 0 {
                    solve_container_layout(c.holder);
                }
            }
            core::ptr::null_mut()
        }
        "addConstraint:" => {
            if !a1.is_null() {
                crate::layout::attach_constraint_to_view(self_obj as usize, a1 as usize);
                solve_container_layout(self_obj as usize);
            }
            core::ptr::null_mut()
        }
        "addConstraints:" => {
            if !a1.is_null() && cf::cf_get_type_id(a1) == cf::cf_array_get_type_id() {
                let n = cf::cf_array_get_count(a1).max(0);
                for i in 0..n {
                    let p = cf::cf_array_get_value_at_index(a1, i) as usize;
                    if p != 0 {
                        crate::layout::attach_constraint_to_view(self_obj as usize, p);
                    }
                }
                solve_container_layout(self_obj as usize);
            }
            core::ptr::null_mut()
        }
        "removeConstraint:" => {
            if !a1.is_null() {
                crate::layout::detach_constraint_from_view(self_obj as usize, a1 as usize);
            }
            core::ptr::null_mut()
        }
        "removeConstraints:" => {
            if !a1.is_null() && cf::cf_get_type_id(a1) == cf::cf_array_get_type_id() {
                let n = cf::cf_array_get_count(a1).max(0);
                for i in 0..n {
                    let p = cf::cf_array_get_value_at_index(a1, i) as usize;
                    if p != 0 {
                        crate::layout::detach_constraint_from_view(self_obj as usize, p);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "constraints" => {
            let list = crate::layout::constraints_for_view(self_obj as usize);
            let ptrs: Vec<*const c_void> = list.into_iter().map(|p| p as *const c_void).collect();
            cf::cf_array_create(
                core::ptr::null(),
                ptrs.as_ptr(),
                ptrs.len() as isize,
                core::ptr::null(),
            )
        }
        "leadingAnchor" | "trailingAnchor" | "leftAnchor" | "rightAnchor"
        | "topAnchor" | "bottomAnchor" | "widthAnchor" | "heightAnchor"
        | "centerXAnchor" | "centerYAnchor" => {
            let attr = match sname {
                "leftAnchor" => crate::layout::ATTR_LEFT,
                "rightAnchor" => crate::layout::ATTR_RIGHT,
                "topAnchor" => crate::layout::ATTR_TOP,
                "bottomAnchor" => crate::layout::ATTR_BOTTOM,
                "leadingAnchor" => crate::layout::ATTR_LEADING,
                "trailingAnchor" => crate::layout::ATTR_TRAILING,
                "widthAnchor" => crate::layout::ATTR_WIDTH,
                "heightAnchor" => crate::layout::ATTR_HEIGHT,
                "centerXAnchor" => crate::layout::ATTR_CENTER_X,
                "centerYAnchor" => crate::layout::ATTR_CENTER_Y,
                _ => crate::layout::ATTR_NOT_AN_ATTRIBUTE,
            };
            let anchor = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            crate::layout::register_anchor(anchor as usize, self_obj as usize, attr);
            anchor
        }
        "constraintEqualToAnchor:"
        | "constraintEqualToAnchor:constant:"
        | "constraintEqualToAnchor:multiplier:"
        | "constraintEqualToAnchor:multiplier:constant:"
        | "constraintGreaterThanOrEqualToAnchor:"
        | "constraintGreaterThanOrEqualToAnchor:constant:"
        | "constraintLessThanOrEqualToAnchor:"
        | "constraintLessThanOrEqualToAnchor:constant:"
        | "constraintEqualToConstant:"
        | "constraintGreaterThanOrEqualToConstant:"
        | "constraintLessThanOrEqualToConstant:" => {
            let rel = if sname.contains("GreaterThanOrEqual") {
                crate::layout::REL_GREATER_THAN_OR_EQUAL
            } else if sname.contains("LessThanOrEqual") {
                crate::layout::REL_LESS_THAN_OR_EQUAL
            } else {
                crate::layout::REL_EQUAL
            };
            let a_self = crate::layout::get_anchor(self_obj as usize);
            let is_const_only = sname.ends_with("ToConstant:");
            let a_other = if is_const_only { None } else { crate::layout::get_anchor(a1 as usize) };
            let (mult, constant) = if is_const_only {
                (1.0, if xmm0.is_finite() { xmm0 } else { 0.0 })
            } else if sname.contains("multiplier:constant:") {
                (
                    if xmm0.is_finite() && xmm0 != 0.0 { xmm0 } else { 1.0 },
                    if xmm1.is_finite() { xmm1 } else { 0.0 },
                )
            } else if sname.contains("multiplier:") {
                (if xmm0.is_finite() && xmm0 != 0.0 { xmm0 } else { 1.0 }, 0.0)
            } else if sname.contains("constant:") {
                (1.0, if xmm0.is_finite() { xmm0 } else { 0.0 })
            } else {
                (1.0, 0.0)
            };
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            if let Some(first) = a_self {
                let second_item = a_other.map(|o| o.view).unwrap_or(0);
                let second_attr = a_other.map(|o| o.attr).unwrap_or(crate::layout::ATTR_NOT_AN_ATTRIBUTE);
                crate::layout::insert_constraint(
                    obj as usize,
                    crate::layout::ConstraintSpec {
                        holder: 0,
                        first_item: first.view,
                        first_attr: first.attr,
                        relation: rel,
                        second_item,
                        second_attr,
                        multiplier: mult,
                        constant,
                        priority: 1000.0,
                        active: false,
                    },
                );
                LAYOUT_CONSTRAINTS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(
                        obj as usize,
                        LayoutConstraintSpec {
                            first_item: first.view,
                            first_attr: first.attr,
                            relation: rel,
                            second_item,
                            second_attr,
                            multiplier: mult,
                            constant,
                            active: false,
                        },
                    );
            }
            obj
        }
        "isVertical" => {
            let v = NIB_VIEW_META
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .is_some_and(|m| m.is_vertical);
            (if v { 1usize } else { 0usize }) as *mut c_void
        }
        "adjustSubviews" => {
            let sz = WINDOW_FRAMES
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                .map(|r| r.size);
            if let Some(sz) = sz {
                let is_vert = NIB_VIEW_META
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)))
                    .is_some_and(|m| m.is_vertical);
                let children: Vec<usize> = VIEW_SUBVIEWS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).cloned())
                    .unwrap_or_default();
                let visible: Vec<usize> = {
                    let h = VIEW_HIDDEN.lock().unwrap();
                    children
                        .into_iter()
                        .filter(|c| !h.as_ref().and_then(|mp| mp.get(c).copied()).unwrap_or(false))
                        .collect()
                };
                if !visible.is_empty() && sz.width > 1.0 && sz.height > 1.0 {
                    let mut updates = Vec::new();
                    {
                        let mut g = WINDOW_FRAMES.lock().unwrap();
                        let map = g.get_or_insert_with(HashMap::new);
                        let n = visible.len();
                        let div = 1.0_f64;
                        if is_vert {
                            let avail = (sz.width - div * ((n.saturating_sub(1)) as f64)).max(1.0);
                            let total_cur: f64 = visible
                                .iter()
                                .map(|c| map.get(c).map(|r| r.size.width.max(1.0)).unwrap_or(avail / n as f64))
                                .sum();
                            let scale = if total_cur > 1.0 { avail / total_cur } else { 1.0 };
                            let mut cx = 0.0;
                            for (i, &ch) in visible.iter().enumerate() {
                                let old = map.get(&ch).copied().unwrap_or_default();
                                let cw = if i + 1 == n {
                                    (sz.width - cx).max(1.0)
                                } else {
                                    (old.size.width.max(1.0) * scale).max(1.0)
                                };
                                let nr = darwin_gui::coregraphics::CGRect {
                                    origin: darwin_gui::coregraphics::CGPoint { x: cx, y: 0.0 },
                                    size: darwin_gui::coregraphics::CGSize { width: cw, height: sz.height },
                                };
                                map.insert(ch, nr);
                                updates.push((ch, old.size, nr.size));
                                cx += cw + div;
                            }
                        } else {
                            let avail = (sz.height - div * ((n.saturating_sub(1)) as f64)).max(1.0);
                            let total_cur: f64 = visible
                                .iter()
                                .map(|c| map.get(c).map(|r| r.size.height.max(1.0)).unwrap_or(avail / n as f64))
                                .sum();
                            let scale = if total_cur > 1.0 { avail / total_cur } else { 1.0 };
                            let mut cy = 0.0;
                            for (i, &ch) in visible.iter().enumerate() {
                                let old = map.get(&ch).copied().unwrap_or_default();
                                let ch_h = if i + 1 == n {
                                    (sz.height - cy).max(1.0)
                                } else {
                                    (old.size.height.max(1.0) * scale).max(1.0)
                                };
                                let nr = darwin_gui::coregraphics::CGRect {
                                    origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: cy },
                                    size: darwin_gui::coregraphics::CGSize { width: sz.width, height: ch_h },
                                };
                                map.insert(ch, nr);
                                updates.push((ch, old.size, nr.size));
                                cy += ch_h + div;
                            }
                        }
                    }
                    for (ch, osz, nsz) in updates {
                        propagate_view_resize(ch, osz, nsz);
                    }
                }
            }
            core::ptr::null_mut()
        }
        // --- Tier 0: NSURLSession (backed by host libcurl.so.4) ---
        "sharedSession" | "sessionWithConfiguration:" => {
            objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void)
        }
        "dataTaskWithURL:completionHandler:" | "dataTaskWithRequest:completionHandler:" => {
            let url_str = if sname == "dataTaskWithRequest:completionHandler:" && !a1.is_null() {
                let u_obj = msg_send0(a1, c"URL");
                cf::read_cf_string(cf::cf_url_get_string(u_obj as *const c_void)).unwrap_or_default()
            } else if !a1.is_null() {
                cf::read_cf_string(cf::cf_url_get_string(a1 as *const c_void))
                    .or_else(|| cf::read_cf_string(a1 as *const c_void))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let task = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            URL_SESSION_TASKS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(
                    task as usize,
                    UrlSessionTaskSpec {
                        url: url_str,
                        completion_block: a2 as usize,
                    },
                );
            task
        }
        "resume" => {
            let spec = URL_SESSION_TASKS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.remove(&(self_obj as usize)));
            if let Some(spec) = spec {
                if !spec.url.is_empty() && spec.completion_block != 0 {
                    let blk = spec.completion_block;
                    let url = spec.url;
                    std::thread::spawn(move || {
                        let res = crate::host_bridges::host_http_get(&url, 10);
                        let invoke = unsafe { *((blk + 16) as *const usize) };
                        if invoke != 0 {
                            let f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) =
                                unsafe { core::mem::transmute(invoke) };
                            if let Some((_status, body)) = res {
                                let data = cf::cf_data_create(
                                    core::ptr::null(),
                                    body.as_ptr(),
                                    body.len() as isize,
                                );
                                f(blk as *mut c_void, data, core::ptr::null_mut(), core::ptr::null_mut());
                            } else {
                                f(blk as *mut c_void, core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut());
                            }
                        }
                    });
                }
            }
            core::ptr::null_mut()
        }
        // --- Tier 1: NSImage decoding via ImageIO/libpng16/ICNS ---
        "initWithData:" => {
            if !a1.is_null() {
                let len = cf::cf_data_get_length(a1 as *const c_void).max(0) as usize;
                let ptr = cf::cf_data_get_byte_ptr(a1 as *const c_void);
                if !ptr.is_null() && len > 0 {
                    let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
                    if let Some((w, h, bgra)) = crate::host_bridges::decode_image_bytes(bytes) {
                        let cg = darwin_gui::coregraphics::cg_image_create_from_bgra(w, h, &bgra);
                        if !cg.is_null() {
                            NSIMAGE_CGIMAGES.lock().unwrap().get_or_insert_with(HashMap::new).insert(self_obj as usize, cg as usize);
                            IMAGE_SIZES.lock().unwrap().get_or_insert_with(HashMap::new).insert(
                                self_obj as usize,
                                darwin_gui::coregraphics::CGSize { width: w as f64, height: h as f64 },
                            );
                        }
                    }
                }
            }
            self_obj
        }
        "initWithContentsOfFile:" => {
            if let Some(path) = cf::read_cf_string(a1 as *const c_void) {
                if let Ok(bytes) = std::fs::read(&path) {
                    if let Some((w, h, bgra)) = crate::host_bridges::decode_image_bytes(&bytes) {
                        let cg = darwin_gui::coregraphics::cg_image_create_from_bgra(w, h, &bgra);
                        if !cg.is_null() {
                            NSIMAGE_CGIMAGES.lock().unwrap().get_or_insert_with(HashMap::new).insert(self_obj as usize, cg as usize);
                            IMAGE_SIZES.lock().unwrap().get_or_insert_with(HashMap::new).insert(
                                self_obj as usize,
                                darwin_gui::coregraphics::CGSize { width: w as f64, height: h as f64 },
                            );
                        }
                    }
                }
            }
            self_obj
        }
        "CGImageForProposedRect:context:hints:" => {
            NSIMAGE_CGIMAGES
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                .unwrap_or(0) as *mut c_void
        }
        // --- Tier 3: NSTabView tab switching ---
        "addTabViewItem:" => {
            if !a1.is_null() {
                let mut g = TAB_VIEW_ITEMS.lock().unwrap();
                let items = g.get_or_insert_with(HashMap::new).entry(self_obj as usize).or_default();
                if !items.contains(&(a1 as usize)) {
                    items.push(a1 as usize);
                }
            }
            core::ptr::null_mut()
        }
        "tabViewItems" => {
            let items = TAB_VIEW_ITEMS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).cloned())
                .unwrap_or_default();
            let ptrs: Vec<*const c_void> = items.into_iter().map(|p| p as *const c_void).collect();
            cf::cf_array_create(core::ptr::null(), ptrs.as_ptr(), ptrs.len() as isize, core::ptr::null())
        }
        "numberOfTabViewItems" => {
            let n = TAB_VIEW_ITEMS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).map(|v| v.len()))
                .unwrap_or(0);
            n as *mut c_void
        }
        "selectTabViewItemAtIndex:" => {
            let idx = a1 as usize;
            TAB_VIEW_SELECTED.lock().unwrap().get_or_insert_with(HashMap::new).insert(self_obj as usize, idx);
            core::ptr::null_mut()
        }
        "selectTabViewItem:" => {
            let idx = TAB_VIEW_ITEMS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .and_then(|v| v.iter().position(|&p| p == a1 as usize))
                .unwrap_or(0);
            TAB_VIEW_SELECTED.lock().unwrap().get_or_insert_with(HashMap::new).insert(self_obj as usize, idx);
            core::ptr::null_mut()
        }
        "selectedTabViewItem" => {
            let idx = TAB_VIEW_SELECTED
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                .unwrap_or(0);
            TAB_VIEW_ITEMS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .and_then(|v| v.get(idx).copied())
                .unwrap_or(0) as *mut c_void
        }
        "indexOfTabViewItem:" => {
            let idx = TAB_VIEW_ITEMS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .and_then(|v| v.iter().position(|&p| p == a1 as usize))
                .map(|i| i as isize)
                .unwrap_or(isize::MAX);
            idx as *mut c_void
        }
        // --- Opt-in Metal -> Vulkan MTLDevice & MTLTextureDescriptor methods ---
        "newCommandQueue"
        | "newBufferWithLength:options:"
        | "newTextureWithDescriptor:"
        | "newTextureWithDescriptor:iosurface:plane:"
        | "texture2DDescriptorWithPixelFormat:width:height:mipmapped:"
        | "newDefaultLibrary" => {
            objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void)
        }
        "supportsFamily:" => 1usize as *mut c_void,
        "loadRequest:" => core::ptr::null_mut(),
        "loadHTMLString:baseURL:" => {
            if let Some(html) = cf::read_cf_string(a1 as *const c_void) {
                WK_WEBVIEW_HTML.lock().unwrap().get_or_insert_with(HashMap::new).insert(self_obj as usize, html);
            }
            core::ptr::null_mut()
        }
        "evaluateJavaScript:completionHandler:" => {
            if a2 != 0 && is_valid_ptr(a2) {
                let invoke = unsafe { *((a2 + 16) as *const usize) };
                if invoke != 0 {
                    let f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) = unsafe { core::mem::transmute(invoke) };
                    f(a2 as *mut c_void, core::ptr::null_mut(), core::ptr::null_mut());
                }
            }
            core::ptr::null_mut()
        }
        "lock" | "unlock" => core::ptr::null_mut(),
        "tryLock" => 1usize as *mut c_void,
        "makeObjectsPerformSelector:" | "makeObjectsPerformSelector:withObject:" => {
            let has_arg = sname == "makeObjectsPerformSelector:withObject:";
            let target_sel = a1 as *const c_char;
            if !self_obj.is_null() && !target_sel.is_null() {
                let mut items: Vec<*mut c_void> = Vec::new();
                let set_items = MUTABLE_SETS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).cloned());
                if let Some(s) = set_items {
                    items = s.into_iter().map(|p| p as *mut c_void).collect();
                } else if cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                    let n = cf::cf_array_get_count(self_obj).max(0);
                    for i in 0..n {
                        items.push(cf::cf_array_get_value_at_index(self_obj, i) as *mut c_void);
                    }
                }
                for item in items {
                    if !item.is_null() {
                        if has_arg {
                            let _ = msg_send1(item, target_sel, a2 as *mut c_void);
                        } else {
                            let _ = msg_send0(item, unsafe { CStr::from_ptr(target_sel) });
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "archivedDataWithRootObject:" | "archivedDataWithRootObject:requiringSecureCoding:error:" => {
            if sname == "archivedDataWithRootObject:requiringSecureCoding:error:" && a3 != 0 {
                unsafe { *(a3 as *mut *mut c_void) = core::ptr::null_mut(); }
            }
            let archiver = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            ACTIVE_ARCHIVERS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(
                    archiver as usize,
                    ActiveArchiver {
                        nodes: Vec::new(),
                        stack: Vec::new(),
                        seen: HashMap::new(),
                    },
                );
            let root = keyed_archiver_encode_node(archiver as usize, a1);
            let st = ACTIVE_ARCHIVERS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.remove(&(archiver as usize)));
            if let Some(st) = st {
                let aid = NEXT_ARCHIVE_ID.fetch_add(1, Ordering::Relaxed);
                KEYED_ARCHIVES
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(aid, KeyedArchive { root, nodes: st.nodes });
                let mut payload = [0u8; 16];
                payload[0..8].copy_from_slice(KEYED_ARCHIVE_MAGIC);
                payload[8..16].copy_from_slice(&aid.to_le_bytes());
                cf::cf_data_create(core::ptr::null(), payload.as_ptr(), payload.len() as isize)
            } else {
                core::ptr::null_mut()
            }
        }
        "unarchivedObjectOfClass:fromData:error:"
        | "unarchivedObjectOfClasses:fromData:error:"
        | "unarchiveObjectWithData:" => {
            let (data_ptr, err_out) = if sname == "unarchiveObjectWithData:" {
                (a1, 0usize)
            } else {
                (a2 as *mut c_void, a3)
            };
            if err_out != 0 {
                unsafe { *(err_out as *mut *mut c_void) = core::ptr::null_mut(); }
            }
            if data_ptr.is_null() {
                return core::ptr::null_mut();
            }
            let len = cf::cf_data_get_length(data_ptr);
            if len != 16 {
                return core::ptr::null_mut();
            }
            let p = cf::cf_data_get_byte_ptr(data_ptr);
            if p.is_null() {
                return core::ptr::null_mut();
            }
            let bytes = unsafe { core::slice::from_raw_parts(p, 16) };
            if &bytes[0..8] != KEYED_ARCHIVE_MAGIC {
                return core::ptr::null_mut();
            }
            let aid = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
            let archive = KEYED_ARCHIVES
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&aid).cloned());
            let Some(archive) = archive else {
                return core::ptr::null_mut();
            };
            let root = archive.root;
            let unarchiver = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            ACTIVE_UNARCHIVERS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(
                    unarchiver as usize,
                    ActiveUnarchiver {
                        archive,
                        stack: Vec::new(),
                        decoded: HashMap::new(),
                    },
                );
            let obj = keyed_unarchiver_decode_node(unarchiver as usize, root);
            ACTIVE_UNARCHIVERS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.remove(&(unarchiver as usize)));
            obj
        }
        "allowsKeyedCoding" | "requiresSecureCoding" => 1usize as *mut c_void,
        "encodeObject:forKey:" | "encodeConditionalObject:forKey:" => {
            let nid = keyed_archiver_encode_node(self_obj as usize, a1);
            keyed_archiver_set_field(self_obj as usize, a2 as *mut c_void, ArchivedVal::Obj(nid));
            core::ptr::null_mut()
        }
        "encodeBool:forKey:" => {
            keyed_archiver_set_field(
                self_obj as usize,
                a2 as *mut c_void,
                ArchivedVal::Bool((a1 as usize & 0xff) != 0),
            );
            core::ptr::null_mut()
        }
        "encodeInteger:forKey:" | "encodeInt:forKey:" | "encodeInt32:forKey:" | "encodeInt64:forKey:" => {
            keyed_archiver_set_field(
                self_obj as usize,
                a2 as *mut c_void,
                ArchivedVal::Int(a1 as isize as i64),
            );
            core::ptr::null_mut()
        }
        "encodeDouble:forKey:" => {
            // System V AMD64: double is in xmm0, key (NSString*) is in rdx (a1).
            keyed_archiver_set_field(self_obj as usize, a1, ArchivedVal::Double(xmm0));
            core::ptr::null_mut()
        }
        "encodeFloat:forKey:" => {
            let f = f32::from_bits(xmm0.to_bits() as u32) as f64;
            keyed_archiver_set_field(self_obj as usize, a1, ArchivedVal::Double(f));
            core::ptr::null_mut()
        }
        "encodeBytes:length:forKey:" => {
            let bytes = if !a1.is_null() && a2 > 0 {
                unsafe { core::slice::from_raw_parts(a1 as *const u8, a2).to_vec() }
            } else {
                Vec::new()
            };
            keyed_archiver_set_field(self_obj as usize, a3 as *mut c_void, ArchivedVal::Bytes(bytes));
            core::ptr::null_mut()
        }
        "containsValueForKey:" => {
            let has = keyed_unarchiver_get_field(self_obj as usize, a1).is_some();
            (if has { 1usize } else { 0usize }) as *mut c_void
        }
        "decodeObjectForKey:" | "decodeObjectOfClass:forKey:" | "decodeObjectOfClasses:forKey:" => {
            let key = if sname == "decodeObjectForKey:" { a1 } else { a2 as *mut c_void };
            match keyed_unarchiver_get_field(self_obj as usize, key) {
                Some(ArchivedVal::Obj(nid)) => keyed_unarchiver_decode_node(self_obj as usize, nid),
                _ => core::ptr::null_mut(),
            }
        }
        "decodeBoolForKey:" => {
            let b = match keyed_unarchiver_get_field(self_obj as usize, a1) {
                Some(ArchivedVal::Bool(b)) => b,
                Some(ArchivedVal::Int(i)) => i != 0,
                _ => false,
            };
            (if b { 1usize } else { 0usize }) as *mut c_void
        }
        "decodeIntegerForKey:" | "decodeIntForKey:" | "decodeInt32ForKey:" | "decodeInt64ForKey:" => {
            let i = match keyed_unarchiver_get_field(self_obj as usize, a1) {
                Some(ArchivedVal::Int(i)) => i,
                Some(ArchivedVal::Bool(b)) => if b { 1 } else { 0 },
                Some(ArchivedVal::Double(d)) => d as i64,
                _ => 0,
            };
            (i as isize as usize) as *mut c_void
        }
        "decodeBytesForKey:returnedLength:" => {
            if let Some(ArchivedVal::Bytes(bytes)) = keyed_unarchiver_get_field(self_obj as usize, a1) {
                if a2 != 0 {
                    unsafe { *(a2 as *mut usize) = bytes.len(); }
                }
                if bytes.is_empty() {
                    return core::ptr::null_mut();
                }
                let data = cf::cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize);
                cf::cf_data_get_byte_ptr(data) as *mut c_void
            } else {
                if a2 != 0 {
                    unsafe { *(a2 as *mut usize) = 0; }
                }
                core::ptr::null_mut()
            }
        }
        "initRequiringSecureCoding:" => {
            if !self_obj.is_null() {
                ACTIVE_ARCHIVERS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(
                        self_obj as usize,
                        ActiveArchiver {
                            nodes: vec![ArchivedNode::Custom {
                                class_ptr: 0,
                                fields: HashMap::new(),
                            }],
                            stack: vec![0],
                            seen: HashMap::new(),
                        },
                    );
            }
            self_obj
        }
        "encodedData" => {
            let st = ACTIVE_ARCHIVERS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.remove(&(self_obj as usize)));
            if let Some(st) = st {
                let aid = NEXT_ARCHIVE_ID.fetch_add(1, Ordering::Relaxed);
                KEYED_ARCHIVES
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(aid, KeyedArchive { root: 0, nodes: st.nodes });
                let mut payload = [0u8; 16];
                payload[0..8].copy_from_slice(KEYED_ARCHIVE_MAGIC);
                payload[8..16].copy_from_slice(&aid.to_le_bytes());
                cf::cf_data_create(core::ptr::null(), payload.as_ptr(), payload.len() as isize)
            } else {
                cf::cf_data_create(core::ptr::null(), core::ptr::null(), 0)
            }
        }
        "setArray:" => {
            if !self_obj.is_null() && cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                cf::cf_array_remove_all_values(self_obj);
                if !a1.is_null() && cf::cf_get_type_id(a1) == cf::cf_array_get_type_id() {
                    let n = cf::cf_array_get_count(a1).max(0);
                    for i in 0..n {
                        let v = cf::cf_array_get_value_at_index(a1, i);
                        cf::cf_array_append_value(self_obj, v);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "null" => {
            static NSNULL_OBJ: AtomicUsize = AtomicUsize::new(0);
            let mut p = NSNULL_OBJ.load(Ordering::Acquire);
            if p == 0 {
                p = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void) as usize;
                NSNULL_OBJ.store(p, Ordering::Release);
            }
            p as *mut c_void
        }
        "scannerWithString:" => objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void),
        "isAtEnd" => 1usize as *mut c_void,
        "removeAllObjects" => {
            if let Some(items) = MUTABLE_SETS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.get_mut(&(self_obj as usize)))
            {
                items.clear();
                return core::ptr::null_mut();
            }
            if !self_obj.is_null() {
                let tid = cf::cf_get_type_id(self_obj);
                if tid == cf::cf_array_get_type_id() {
                    cf::cf_array_remove_all_values(self_obj);
                } else if tid == cf::cf_dictionary_get_type_id() {
                    let n = cf::cf_dictionary_get_count(self_obj);
                    if n > 0 {
                        let mut keys = vec![core::ptr::null::<c_void>(); n as usize];
                        cf::cf_dictionary_get_keys_and_values(
                            self_obj,
                            keys.as_mut_ptr(),
                            core::ptr::null_mut(),
                        );
                        for k in keys {
                            cf::cf_dictionary_remove_value(self_obj, k);
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "allObjects" => {
            if let Some(items) = MUTABLE_SETS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
            {
                let ptrs: Vec<*const c_void> = items.iter().map(|&p| p as *const c_void).collect();
                return cf::cf_array_create(
                    core::ptr::null(),
                    ptrs.as_ptr(),
                    ptrs.len() as isize,
                    core::ptr::null(),
                );
            }
            if let Some(rem) = ENUMERATORS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.get_mut(&(self_obj as usize)))
                .map(|(items, idx)| {
                    let slice = if *idx < items.len() { &items[*idx..] } else { &[] };
                    let out: Vec<*const c_void> = slice.iter().map(|&p| p as *const c_void).collect();
                    *idx = items.len();
                    out
                })
            {
                return cf::cf_array_create(
                    core::ptr::null(),
                    rem.as_ptr(),
                    rem.len() as isize,
                    core::ptr::null(),
                );
            }
            if !self_obj.is_null() && cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                return cf::cf_array_create_copy(core::ptr::null(), self_obj);
            }
            cf::cf_array_create(core::ptr::null(), core::ptr::null(), 0, core::ptr::null())
        }
        "allKeys" | "allValues" => {
            let want_keys = sname == "allKeys";
            let n = if self_obj.is_null() { 0 } else { cf::cf_dictionary_get_count(self_obj) };
            if n > 0 {
                let mut buf = vec![core::ptr::null::<c_void>(); n as usize];
                if want_keys {
                    cf::cf_dictionary_get_keys_and_values(
                        self_obj,
                        buf.as_mut_ptr(),
                        core::ptr::null_mut(),
                    );
                } else {
                    cf::cf_dictionary_get_keys_and_values(
                        self_obj,
                        core::ptr::null_mut(),
                        buf.as_mut_ptr(),
                    );
                }
                cf::cf_array_create(core::ptr::null(), buf.as_ptr(), n, core::ptr::null())
            } else {
                cf::cf_array_create(core::ptr::null(), core::ptr::null(), 0, core::ptr::null())
            }
        }
        "setDictionary:" => {
            if !self_obj.is_null() {
                let n = cf::cf_dictionary_get_count(self_obj);
                if n > 0 {
                    let mut keys = vec![core::ptr::null::<c_void>(); n as usize];
                    cf::cf_dictionary_get_keys_and_values(
                        self_obj,
                        keys.as_mut_ptr(),
                        core::ptr::null_mut(),
                    );
                    for k in keys {
                        cf::cf_dictionary_remove_value(self_obj, k);
                    }
                }
                if !a1.is_null() {
                    let m = cf::cf_dictionary_get_count(a1);
                    if m > 0 {
                        let mut keys = vec![core::ptr::null::<c_void>(); m as usize];
                        let mut vals = vec![core::ptr::null::<c_void>(); m as usize];
                        cf::cf_dictionary_get_keys_and_values(
                            a1,
                            keys.as_mut_ptr(),
                            vals.as_mut_ptr(),
                        );
                        for i in 0..(m as usize) {
                            cf::cf_dictionary_set_value(self_obj, keys[i], vals[i]);
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "arrayByAddingObject:" => {
            let out = if !self_obj.is_null() && cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                cf::cf_array_create_mutable_copy(core::ptr::null(), 0, self_obj)
            } else {
                cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null())
            };
            if !a1.is_null() {
                cf::cf_array_append_value(out, a1 as *const c_void);
            }
            out
        }
        "isEqualToArray:" => {
            if self_obj == a1 {
                return 1usize as *mut c_void;
            }
            if self_obj.is_null() || a1.is_null() {
                return core::ptr::null_mut();
            }
            let n1 = cf::cf_array_get_count(self_obj);
            let n2 = cf::cf_array_get_count(a1);
            if n1 != n2 {
                return core::ptr::null_mut();
            }
            for i in 0..n1 {
                let v1 = cf::cf_array_get_value_at_index(self_obj, i);
                let v2 = cf::cf_array_get_value_at_index(a1, i);
                if v1 != v2 && (v1.is_null() || v2.is_null() || cf::cf_equal(v1, v2) == 0) {
                    return core::ptr::null_mut();
                }
            }
            1usize as *mut c_void
        }
        "mutableCopy" | "mutableCopyWithZone:" => {
            if self_obj.is_null() {
                return core::ptr::null_mut();
            }
            if self_obj as usize == (&raw const crate::objc_extra::NS_ARRAY0_STRUCT) as usize {
                return cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null());
            }
            if self_obj as usize == (&raw const crate::objc_extra::NS_DICTIONARY0_STRUCT) as usize {
                return cf::cf_dictionary_create_mutable(
                    core::ptr::null(),
                    0,
                    core::ptr::null(),
                    core::ptr::null(),
                );
            }
            let set_clone = MUTABLE_SETS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).cloned());
            if let Some(items) = set_clone {
                let obj = objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void);
                MUTABLE_SETS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(obj as usize, items);
                return obj;
            }
            let attr_clone = ATTRIBUTED_STRINGS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).cloned());
            if let Some(s) = attr_clone {
                let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
                ATTRIBUTED_STRINGS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(obj as usize, s);
                return obj;
            }
            let tid = cf::cf_get_type_id(self_obj);
            if tid == cf::cf_array_get_type_id() {
                return cf::cf_array_create_mutable_copy(core::ptr::null(), 0, self_obj);
            }
            if tid == cf::cf_dictionary_get_type_id() {
                let d = cf::cf_dictionary_create_mutable(
                    core::ptr::null(),
                    0,
                    core::ptr::null(),
                    core::ptr::null(),
                );
                let n = cf::cf_dictionary_get_count(self_obj);
                if n > 0 {
                    let mut keys = vec![core::ptr::null::<c_void>(); n as usize];
                    let mut vals = vec![core::ptr::null::<c_void>(); n as usize];
                    cf::cf_dictionary_get_keys_and_values(
                        self_obj,
                        keys.as_mut_ptr(),
                        vals.as_mut_ptr(),
                    );
                    for i in 0..(n as usize) {
                        cf::cf_dictionary_set_value(d, keys[i], vals[i]);
                    }
                }
                return d;
            }
            if is_valid_ptr(self_obj as usize) && !is_objc_class(self_obj) {
                let isa = unsafe { *(self_obj as *const usize) };
                if isa == (&raw const OBJC_CLASS_NSCONSTANTARRAY) as usize {
                    let count = unsafe { *((self_obj as usize + 8) as *const usize) }.min(4096);
                    let ptrs = unsafe { *((self_obj as usize + 16) as *const *const *const c_void) };
                    let arr = cf::cf_array_create_mutable(core::ptr::null(), count as isize, core::ptr::null());
                    if !ptrs.is_null() {
                        for i in 0..count {
                            cf::cf_array_append_value(arr, unsafe { *ptrs.add(i) });
                        }
                    }
                    return arr;
                }
                if isa == (&raw const OBJC_CLASS_NSARRAY) as usize
                    || isa == (&raw const OBJC_CLASS_NSMUTABLEARRAY) as usize
                {
                    return cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null());
                }
                if isa == (&raw const OBJC_CLASS_NSDICTIONARY) as usize
                    || isa == (&raw const crate::objc_extra::OBJC_CLASS_NSMUTABLEDICTIONARY) as usize
                {
                    return cf::cf_dictionary_create_mutable(
                        core::ptr::null(),
                        0,
                        core::ptr::null(),
                        core::ptr::null(),
                    );
                }
            }
            if let Some(s) = cf::read_cf_string(self_obj) {
                return cf::create_cf_string_from_str(&s);
            }
            self_obj
        }
        "strongToWeakObjectsMapTable"
        | "weakToStrongObjectsMapTable"
        | "strongToStrongObjectsMapTable"
        | "weakToWeakObjectsMapTable"
        | "mapTableWithKeyOptions:valueOptions:" => cf::cf_dictionary_create_mutable(
            core::ptr::null(),
            0,
            core::ptr::null(),
            core::ptr::null(),
        ),
        "objectEnumerator" | "reverseObjectEnumerator" | "keyEnumerator" => {
            let want_keys = sname == "keyEnumerator";
            let mut items: Vec<usize> = Vec::new();
            if let Some(set_items) = MUTABLE_SETS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).cloned())
            {
                items = set_items;
            } else if !self_obj.is_null() {
                let tid = cf::cf_get_type_id(self_obj);
                if tid == cf::cf_array_get_type_id() {
                    let n = cf::cf_array_get_count(self_obj);
                    for i in 0..n {
                        items.push(cf::cf_array_get_value_at_index(self_obj, i) as usize);
                    }
                } else if tid == cf::cf_dictionary_get_type_id() {
                    let n = cf::cf_dictionary_get_count(self_obj);
                    if n > 0 {
                        let mut buf = vec![core::ptr::null::<c_void>(); n as usize];
                        if want_keys {
                            cf::cf_dictionary_get_keys_and_values(
                                self_obj,
                                buf.as_mut_ptr(),
                                core::ptr::null_mut(),
                            );
                        } else {
                            cf::cf_dictionary_get_keys_and_values(
                                self_obj,
                                core::ptr::null_mut(),
                                buf.as_mut_ptr(),
                            );
                        }
                        items = buf.into_iter().map(|p| p as usize).collect();
                    }
                }
            }
            if sname == "reverseObjectEnumerator" {
                items.reverse();
            }
            let en = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            ENUMERATORS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(en as usize, (items, 0));
            en
        }
        "nextObject" => ENUMERATORS
            .lock()
            .unwrap()
            .as_mut()
            .and_then(|m| m.get_mut(&(self_obj as usize)))
            .and_then(|(items, idx)| {
                if *idx < items.len() {
                    let v = items[*idx];
                    *idx += 1;
                    Some(v)
                } else {
                    None
                }
            })
            .unwrap_or(0) as *mut c_void,
        "initWithString:" | "initWithString:attributes:" => {
            let s = cf::read_cf_string(a1).unwrap_or_default();
            if !self_obj.is_null() {
                ATTRIBUTED_STRINGS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, s);
            }
            self_obj
        }
        "initWithAttributedString:" => {
            let s = ATTRIBUTED_STRINGS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(a1 as usize)).cloned())
                .or_else(|| cf::read_cf_string(a1))
                .unwrap_or_default();
            if !self_obj.is_null() {
                ATTRIBUTED_STRINGS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, s);
            }
            self_obj
        }
        "textStorage" => self_obj,
        "setAttributedString:" | "setString:" => {
            let s = ATTRIBUTED_STRINGS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(a1 as usize)).cloned())
                .or_else(|| cf::read_cf_string(a1))
                .unwrap_or_default();
            if !self_obj.is_null() {
                ATTRIBUTED_STRINGS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, s.clone());
                if let Some(meta) = NIB_VIEW_META
                    .lock()
                    .unwrap()
                    .as_mut()
                    .and_then(|m| m.get_mut(&(self_obj as usize)))
                {
                    meta.title = s;
                }
                if let Some(win) = VIEW_TO_WINDOW
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied())
                {
                    mark_window_dirty(win);
                }
            }
            core::ptr::null_mut()
        }
        "replaceCharactersInRange:withString:" | "replaceCharactersInRange:withAttributedString:" => {
            // NSRange passed in (a1, a2) as 16-byte struct, string/attrString in a3
            let s = ATTRIBUTED_STRINGS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(a3 as usize)).cloned())
                .or_else(|| cf::read_cf_string(a3 as *mut c_void))
                .unwrap_or_default();
            if !self_obj.is_null() {
                ATTRIBUTED_STRINGS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, s.clone());
                if let Some(meta) = NIB_VIEW_META
                    .lock()
                    .unwrap()
                    .as_mut()
                    .and_then(|m| m.get_mut(&(self_obj as usize)))
                {
                    meta.title = s;
                }
                if let Some(win) = VIEW_TO_WINDOW
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied())
                {
                    mark_window_dirty(win);
                }
            }
            core::ptr::null_mut()
        }
        "appendAttributedString:" => {
            let extra = ATTRIBUTED_STRINGS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(a1 as usize)).cloned())
                .or_else(|| cf::read_cf_string(a1))
                .unwrap_or_default();
            if !self_obj.is_null() {
                ATTRIBUTED_STRINGS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .entry(self_obj as usize)
                    .or_default()
                    .push_str(&extra);
            }
            core::ptr::null_mut()
        }
        "stringWithString:" => {
            let s = cf::read_cf_string(a1).unwrap_or_default();
            cf::create_cf_string_from_str(&s)
        }
        "lowercaseString" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            cf::create_cf_string_from_str(&s.to_lowercase())
        }
        "uppercaseString" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            cf::create_cf_string_from_str(&s.to_uppercase())
        }
        "capitalizedString" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            let mut out = String::with_capacity(s.len());
            let mut new_word = true;
            for ch in s.chars() {
                if ch.is_alphanumeric() {
                    if new_word {
                        for uc in ch.to_uppercase() {
                            out.push(uc);
                        }
                        new_word = false;
                    } else {
                        for lc in ch.to_lowercase() {
                            out.push(lc);
                        }
                    }
                } else {
                    out.push(ch);
                    new_word = true;
                }
            }
            cf::create_cf_string_from_str(&out)
        }
        "string" => {
            if let Some(s) = ATTRIBUTED_STRINGS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).cloned())
            {
                cf::create_cf_string_from_str(&s)
            } else if cf::read_cf_string(self_obj).is_some() {
                self_obj
            } else {
                empty_cf_string()
            }
        }
        "stringWithUTF8String:" => {
            cf::cf_string_create_with_cstring(core::ptr::null(), a1 as *const c_char, 0x0800_0100)
        }
        "stringWithFormat:" | "localizedStringWithFormat:" | "initWithFormat:" => {
            let fmt = cf::read_cf_string(a1).unwrap_or_default();
            let sw: [usize; 4] = unsafe { core::mem::transmute(stack_rect) };
            let args = [a2, a3, a4, sw[0], sw[1], sw[2], sw[3]];
            let fargs = [xmm0, xmm1, xmm2, xmm3];
            let formatted = format_ns_string(&fmt, &args, &fargs);
            if trace_objc() {
                eprintln!("[macrun-objc]   format {fmt:?} -> {formatted:?}");
            }
            cf::create_cf_string_from_str(&formatted)
        }
        "stringByAppendingFormat:" => {
            let base = cf::read_cf_string(self_obj).unwrap_or_default();
            let fmt = cf::read_cf_string(a1).unwrap_or_default();
            let sw: [usize; 4] = unsafe { core::mem::transmute(stack_rect) };
            let args = [a2, a3, a4, sw[0], sw[1], sw[2], sw[3]];
            let fargs = [xmm0, xmm1, xmm2, xmm3];
            let formatted = format!("{base}{}", format_ns_string(&fmt, &args, &fargs));
            cf::create_cf_string_from_str(&formatted)
        }
        "stringWithCharacters:length:" | "initWithCharacters:length:" => {
            cf::cf_string_create_with_characters(core::ptr::null(), a1 as *const u16, a2 as isize)
        }
        "characterAtIndex:" => {
            let mut ch: u16 = 0;
            cf::cf_string_get_characters(
                self_obj,
                cf::CfRange {
                    location: a1 as isize,
                    length: 1,
                },
                &raw mut ch,
            );
            (ch as usize) as *mut c_void
        }
        "isEqualToString:" => {
            let eq = match (cf::read_cf_string(self_obj), cf::read_cf_string(a1)) {
                (Some(a), Some(b)) => a == b,
                _ => self_obj == a1,
            };
            (if eq { 1usize } else { 0usize }) as *mut c_void
        }
        "stringByAppendingString:" => {
            let mut s = cf::read_cf_string(self_obj).unwrap_or_default();
            if let Some(ext) = cf::read_cf_string(a1) {
                s.push_str(&ext);
            }
            cf::create_cf_string_from_str(&s)
        }
        "caseInsensitiveCompare:" | "localizedCaseInsensitiveCompare:" => {
            let a = cf::read_cf_string(self_obj).unwrap_or_default().to_lowercase();
            let b = cf::read_cf_string(a1).unwrap_or_default().to_lowercase();
            let ord: isize = match a.cmp(&b) {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            };
            (ord as usize) as *mut c_void
        }
        "compare:" | "localizedCompare:" | "localizedStandardCompare:" => {
            if let (Some(a), Some(b)) = (
                ns_date_abs_time(self_obj as usize),
                ns_date_abs_time(a1 as usize),
            ) {
                let ord: isize = if a < b {
                    -1
                } else if a > b {
                    1
                } else {
                    0
                };
                return (ord as usize) as *mut c_void;
            }
            let a = cf::read_cf_string(self_obj).unwrap_or_default();
            let b = cf::read_cf_string(a1).unwrap_or_default();
            let ord: isize = match a.cmp(&b) {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            };
            (ord as usize) as *mut c_void
        }
        "isEqualToDate:" => {
            let eq = match (
                ns_date_abs_time(self_obj as usize),
                ns_date_abs_time(a1 as usize),
            ) {
                (Some(a), Some(b)) => (a - b).abs() < 1e-9,
                _ => self_obj == a1,
            };
            (if eq { 1usize } else { 0usize }) as *mut c_void
        }
        "dictionaryWithObjects:forKeys:count:" => cf::cf_dictionary_create(
            core::ptr::null(),
            a2 as *const *const c_void,
            a1 as *const *const c_void,
            a3 as isize,
            core::ptr::null(),
            core::ptr::null(),
        ),
        "objectForKey:" | "valueForKey:" | "objectForKeyedSubscript:" => {
            if self_obj == (&raw const NSUSERDEFAULTS_SINGLETON) as *mut c_void {
                cf::cf_preferences_copy_app_value(a1, core::ptr::null())
            } else {
                cf::cf_dictionary_get_value(self_obj, a1) as *mut c_void
            }
        }
        "setObject:forKey:" | "setObject:forKeyedSubscript:" => {
            if self_obj == (&raw const NSUSERDEFAULTS_SINGLETON) as *mut c_void {
                cf::cf_preferences_set_value(
                    a2 as *const c_void,
                    a1,
                    core::ptr::null(),
                    core::ptr::null(),
                    core::ptr::null(),
                );
                let _ = cf::cf_preferences_synchronize(
                    core::ptr::null(),
                    core::ptr::null(),
                    core::ptr::null(),
                );
            } else {
                cf::cf_dictionary_set_value(self_obj, a2 as *const c_void, a1 as *const c_void);
            }
            core::ptr::null_mut()
        }
        "stringForKey:" => {
            let v = cf::cf_preferences_copy_app_value(a1, core::ptr::null());
            if !v.is_null() && cf::read_cf_string(v).is_some() {
                v
            } else {
                core::ptr::null_mut()
            }
        }
        "boolForKey:" => {
            let v = cf::cf_preferences_copy_app_value(a1, core::ptr::null());
            let b = if v.is_null() {
                false
            } else if cf::cf_get_type_id(v) == cf::cf_boolean_get_type_id() {
                cf::cf_boolean_get_value(v) != 0
            } else if let Some(s) = cf::read_cf_string(v) {
                matches!(s.to_ascii_lowercase().as_str(), "1" | "true" | "yes")
            } else {
                let mut n: i64 = 0;
                cf::cf_number_get_value(v, 4, (&raw mut n) as *mut c_void) != 0 && n != 0
            };
            (if b { 1usize } else { 0usize }) as *mut c_void
        }
        "setBool:forKey:" => {
            let bval = if (a1 as usize & 0xff) != 0 {
                cf::K_CF_BOOLEAN_TRUE.0
            } else {
                cf::K_CF_BOOLEAN_FALSE.0
            };
            cf::cf_preferences_set_value(
                a2 as *const c_void,
                bval,
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
            );
            let _ = cf::cf_preferences_synchronize(
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
            );
            core::ptr::null_mut()
        }
        "integerForKey:" => {
            let v = cf::cf_preferences_copy_app_value(a1, core::ptr::null());
            let mut n: i64 = 0;
            if !v.is_null() {
                if cf::cf_number_get_value(v, 4, (&raw mut n) as *mut c_void) == 0 {
                    if let Some(s) = cf::read_cf_string(v) {
                        n = s.trim().parse::<i64>().unwrap_or(0);
                    }
                }
            }
            (n as isize as usize) as *mut c_void
        }
        "setInteger:forKey:" => {
            let n = (a1 as isize) as i64;
            let num = cf::cf_number_create(core::ptr::null(), 4, (&raw const n) as *const c_void);
            cf::cf_preferences_set_value(
                a2 as *const c_void,
                num,
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
            );
            let _ = cf::cf_preferences_synchronize(
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
            );
            core::ptr::null_mut()
        }
        "removeObjectForKey:" => {
            if self_obj == (&raw const NSUSERDEFAULTS_SINGLETON) as *mut c_void {
                cf::cf_preferences_set_value(
                    a1,
                    core::ptr::null(),
                    core::ptr::null(),
                    core::ptr::null(),
                    core::ptr::null(),
                );
                let _ = cf::cf_preferences_synchronize(
                    core::ptr::null(),
                    core::ptr::null(),
                    core::ptr::null(),
                );
            } else if !self_obj.is_null() {
                cf::cf_dictionary_remove_value(self_obj, a1);
            }
            core::ptr::null_mut()
        }
        "registerDefaults:" => {
            if self_obj == (&raw const NSUSERDEFAULTS_SINGLETON) as *mut c_void {
                cf::register_user_defaults(a1);
            }
            core::ptr::null_mut()
        }
        "synchronize" => {
            (cf::cf_preferences_synchronize(core::ptr::null(), core::ptr::null(), core::ptr::null())
                as usize) as *mut c_void
        }
        "arrayWithObjects:" => {
            let mut ptrs: Vec<*const c_void> = Vec::with_capacity(8);
            let reg_args = [a1 as usize, a2, a3, a4];
            let mut hit_nil = false;
            for v in reg_args {
                if v == 0 {
                    hit_nil = true;
                    break;
                }
                ptrs.push(v as *const c_void);
            }
            if !hit_nil {
                let stack_words: [usize; 4] = unsafe { core::mem::transmute(stack_rect) };
                for v in stack_words {
                    if v == 0 {
                        break;
                    }
                    ptrs.push(v as *const c_void);
                }
            }
            cf::cf_array_create(
                core::ptr::null(),
                ptrs.as_ptr(),
                ptrs.len() as isize,
                core::ptr::null(),
            )
        }
        "arrayWithObjects:count:" | "initWithObjects:count:" => cf::cf_array_create(
            core::ptr::null(),
            a1 as *const *const c_void,
            a2 as isize,
            core::ptr::null(),
        ),
        "arrayWithObject:" => {
            if a1.is_null() {
                cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null())
            } else {
                let p = a1 as *const c_void;
                cf::cf_array_create(core::ptr::null(), &raw const p, 1, core::ptr::null())
            }
        }
        "arrayWithArray:" | "initWithArray:" | "initWithArray:copyItems:" => {
            let is_set_cls = self_obj as usize == (&raw const crate::objc_extra::OBJC_CLASS_NSSET) as usize
                || self_obj as usize == (&raw const OBJC_CLASS_NSMUTABLESET) as usize;
            let is_set = is_set_cls
                || MUTABLE_SETS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|m| m.contains_key(&(self_obj as usize)));
            if is_set {
                let obj = if self_obj.is_null() || is_set_cls {
                    objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void)
                } else {
                    self_obj
                };
                let mut items = Vec::new();
                if !a1.is_null() {
                    let n = cf::cf_array_get_count(a1 as *const c_void);
                    for i in 0..n {
                        let v = cf::cf_array_get_value_at_index(a1 as *const c_void, i) as usize;
                        if v != 0 && !items.contains(&v) {
                            items.push(v);
                        }
                    }
                }
                MUTABLE_SETS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(obj as usize, items);
                obj
            } else if a1.is_null() {
                cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null())
            } else {
                cf::cf_array_create_mutable_copy(core::ptr::null(), 0, a1 as *const c_void)
            }
        }
        "setWithArray:" | "setWithSet:" | "setWithObject:" => {
            let obj = objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void);
            let mut items = Vec::new();
            if sname == "setWithObject:" {
                if !a1.is_null() {
                    items.push(a1 as usize);
                }
            } else if sname == "setWithSet:" {
                if let Some(src) = MUTABLE_SETS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(a1 as usize)).cloned())
                {
                    items = src;
                }
            } else if !a1.is_null() {
                let n = cf::cf_array_get_count(a1 as *const c_void);
                for i in 0..n {
                    let v = cf::cf_array_get_value_at_index(a1 as *const c_void, i) as usize;
                    if v != 0 && !items.contains(&v) {
                        items.push(v);
                    }
                }
            }
            MUTABLE_SETS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(obj as usize, items);
            obj
        }
        "dictionaryWithObject:forKey:" => {
            let d = cf::cf_dictionary_create_mutable(
                core::ptr::null(),
                0,
                core::ptr::null(),
                core::ptr::null(),
            );
            if !a1.is_null() && a2 != 0 {
                cf::cf_dictionary_set_value(d, a2 as *const c_void, a1 as *const c_void);
            }
            d
        }
        "dictionaryWithDictionary:" | "initWithDictionary:" | "initWithDictionary:copyItems:" => {
            let d = cf::cf_dictionary_create_mutable(
                core::ptr::null(),
                0,
                core::ptr::null(),
                core::ptr::null(),
            );
            if !a1.is_null() {
                let n = cf::cf_dictionary_get_count(a1 as *const c_void);
                if n > 0 {
                    let mut keys = vec![core::ptr::null::<c_void>(); n as usize];
                    let mut vals = vec![core::ptr::null::<c_void>(); n as usize];
                    cf::cf_dictionary_get_keys_and_values(
                        a1 as *const c_void,
                        keys.as_mut_ptr(),
                        vals.as_mut_ptr(),
                    );
                    for i in 0..(n as usize) {
                        cf::cf_dictionary_set_value(d, keys[i], vals[i]);
                    }
                }
            }
            d
        }
        "numberWithInt:" => {
            let v = (a1 as usize as u32 as i32) as i64;
            cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
        }
        "numberWithUnsignedInt:" => {
            let v = (a1 as usize as u32) as i64;
            cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
        }
        "numberWithShort:" => {
            let v = (a1 as usize as u16 as i16) as i64;
            cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
        }
        "numberWithUnsignedShort:" => {
            let v = (a1 as usize as u16) as i64;
            cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
        }
        "numberWithChar:" => {
            let v = (a1 as usize as u8 as i8) as i64;
            cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
        }
        "numberWithUnsignedChar:" => {
            let v = (a1 as usize as u8) as i64;
            cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
        }
        "numberWithDouble:" | "numberWithFloat:" => {
            let v = xmm0;
            cf::cf_number_create(core::ptr::null(), 13, (&raw const v) as *const c_void)
        }
        "stringFromNumber:" => {
            if let Some(v) = read_ns_number_f64(a1) {
                let txt = if v.fract().abs() < 1e-9 {
                    format!("{}", v.round() as i64)
                } else {
                    format!("{v}")
                };
                cf::create_cf_string_from_str(&txt)
            } else {
                empty_cf_string()
            }
        }
        "numberFromString:" => {
            if let Some(st) = cf::read_cf_string(a1) {
                let trimmed = st.trim();
                if let Ok(iv) = trimmed.parse::<i64>() {
                    return cf::cf_number_create(core::ptr::null(), 4, (&raw const iv) as *const c_void);
                }
                if let Ok(fv) = trimmed.parse::<f64>() {
                    return cf::cf_number_create(core::ptr::null(), 13, (&raw const fv) as *const c_void);
                }
            }
            core::ptr::null_mut()
        }
        "isEqualToNumber:" => {
            let eq = match (read_ns_number_f64(self_obj), read_ns_number_f64(a1)) {
                (Some(a), Some(b)) => a == b,
                _ => self_obj == a1,
            };
            (if eq { 1usize } else { 0usize }) as *mut c_void
        }
        "valueWithNonretainedObject:" => {
            let val = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            NONRETAINED_VALUES
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(val as usize, a1 as usize);
            val
        }
        "nonretainedObjectValue" => NONRETAINED_VALUES
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(self_obj as usize)).copied())
            .unwrap_or(0) as *mut c_void,
        "numberWithInteger:"
        | "numberWithLong:"
        | "numberWithLongLong:"
        | "numberWithUnsignedInteger:"
        | "numberWithUnsignedLong:"
        | "numberWithUnsignedLongLong:" => {
            let v = a1 as usize as i64;
            cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
        }
        "numberWithBool:" => {
            let v: i64 = if (a1 as usize & 0xff) != 0 { 1 } else { 0 };
            cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
        }
        "intValue"
        | "integerValue"
        | "longValue"
        | "longLongValue"
        | "unsignedIntValue"
        | "unsignedIntegerValue"
        | "unsignedLongValue"
        | "boolValue" => {
            let mut out: i64 = 0;
            if cf::cf_number_get_value(self_obj, 4, (&raw mut out) as *mut c_void) != 0 {
                if sname == "boolValue" {
                    return (if out != 0 { 1usize } else { 0usize }) as *mut c_void;
                }
                return out as usize as *mut c_void;
            }
            if is_valid_ptr(self_obj as usize) && !is_objc_class(self_obj) {
                let isa = unsafe { *(self_obj as *const usize) };
                if isa == (&raw const OBJC_CLASS_NSCONSTANTINTNUM) as usize {
                    let v = unsafe { *((self_obj as *const u8).add(16) as *const i64) };
                    return if sname == "boolValue" {
                        (if v != 0 { 1usize } else { 0usize }) as *mut c_void
                    } else {
                        v as usize as *mut c_void
                    };
                }
                if isa == (&raw const crate::objc_extra::OBJC_CLASS_NSCONSTANTDOUBLENUMBER) as usize {
                    let v = unsafe { *((self_obj as *const u8).add(8) as *const f64) };
                    return if sname == "boolValue" {
                        (if v != 0.0 { 1usize } else { 0usize }) as *mut c_void
                    } else {
                        (v as i64) as usize as *mut c_void
                    };
                }
                if isa == (&raw const crate::objc_extra::OBJC_CLASS_NSCONSTANTFLOATNUMBER) as usize {
                    let v = unsafe { *((self_obj as *const u8).add(8) as *const f32) };
                    return if sname == "boolValue" {
                        (if v != 0.0 { 1usize } else { 0usize }) as *mut c_void
                    } else {
                        (v as i64) as usize as *mut c_void
                    };
                }
            }
            if let Some(s) = cf::read_cf_string(self_obj) {
                let trimmed = s.trim_start();
                if sname == "boolValue" {
                    let b = trimmed
                        .chars()
                        .find(|c| *c != '+' && *c != '-' && *c != '0')
                        .is_some_and(|c| matches!(c, 'Y' | 'y' | 'T' | 't' | '1'..='9'));
                    return (if b { 1usize } else { 0usize }) as *mut c_void;
                }
                let v = trimmed
                    .split(|c: char| !c.is_ascii_digit() && c != '-' && c != '+')
                    .next()
                    .and_then(|tok| tok.parse::<i64>().ok())
                    .unwrap_or(0);
                return v as usize as *mut c_void;
            }
            core::ptr::null_mut()
        }
        "description" => cf::create_cf_string_from_str("<ObjCObject>"),
        "beginActivityWithOptions:reason:" => (&raw const NSPROCESSINFO_SINGLETON) as *mut c_void,
        "sharedApplication" => shared_application(self_obj),
        "mainScreen" | "screen" => {
            let screens = ensure_nsscreens();
            screens
                .first()
                .map(|(p, _, _)| *p as *mut c_void)
                .unwrap_or_else(|| (&raw const NSSCREEN_MAIN_SINGLETON) as *mut c_void)
        }
        "localizedName" => {
            let screens = ensure_nsscreens();
            let name = screens
                .iter()
                .find(|(p, _, _)| *p == self_obj as usize)
                .or_else(|| screens.first())
                .map(|(_, d, _)| d.name.as_str())
                .unwrap_or("Built-in Display");
            cf::create_cf_string_from_str(name)
        }
        "screens" => {
            let screens = ensure_nsscreens();
            let ptrs: Vec<*const c_void> = screens.iter().map(|(p, _, _)| *p as *const c_void).collect();
            cf::cf_array_create(core::ptr::null(), ptrs.as_ptr(), ptrs.len() as isize, core::ptr::null())
        }
        "deviceDescription" => {
            let screens = ensure_nsscreens();
            screens
                .iter()
                .find(|(p, _, _)| *p == self_obj as usize)
                .or_else(|| screens.first())
                .map(|(_, _, dict)| *dict as *mut c_void)
                .unwrap_or(core::ptr::null_mut())
        }
        "depth" => 520usize as *mut c_void, // NSWindowDepth 32-bit ARGB (24-bit color)
        "colorSpace" => (&raw const OBJC_CLASS_NSCOLORSPACE) as *mut c_void,
        "alloc" | "allocWithZone:" => objc_alloc(self_obj),
        "new" => objc_alloc_init(self_obj),
        "init" | "initWithCapacity:" => {
            if !self_obj.is_null() && !is_objc_class(self_obj) {
                let isa = unsafe { *(self_obj as *const usize) };
                if isa == (&raw const crate::objc_extra::OBJC_CLASS_NSMUTABLEDICTIONARY) as usize
                    || isa == (&raw const OBJC_CLASS_NSDICTIONARY) as usize
                {
                    return cf::cf_dictionary_create_mutable(
                        core::ptr::null(),
                        0,
                        core::ptr::null(),
                        core::ptr::null(),
                    );
                }
                if isa == (&raw const OBJC_CLASS_NSMUTABLEARRAY) as usize
                    || isa == (&raw const OBJC_CLASS_NSARRAY) as usize
                {
                    return cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null());
                }
                if isa == (&raw const OBJC_CLASS_NSMUTABLESET) as usize
                    || isa == (&raw const crate::objc_extra::OBJC_CLASS_NSSET) as usize
                {
                    MUTABLE_SETS
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .entry(self_obj as usize)
                        .or_default();
                    return self_obj;
                }
                if isa == (&raw const OBJC_CLASS_NSSTRING) as usize
                    || isa == (&raw const OBJC_CLASS_NSMUTABLESTRING) as usize
                {
                    return cf::create_cf_string_from_str("");
                }
            }
            if is_ns_menu(self_obj) {
                menubar::register_menu(self_obj as usize, "");
            } else if is_ns_menu_item(self_obj) {
                menubar::register_menu_item(self_obj as usize, false);
            } else if is_ns_date_receiver(self_obj) && !is_objc_class(self_obj) {
                let now = current_cf_absolute_time();
                let mut guard = NSDATES.lock().unwrap();
                guard
                    .get_or_insert_with(HashMap::new)
                    .entry(self_obj as usize)
                    .or_insert(now);
            } else if !is_objc_class(self_obj)
                && objc_opt_is_kind_of_class(
                    self_obj as *const c_void,
                    (&raw const OBJC_CLASS_NSVIEW) as *const c_void,
                ) != 0
            {
                WINDOW_FRAMES
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .entry(self_obj as usize)
                    .or_insert_with(darwin_gui::coregraphics::CGRect::default);
            }
            self_obj
        }
        "initWithTitle:" => {
            let t = cf::read_cf_string(a1).unwrap_or_default();
            if is_ns_menu(self_obj) {
                menubar::register_menu(self_obj as usize, &t);
            } else if is_ns_menu_item(self_obj) {
                menubar::init_menu_item(self_obj as usize, &t, 0, "");
            }
            self_obj
        }
        "initWithTitle:action:keyEquivalent:" => {
            let t = cf::read_cf_string(a1).unwrap_or_default();
            let k = cf::read_cf_string(a3 as *const c_void).unwrap_or_default();
            menubar::init_menu_item(self_obj as usize, &t, a2, &k);
            self_obj
        }
        "separatorItem" => {
            let cls = if !self_obj.is_null() {
                self_obj
            } else {
                (&raw const OBJC_CLASS_NSMENUITEM) as *mut c_void
            };
            let item = objc_alloc(cls);
            if !item.is_null() {
                menubar::register_menu_item(item as usize, true);
            }
            item
        }
        "popUpContextMenu:withEvent:forView:" | "popUpContextMenu:withEvent:forView:withFont:" => {
            let menu_ptr = a1 as usize;
            let ev_ptr = a2 as *const NsEventObj;
            let view_ptr = a3 as usize;
            let nswin = if !ev_ptr.is_null() {
                unsafe { (*ev_ptr).window as usize }
            } else {
                0
            };
            let nswin = if nswin != 0 {
                nswin
            } else {
                VIEW_TO_WINDOW
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&view_ptr).copied())
                    .unwrap_or_else(|| KEY_WINDOW.load(Ordering::Acquire))
            };
            if menu_ptr != 0 && nswin != 0 {
                if let Some(wid) = win_id_for_window(nswin) {
                    let frame = window_frame_or_default(nswin);
                    let (wx, wy) = if !ev_ptr.is_null() {
                        let loc = unsafe { (*ev_ptr).location_in_window };
                        (loc.x.round() as i32, (frame.size.height - loc.y).round() as i32)
                    } else {
                        (120, 180)
                    };
                    menubar::open_context_menu(
                        nswin,
                        wid,
                        menu_ptr,
                        wx,
                        wy,
                        notify_menu_will_open,
                        notify_menu_did_close,
                    );
                }
            }
            core::ptr::null_mut()
        }
        "popUpMenuPositioningItem:atLocation:inView:" => {
            let menu_ptr = self_obj as usize;
            let view_ptr = a2 as usize;
            let nswin = VIEW_TO_WINDOW
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&view_ptr).copied())
                .unwrap_or_else(|| KEY_WINDOW.load(Ordering::Acquire));
            if menu_ptr != 0 && nswin != 0 {
                if let Some(wid) = win_id_for_window(nswin) {
                    let frame = window_frame_or_default(nswin);
                    let screen_pt = *LAST_SCREEN_MOUSE.lock().unwrap();
                    let wx = (screen_pt.x - frame.origin.x).round() as i32;
                    let wy = (frame.size.height - (screen_pt.y - frame.origin.y)).round() as i32;
                    menubar::open_context_menu(
                        nswin,
                        wid,
                        menu_ptr,
                        wx.max(0),
                        wy.max(0),
                        notify_menu_will_open,
                        notify_menu_did_close,
                    );
                }
            }
            1usize as *mut c_void
        }
        "isSeparatorItem" => (if menubar::item_is_separator(self_obj as usize) {
            1usize
        } else {
            0usize
        }) as *mut c_void,
        "addItem:" => {
            if std::env::var_os("MACRUN_TRACE_MENUS").is_some() {
                let mt = menubar::menu_title(self_obj as usize);
                if mt == "Cues" {
                    eprintln!("[macrun-menus] addItem on Cues(0x{:x}): item={:?}", self_obj as usize, menubar::item_title(a1 as usize));
                }
            }
            menubar::menu_insert_item(self_obj as usize, a1 as usize, None);
            if menubar::main_menu() == self_obj as usize {
                attach_menubar_to_eligible_windows();
            }
            core::ptr::null_mut()
        }
        "addItemWithTitle:action:keyEquivalent:" => {
            let item = objc_alloc((&raw const OBJC_CLASS_NSMENUITEM) as *mut c_void);
            if !item.is_null() {
                let t = cf::read_cf_string(a1).unwrap_or_default();
                let k = cf::read_cf_string(a3 as *const c_void).unwrap_or_default();
                if std::env::var_os("MACRUN_TRACE_MENUS").is_some() {
                    let mt = menubar::menu_title(self_obj as usize);
                    if mt == "Cues" || t == "Group" || t == "Audio" {
                        eprintln!("[macrun-menus] addItemWithTitle on {mt:?}(0x{:x}): title={t:?} key={k:?}", self_obj as usize);
                    }
                }
                menubar::init_menu_item(item as usize, &t, a2, &k);
                menubar::menu_insert_item(self_obj as usize, item as usize, None);
                if menubar::main_menu() == self_obj as usize {
                    attach_menubar_to_eligible_windows();
                }
            }
            item
        }
        "insertItem:atIndex:" => {
            menubar::menu_insert_item(self_obj as usize, a1 as usize, Some(a2));
            if menubar::main_menu() == self_obj as usize {
                attach_menubar_to_eligible_windows();
            }
            core::ptr::null_mut()
        }
        "insertItemWithTitle:action:keyEquivalent:atIndex:" => {
            let item = objc_alloc((&raw const OBJC_CLASS_NSMENUITEM) as *mut c_void);
            if !item.is_null() {
                let t = cf::read_cf_string(a1).unwrap_or_default();
                let k = cf::read_cf_string(a3 as *const c_void).unwrap_or_default();
                menubar::init_menu_item(item as usize, &t, a2, &k);
                menubar::menu_insert_item(self_obj as usize, item as usize, Some(a4));
                if menubar::main_menu() == self_obj as usize {
                    attach_menubar_to_eligible_windows();
                }
            }
            item
        }
        "removeItem:" => {
            menubar::menu_remove_item(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "removeItemAtIndex:" => {
            menubar::menu_remove_item_at_index(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "removeAllItems" => {
            if let Some(m) = POPUP_ITEMS.lock().unwrap().as_mut() {
                m.remove(&(self_obj as usize));
            }
            if let Some(m) = POPUP_SELECTED.lock().unwrap().as_mut() {
                m.remove(&(self_obj as usize));
            }
            if std::env::var_os("MACRUN_TRACE_MENUS").is_some() {
                let mt = menubar::menu_title(self_obj as usize);
                if mt == "Cues" {
                    eprintln!("[macrun-menus] removeAllItems on Cues(0x{:x})", self_obj as usize);
                }
            }
            menubar::menu_remove_all_items(self_obj as usize);
            core::ptr::null_mut()
        }
        "itemArray" => {
            let items = menubar::menu_items(self_obj as usize);
            let ptrs: Vec<*const c_void> = items.into_iter().map(|p| p as *const c_void).collect();
            cf::cf_array_create(core::ptr::null(), ptrs.as_ptr(), ptrs.len() as isize, core::ptr::null())
        }
        "numberOfItems" => menubar::menu_number_of_items(self_obj as usize) as *mut c_void,
        "itemAtIndex:" => menubar::menu_item_at_index(self_obj as usize, a1 as usize) as *mut c_void,
        "itemWithTag:" => {
            let m = if is_ns_menu(self_obj) { self_obj as usize } else { VIEW_MENUS.lock().unwrap().as_ref().and_then(|mp| mp.get(&(self_obj as usize)).copied()).unwrap_or(self_obj as usize) };
            menubar::menu_item_with_tag(m, a1 as isize) as *mut c_void
        }
        "itemWithTitle:" => {
            let t = cf::read_cf_string(a1).unwrap_or_default();
            let m = if is_ns_menu(self_obj) { self_obj as usize } else { VIEW_MENUS.lock().unwrap().as_ref().and_then(|mp| mp.get(&(self_obj as usize)).copied()).unwrap_or(self_obj as usize) };
            menubar::menu_item_with_title(m, &t) as *mut c_void
        }
        "indexOfItem:" => {
            let m = if is_ns_menu(self_obj) { self_obj as usize } else { VIEW_MENUS.lock().unwrap().as_ref().and_then(|mp| mp.get(&(self_obj as usize)).copied()).unwrap_or(self_obj as usize) };
            (menubar::menu_index_of_item(m, a1 as usize) as usize) as *mut c_void
        }
        "indexOfItemWithTitle:" => {
            let t = cf::read_cf_string(a1).unwrap_or_default();
            let m = if is_ns_menu(self_obj) { self_obj as usize } else { VIEW_MENUS.lock().unwrap().as_ref().and_then(|mp| mp.get(&(self_obj as usize)).copied()).unwrap_or(self_obj as usize) };
            (menubar::menu_index_of_item_with_title(m, &t) as usize) as *mut c_void
        }
        "indexOfItemWithRepresentedObject:" => {
            let m = if is_ns_menu(self_obj) { self_obj as usize } else { VIEW_MENUS.lock().unwrap().as_ref().and_then(|mp| mp.get(&(self_obj as usize)).copied()).unwrap_or(self_obj as usize) };
            let exact = menubar::menu_index_of_item_with_represented_object(m, a1 as usize);
            if exact >= 0 || a1.is_null() {
                return (exact as usize) as *mut c_void;
            }
            let eq_sel = sel_register_name(c"isEqual:".as_ptr());
            for (idx, item_ptr) in menubar::menu_items(m).into_iter().enumerate() {
                let rep = menubar::item_represented_object(item_ptr);
                if rep == 0 {
                    continue;
                }
                if cf::cf_equal(rep as *const c_void, a1 as *const c_void) != 0 {
                    return idx as *mut c_void;
                }
                if (msg_send1(rep as *mut c_void, eq_sel, a1) as usize & 0xff) != 0 {
                    return idx as *mut c_void;
                }
            }
            (-1isize as usize) as *mut c_void
        }
        "indexOfItemWithTag:" => {
            let m = if is_ns_menu(self_obj) { self_obj as usize } else { VIEW_MENUS.lock().unwrap().as_ref().and_then(|mp| mp.get(&(self_obj as usize)).copied()).unwrap_or(self_obj as usize) };
            (menubar::menu_index_of_item_with_tag(m, a1 as isize) as usize)
                as *mut c_void
        }
        "indexOfItemWithSubmenu:" => {
            (menubar::menu_index_of_item_with_submenu(self_obj as usize, a1 as usize) as usize)
                as *mut c_void
        }
        "indexOfItemWithTarget:andAction:" => {
            (menubar::menu_index_of_item_with_target_and_action(
                self_obj as usize,
                a1 as usize,
                a2,
            ) as usize) as *mut c_void
        }
        "setSubmenu:" => {
            menubar::set_item_submenu(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "setSubmenu:forItem:" => {
            menubar::set_item_submenu(a2, a1 as usize);
            core::ptr::null_mut()
        }
        "submenu" => menubar::item_submenu(self_obj as usize) as *mut c_void,
        "hasSubmenu" => (if menubar::item_submenu(self_obj as usize) != 0 {
            1usize
        } else {
            0usize
        }) as *mut c_void,
        "supermenu" => menubar::menu_supermenu(self_obj as usize) as *mut c_void,
        "menu" => {
            if is_ns_menu(self_obj) {
                self_obj
            } else if let Some(m) = VIEW_MENUS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|map| map.get(&(self_obj as usize)).copied())
                .filter(|&m| m != 0)
            {
                m as *mut c_void
            } else {
                let is_popup = NIB_VIEW_META
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|mp| mp.get(&(self_obj as usize)))
                    .is_some_and(|md| md.class_name.contains("PopUpButton"))
                    || objc_opt_is_kind_of_class(self_obj as *const c_void, (&raw const OBJC_CLASS_NSPOPUPBUTTON) as *const c_void) != 0;
                if is_popup && !self_obj.is_null() {
                    let menu = objc_alloc((&raw const OBJC_CLASS_NSMENU) as *mut c_void);
                    if !menu.is_null() {
                        menubar::register_menu(menu as usize, "");
                        VIEW_MENUS
                            .lock()
                            .unwrap()
                            .get_or_insert_with(HashMap::new)
                            .insert(self_obj as usize, menu as usize);
                        return menu;
                    }
                }
                menubar::item_parent_menu(self_obj as usize) as *mut c_void
            }
        }
        "setTarget:" => {
            if is_ns_menu_item(self_obj) {
                menubar::set_item_target(self_obj as usize, a1 as usize);
            } else if !self_obj.is_null() {
                if let Some(meta) = NIB_VIEW_META
                    .lock()
                    .unwrap()
                    .as_mut()
                    .and_then(|m| m.get_mut(&(self_obj as usize)))
                {
                    meta.target = a1 as usize;
                }
            }
            core::ptr::null_mut()
        }
        "target" => menubar::item_target(self_obj as usize) as *mut c_void,
        "setAction:" => {
            if is_ns_menu_item(self_obj) {
                menubar::set_item_action(self_obj as usize, a1 as usize);
            } else if !self_obj.is_null() {
                if let Some(meta) = NIB_VIEW_META
                    .lock()
                    .unwrap()
                    .as_mut()
                    .and_then(|m| m.get_mut(&(self_obj as usize)))
                {
                    meta.action = a1 as usize;
                }
            }
            core::ptr::null_mut()
        }
        "action" => menubar::item_action(self_obj as usize) as *mut c_void,
        "setTag:" => {
            if is_ns_menu_item(self_obj) {
                menubar::set_item_tag(self_obj as usize, a1 as isize);
            } else {
                VIEW_TAGS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, a1 as isize);
            }
            core::ptr::null_mut()
        }
        "tag" => {
            let t = if is_ns_menu_item(self_obj) {
                menubar::item_tag(self_obj as usize)
            } else {
                VIEW_TAGS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied())
                    .unwrap_or_else(|| menubar::item_tag(self_obj as usize))
            };
            (t as usize) as *mut c_void
        }
        "setEnabled:" => {
            let en = (a1 as usize & 0xff) != 0;
            if is_ns_menu_item(self_obj) {
                menubar::set_item_enabled(self_obj as usize, en);
            } else if !self_obj.is_null() {
                let mut g = VIEW_DISABLED.lock().unwrap();
                let set = g.get_or_insert_with(HashSet::new);
                if en {
                    set.remove(&(self_obj as usize));
                } else {
                    set.insert(self_obj as usize);
                }
                drop(g);
                if let Some(win) = VIEW_TO_WINDOW
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied())
                {
                    mark_window_dirty(win);
                }
            }
            core::ptr::null_mut()
        }
        "isEnabled" => {
            if is_ns_menu_item(self_obj) {
                (if menubar::item_enabled(self_obj as usize) {
                    1usize
                } else {
                    0usize
                }) as *mut c_void
            } else {
                let disabled = VIEW_DISABLED
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|s| s.contains(&(self_obj as usize)));
                (if disabled { 0usize } else { 1usize }) as *mut c_void
            }
        }
        "setState:" => {
            if is_ns_menu_item(self_obj) {
                menubar::set_item_state(self_obj as usize, a1 as isize);
            } else {
                BUTTON_STATES
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, a1 as isize);
                if let Some(win) = VIEW_TO_WINDOW.lock().unwrap().as_ref().and_then(|m| m.get(&(self_obj as usize)).copied()) {
                    mark_window_dirty(win);
                }
            }
            core::ptr::null_mut()
        }
        "state" => {
            if is_ns_menu_item(self_obj) {
                (menubar::item_state(self_obj as usize) as usize) as *mut c_void
            } else {
                BUTTON_STATES
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied())
                    .unwrap_or(0) as usize as *mut c_void
            }
        }
        "selectedSegment" => SEGMENTED_SELECTED
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(self_obj as usize)).copied())
            .unwrap_or(0) as usize as *mut c_void,
        "setSelectedSegment:" => {
            SEGMENTED_SELECTED
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, a1 as isize);
            core::ptr::null_mut()
        }
        "setKeyEquivalent:" => {
            let k = cf::read_cf_string(a1).unwrap_or_default();
            menubar::set_item_key_equivalent(self_obj as usize, &k);
            core::ptr::null_mut()
        }
        "keyEquivalent" => {
            let k = menubar::item_key_equivalent(self_obj as usize);
            cf::create_cf_string_from_str(&k)
        }
        "setKeyEquivalentModifierMask:" => {
            menubar::set_item_key_modifier_mask(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "keyEquivalentModifierMask" => {
            menubar::item_key_modifier_mask(self_obj as usize) as *mut c_void
        }
        "setRepresentedObject:" => {
            menubar::set_item_represented_object(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "representedObject" => menubar::item_represented_object(self_obj as usize) as *mut c_void,
        "setAutoenablesItems:" => {
            menubar::set_menu_autoenables_items(self_obj as usize, (a1 as usize & 0xff) != 0);
            core::ptr::null_mut()
        }
        "autoenablesItems" => (if menubar::menu_autoenables_items(self_obj as usize) {
            1usize
        } else {
            0usize
        }) as *mut c_void,
        "update" => {
            if is_ns_menu(self_obj) {
                notify_menu_will_open(self_obj as usize);
            } else {
                let gl_info = OPENGL_CONTEXTS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied());
                if let Some(st) = gl_info {
                    if st.cgl_ctx != 0 && st.view_obj != 0 {
                        if let Some((win_id, x, y, w, h)) = view_window_and_x11_rect(st.view_obj) {
                            darwin_gui::opengl::cgl_set_view_window(
                                st.cgl_ctx as *mut c_void,
                                win_id,
                                x,
                                y,
                                w,
                                h,
                            );
                            darwin_gui::opengl::cgl_set_view_hidden(
                                st.cgl_ctx as *mut c_void,
                                is_view_or_ancestor_hidden(st.view_obj),
                            );
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "setMainMenu:" | "setMenu:" => {
            if sname == "setMainMenu:" || is_nsapp(self_obj) {
                menubar::set_main_menu(a1 as usize);
                attach_menubar_to_eligible_windows();
            } else if !self_obj.is_null() {
                VIEW_MENUS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, a1 as usize);
            }
            core::ptr::null_mut()
        }
        "mainMenu" => menubar::main_menu() as *mut c_void,
        "initWithCoder:" => self_obj,
        "initWithFrame:" => {
            let r = sanitize_view_rect(stack_rect);
            WINDOW_FRAMES
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, r);
            self_obj
        }
        "initWithContentRect:styleMask:backing:defer:"
        | "initWithContentRect:styleMask:backing:defer:screen:" => {
            let r = sanitize_rect(stack_rect);
            let style_mask = a1 as usize;
            WINDOW_STYLE_MASKS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, style_mask);
            WINDOW_FRAMES
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, r);
            let is_popup = (style_mask & menubar::NS_WINDOW_STYLE_MASK_TITLED) == 0;
            let top_inset = 0u32;
            let (x11_x, x11_y) = cocoa_rect_to_x11_pos(r, top_inset);
            let win_id = darwin_gui::x11_backend::create_window_ex(
                x11_x,
                x11_y,
                r.size.width as u32,
                r.size.height as u32,
                "macrun",
                is_popup,
                top_inset,
            );
            if win_id != 0 {
                WINDOW_IDS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, win_id);
            }
            self_obj
        }
        "styleMask" => window_style_mask(self_obj as usize) as *mut c_void,
        "setStyleMask:" => {
            WINDOW_STYLE_MASKS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "level" => {
            let lvl = WINDOW_LEVELS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                .unwrap_or(0);
            (lvl as usize) as *mut c_void
        }
        "setLevel:" => {
            WINDOW_LEVELS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, a1 as isize);
            core::ptr::null_mut()
        }
        "setFrame:" | "setFrame:display:" | "setFrame:display:animate:" => {
            let is_win = win_id_for_window(self_obj as usize).is_some()
                || objc_opt_is_kind_of_class(
                    self_obj as *const c_void,
                    (&raw const OBJC_CLASS_NSWINDOW) as *const c_void,
                ) != 0;
            if is_win {
                let r = sanitize_rect(stack_rect);
                let view = WINDOW_VIEWS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied());
                {
                    let mut guard = WINDOW_FRAMES.lock().unwrap();
                    let map = guard.get_or_insert_with(HashMap::new);
                    map.insert(self_obj as usize, r);
                    if let Some(v) = view {
                        map.insert(
                            v,
                            darwin_gui::coregraphics::CGRect {
                                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                                size: r.size,
                            },
                        );
                    }
                }
                if let Some(wid) = win_id_for_window(self_obj as usize) {
                    let inset = darwin_gui::x11_backend::window_top_inset(wid);
                    let (x11_x, x11_y) = cocoa_rect_to_x11_pos(r, inset);
                    darwin_gui::x11_backend::set_window_frame(
                        wid,
                        x11_x,
                        x11_y,
                        r.size.width as u32,
                        r.size.height as u32,
                    );
                }
                if let Some(v) = view {
                    sync_view_subtree_gl_rects(v);
                }
            } else {
                let r = sanitize_view_rect(stack_rect);
                let old_sz = {
                    let mut guard = WINDOW_FRAMES.lock().unwrap();
                    let map = guard.get_or_insert_with(HashMap::new);
                    let prev = map.get(&(self_obj as usize)).map(|pr| pr.size);
                    map.insert(self_obj as usize, r);
                    prev
                };
                if let Some(osz) = old_sz {
                    if (osz.width - r.size.width).abs() > 0.25 || (osz.height - r.size.height).abs() > 0.25 {
                        propagate_view_resize(self_obj as usize, osz, r.size);
                    }
                }
                sync_view_subtree_gl_rects(self_obj as usize);
            }
            core::ptr::null_mut()
        }
        "layer" => {
            if is_objc_class(self_obj) {
                return objc_alloc((&raw const OBJC_CLASS_CALAYER) as *mut c_void);
            }
            ensure_view_layer(self_obj)
        }
        "makeBackingLayer" => {
            let layer = objc_alloc((&raw const OBJC_CLASS_CALAYER) as *mut c_void);
            if !layer.is_null() && !is_objc_class(self_obj) {
                VIEW_LAYERS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, layer as usize);
                LAYER_TO_VIEW
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(layer as usize, self_obj as usize);
                LAYER_DELEGATES
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(layer as usize, self_obj as usize);
            }
            layer
        }
        "setLayer:" => {
            if !a1.is_null() && !is_objc_class(self_obj) {
                VIEW_LAYERS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, a1 as usize);
                LAYER_TO_VIEW
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(a1 as usize, self_obj as usize);
            }
            core::ptr::null_mut()
        }
        "setDelegate:" => {
            if is_ns_menu(self_obj) {
                menubar::set_menu_delegate(self_obj as usize, a1 as usize);
                return core::ptr::null_mut();
            }
            WINDOW_DELEGATES
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, a1 as usize);
            let is_layer = LAYER_TO_VIEW
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|m| m.contains_key(&(self_obj as usize)));
            let is_view = VIEW_TO_WINDOW
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|m| m.contains_key(&(a1 as usize)));
            if is_layer || is_view {
                LAYER_DELEGATES
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, a1 as usize);
                if !a1.is_null() {
                    LAYER_TO_VIEW
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(self_obj as usize, a1 as usize);
                }
            }
            core::ptr::null_mut()
        }
        "delegate" => {
            if is_ns_menu(self_obj) {
                return menubar::menu_delegate(self_obj as usize) as *mut c_void;
            }
            WINDOW_DELEGATES
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                .or_else(|| {
                    LAYER_DELEGATES
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&(self_obj as usize)).copied())
                })
                .map(|p| p as *mut c_void)
                .unwrap_or(core::ptr::null_mut())
        }
        "setWantsLayer:" => {
            if (a1 as usize) != 0 {
                let layer = ensure_view_layer(self_obj);
                if !layer.is_null() {
                    mark_layer_dirty(layer as usize);
                }
            }
            core::ptr::null_mut()
        }
        "wantsLayer" => 1usize as *mut c_void,
        "setNeedsDisplay:" | "setNeedsDisplay" | "setNeedsDisplayInRect:" => {
            let is_layer = LAYER_TO_VIEW
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|m| m.contains_key(&(self_obj as usize)))
                || LAYER_DELEGATES
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|m| m.contains_key(&(self_obj as usize)));
            if is_layer {
                mark_layer_dirty(self_obj as usize);
            } else if !is_objc_class(self_obj) {
                let is_view = VIEW_TO_WINDOW
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|m| m.contains_key(&(self_obj as usize)))
                    || VIEW_LAYERS
                        .lock()
                        .unwrap()
                        .as_ref()
                        .is_some_and(|m| m.contains_key(&(self_obj as usize)));
                if is_view {
                    let layer = ensure_view_layer(self_obj);
                    if !layer.is_null() {
                        mark_layer_dirty(layer as usize);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "displayIfNeeded" | "display" => {
            let is_win = WINDOW_IDS
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|m| m.contains_key(&(self_obj as usize)));
            if is_win {
                mark_window_dirty(self_obj as usize);
                flush_dirty_layers();
            } else {
                let is_layer = LAYER_TO_VIEW
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|m| m.contains_key(&(self_obj as usize)));
                let is_view = VIEW_TO_WINDOW
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|m| m.contains_key(&(self_obj as usize)));
                if is_layer {
                    mark_layer_dirty(self_obj as usize);
                    flush_dirty_layers();
                } else if is_view {
                    let layer = ensure_view_layer(self_obj);
                    if !layer.is_null() {
                        mark_layer_dirty(layer as usize);
                        flush_dirty_layers();
                    }
                }
            }
            core::ptr::null_mut()
        }
        "setContents:" => {
            if !a1.is_null() {
                let view_ptr = LAYER_TO_VIEW
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied())
                    .or_else(|| {
                        LAYER_DELEGATES
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|m| m.get(&(self_obj as usize)).copied())
                    });
                let win_ptr = view_ptr.and_then(|v| {
                    VIEW_TO_WINDOW
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&v).copied())
                });
                let win_id = win_ptr.and_then(|w| {
                    WINDOW_IDS
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&w).copied())
                });
                if let Some(wid) = win_id {
                    darwin_gui::coregraphics::present_iosurface_to_window(a1, wid);
                    if menubar::has_menubar(wid) {
                        if let Some((w, _)) = darwin_gui::x11_backend::window_content_size(wid) {
                            menubar::draw_menubar_for_window(wid, w);
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "orderWindow:relativeTo:" => {
            let show = (a1 as isize) != 0;
            WINDOW_VISIBLE
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, show);
            if show {
                sync_primary_menubar_on_show(self_obj as usize);
            } else {
                sync_primary_menubar_on_hide(self_obj as usize);
            }
            if let Some(wid) = win_id_for_window(self_obj as usize) {
                if show {
                    darwin_gui::x11_backend::show_window(wid);
                } else {
                    darwin_gui::x11_backend::hide_window(wid);
                }
            }
            if show {
                if KEY_WINDOW.load(Ordering::Acquire) == 0 && window_can_become_key(self_obj as usize)
                {
                    set_key_window(self_obj as usize);
                }
                mark_window_dirty(self_obj as usize);
            } else {
                if KEY_WINDOW.load(Ordering::Acquire) == self_obj as usize {
                    set_key_window(0);
                } else if !window_can_become_key(self_obj as usize) {
                    let kw = KEY_WINDOW.load(Ordering::Acquire);
                    if kw != 0 {
                        mark_window_dirty(kw);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "makeKeyAndOrderFront:" => {
            attach_transient_parent_if_dialog(self_obj as usize);
            WINDOW_VISIBLE
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, true);
            sync_primary_menubar_on_show(self_obj as usize);
            if let Some(wid) = win_id_for_window(self_obj as usize) {
                darwin_gui::x11_backend::show_window(wid);
            }
            if window_can_become_key(self_obj as usize) {
                set_key_window(self_obj as usize);
            }
            mark_window_dirty(self_obj as usize);
            core::ptr::null_mut()
        }
        "orderFront:" | "orderFrontRegardless" => {
            attach_transient_parent_if_dialog(self_obj as usize);
            WINDOW_VISIBLE
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, true);
            sync_primary_menubar_on_show(self_obj as usize);
            if let Some(wid) = win_id_for_window(self_obj as usize) {
                darwin_gui::x11_backend::show_window(wid);
            }
            if KEY_WINDOW.load(Ordering::Acquire) == 0 && window_can_become_key(self_obj as usize)
            {
                set_key_window(self_obj as usize);
            }
            mark_window_dirty(self_obj as usize);
            core::ptr::null_mut()
        }
        "orderOut:" => {
            WINDOW_VISIBLE
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, false);
            sync_primary_menubar_on_hide(self_obj as usize);
            if let Some(wid) = win_id_for_window(self_obj as usize) {
                darwin_gui::x11_backend::hide_window(wid);
            }
            if KEY_WINDOW.load(Ordering::Acquire) == self_obj as usize {
                set_key_window(0);
            } else if !window_can_become_key(self_obj as usize) {
                let kw = KEY_WINDOW.load(Ordering::Acquire);
                if kw != 0 {
                    mark_window_dirty(kw);
                }
            }
            core::ptr::null_mut()
        }
        "performClose:" => {
            let target_win = if win_id_for_window(self_obj as usize).is_some() {
                self_obj as usize
            } else {
                KEY_WINDOW.load(Ordering::Acquire)
            };
            if target_win != 0 {
                let del = WINDOW_DELEGATES
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&target_win).copied());
                let should_close = if let Some(d) = del {
                    let sel = sel_register_name(c"windowShouldClose:".as_ptr());
                    let imp = resolve_macho_imp(d as *mut c_void, sel);
                    if imp != 0 {
                        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> u8 =
                            unsafe { core::mem::transmute(imp) };
                        f(d as *mut c_void, sel, target_win as *mut c_void) != 0
                    } else {
                        true
                    }
                } else {
                    true
                };
                if should_close {
                    post_ns_notification("NSWindowWillCloseNotification", target_win as *mut c_void);
                    invoke_window_delegate_sel(target_win, c"windowWillClose:");
                    WINDOW_VISIBLE
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(target_win, false);
                    sync_primary_menubar_on_hide(target_win);
                    if let Some(wid) = win_id_for_window(target_win) {
                        darwin_gui::x11_backend::hide_window(wid);
                    }
                    if KEY_WINDOW.load(Ordering::Acquire) == target_win {
                        set_key_window(0);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "close" => {
            WINDOW_VISIBLE
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, false);
            if KEY_WINDOW.load(Ordering::Acquire) == self_obj as usize {
                set_key_window(0);
            } else if !window_can_become_key(self_obj as usize) {
                let kw = KEY_WINDOW.load(Ordering::Acquire);
                if kw != 0 {
                    mark_window_dirty(kw);
                }
            }
            let wid = WINDOW_IDS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.remove(&(self_obj as usize)));
            if let Some(wid) = wid {
                menubar::unmark_window_menubar(wid);
                darwin_gui::x11_backend::destroy_window(wid);
                attach_menubar_to_eligible_windows();
            }
            core::ptr::null_mut()
        }
        "isVisible" => {
            let vis = WINDOW_VISIBLE
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                .unwrap_or(false);
            (if vis { 1usize } else { 0usize }) as *mut c_void
        }
        "occlusionState" => {
            let vis = WINDOW_VISIBLE
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                .unwrap_or(false);
            (if vis { 2usize } else { 0usize }) as *mut c_void
        }
        "setTitle:" => {
            let title = cf::read_cf_string(a1).unwrap_or_default();
            if is_ns_menu(self_obj) {
                menubar::set_menu_title(self_obj as usize, &title);
            } else if is_ns_menu_item(self_obj) {
                menubar::set_item_title(self_obj as usize, &title);
            } else if let Some(wid) = win_id_for_window(self_obj as usize) {
                darwin_gui::x11_backend::set_window_title(wid, &title);
            } else {
                {
                    let mut guard = NIB_VIEW_META.lock().unwrap();
                    let map = guard.get_or_insert_with(HashMap::new);
                    let meta = map.entry(self_obj as usize).or_insert_with(|| NibViewMeta {
                        kind: crate::nib::NibViewKind::Button,
                        class_name: "NSButton".to_string(),
                        title: String::new(),
                        image_name: String::new(),
                        bordered: true,
                        is_default: false,
                        is_vertical: false,
                        segments: Vec::new(),
                        columns: Vec::new(),
                        font_size: 0.0,
                        alignment: 4,
                        action: 0,
                        target: 0,
                    });
                    meta.title = title;
                }
                if let Some(win) = VIEW_TO_WINDOW
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied())
                {
                    mark_window_dirty(win);
                }
            }
            core::ptr::null_mut()
        }
        "setImage:" => {
            let img_name = NSIMAGE_NAMES
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(a1 as usize)).cloned())
                .unwrap_or_default();
            if !img_name.is_empty() && !self_obj.is_null() && !is_ns_menu_item(self_obj) {
                let mut guard = NIB_VIEW_META.lock().unwrap();
                let map = guard.get_or_insert_with(HashMap::new);
                let meta = map.entry(self_obj as usize).or_insert_with(|| NibViewMeta {
                    kind: crate::nib::NibViewKind::Button,
                    class_name: "NSButton".to_string(),
                    title: String::new(),
                    image_name: String::new(),
                    bordered: true,
                    is_default: false,
                    is_vertical: false,
                    segments: Vec::new(),
                    columns: Vec::new(),
                    font_size: 0.0,
                    alignment: 4,
                    action: 0,
                    target: 0,
                });
                meta.image_name = img_name;
                if let Some(win) = VIEW_TO_WINDOW
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied())
                {
                    mark_window_dirty(win);
                }
            }
            core::ptr::null_mut()
        }
        "setToolTip:" | "setAccessibilityLabel:" => {
            if let Some(tip) = cf::read_cf_string(a1) {
                if !tip.is_empty() && !self_obj.is_null() {
                    VIEW_TOOLTIPS
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(self_obj as usize, tip.clone());
                    let mut guard = NIB_VIEW_META.lock().unwrap();
                    let map = guard.get_or_insert_with(HashMap::new);
                    let meta = map.entry(self_obj as usize).or_insert_with(|| NibViewMeta {
                        kind: crate::nib::NibViewKind::Button,
                        class_name: "NSButton".to_string(),
                        title: String::new(),
                        image_name: String::new(),
                        bordered: true,
                        is_default: false,
                        is_vertical: false,
                        segments: Vec::new(),
                        columns: Vec::new(),
                        font_size: 0.0,
                        alignment: 4,
                        action: 0,
                        target: 0,
                    });
                    if meta.title.is_empty() {
                        meta.title = tip;
                    }
                }
            }
            core::ptr::null_mut()
        }
        "toolTip" | "accessibilityLabel" => {
            if let Some(tip) = VIEW_TOOLTIPS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).cloned())
            {
                cf::create_cf_string_from_str(&tip)
            } else {
                core::ptr::null_mut()
            }
        }
        "stringValue" => {
            if let Some(t) = NIB_VIEW_META
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).map(|md| md.title.clone()))
            {
                cf::create_cf_string_from_str(&t)
            } else if let Some(s) = ATTRIBUTED_STRINGS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).cloned())
            {
                cf::create_cf_string_from_str(&s)
            } else if let Some(s) = cf::read_cf_string(self_obj) {
                cf::create_cf_string_from_str(&s)
            } else {
                let mut n: i64 = 0;
                if cf::cf_number_get_value(self_obj, 4, (&raw mut n) as *mut c_void) != 0 {
                    cf::create_cf_string_from_str(&n.to_string())
                } else {
                    let mut d: f64 = 0.0;
                    if cf::cf_number_get_value(self_obj, 13, (&raw mut d) as *mut c_void) != 0 {
                        cf::create_cf_string_from_str(&format!("{d}"))
                    } else {
                        cf::create_cf_string_from_str("")
                    }
                }
            }
        }
        "setStringValue:" | "setPlaceholderString:" | "setAttributedStringValue:" | "setObjectValue:" => {
            let sname_cur = sel_str(sel);
            let val = if sname_cur == "setAttributedStringValue:" {
                ATTRIBUTED_STRINGS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(a1 as usize)).cloned())
                    .or_else(|| cf::read_cf_string(a1))
                    .unwrap_or_default()
            } else {
                cf::read_cf_string(a1).unwrap_or_else(|| {
                    ATTRIBUTED_STRINGS
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&(a1 as usize)).cloned())
                        .or_else(|| read_ns_number_f64(a1).map(|v| {
                            if v.fract() == 0.0 { format!("{}", v as i64) } else { format!("{v}") }
                        }))
                        .unwrap_or_default()
                })
            };
            let val = val.trim_end_matches('\0').to_string();

            if sname_cur == "setPlaceholderString:" {
                TEXT_PLACEHOLDERS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, val.clone());
            }
            {
                let mut guard = NIB_VIEW_META.lock().unwrap();
                let map = guard.get_or_insert_with(HashMap::new);
                let meta = map.entry(self_obj as usize).or_insert_with(|| NibViewMeta {
                    kind: crate::nib::NibViewKind::Label,
                    class_name: "NSTextField".to_string(),
                    title: String::new(),
                    image_name: String::new(),
                    bordered: false,
                    is_default: false,
                    is_vertical: false,
                    segments: Vec::new(),
                    columns: Vec::new(),
                    font_size: 0.0,
                    alignment: 4,
                    action: 0,
                    target: 0,
                });
                if sname_cur == "setPlaceholderString:" {
                    if meta.title.is_empty() && !val.is_empty() {
                        meta.title = val;
                    }
                } else if !val.is_empty() || sname_cur == "setStringValue:" {
                    meta.title = val;
                }
            }
            if let Some(win) = VIEW_TO_WINDOW
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
            {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "title" => {
            if is_ns_menu(self_obj) {
                let t = menubar::menu_title(self_obj as usize);
                cf::create_cf_string_from_str(&t)
            } else if is_ns_menu_item(self_obj) {
                let t = menubar::item_title(self_obj as usize);
                cf::create_cf_string_from_str(&t)
            } else {
                empty_cf_string()
            }
        }
        "setContentView:" => {
            let old_cv = WINDOW_VIEWS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, a1 as usize);
            if let Some(prev) = old_cv {
                if prev != 0 && prev != a1 as usize {
                    detach_subtree_from_window(prev);
                }
            }
            if !a1.is_null() {
                let win_frame_opt = WINDOW_FRAMES
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied());
                if let Some(wf) = win_frame_opt {
                    WINDOW_FRAMES
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(
                            a1 as usize,
                            darwin_gui::coregraphics::CGRect {
                                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                                size: wf.size,
                            },
                        );
                }
                attach_subtree_to_window(a1 as usize, self_obj as usize);
            }
            let vis = WINDOW_VISIBLE
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                == Some(true);
            if vis {
                mark_window_dirty(self_obj as usize);
            }
            core::ptr::null_mut()
        }
        "setDataSource:" => {
            TABLE_DATASOURCES
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "dataSource" => TABLE_DATASOURCES
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(self_obj as usize)).copied())
            .unwrap_or(0) as *mut c_void,
        "setIdentifier:" => {
            if let Some(id) = cf::read_cf_string(a1) {
                VIEW_IDENTIFIERS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, id);
            }
            core::ptr::null_mut()
        }
        "identifier" => {
            if let Some(id) = VIEW_IDENTIFIERS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).cloned())
            {
                cf::create_cf_string_from_str(&id)
            } else {
                core::ptr::null_mut()
            }
        }
        "setTextField:" => {
            CELL_TEXT_FIELDS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "textField" | "bigLabel" | "nameField" => CELL_TEXT_FIELDS
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(self_obj as usize)).copied())
            .unwrap_or(0) as *mut c_void,
        "addItemWithTitle:" => {
            let title = cf::read_cf_string(a1).unwrap_or_default();
            let mut g = POPUP_ITEMS.lock().unwrap();
            let list = g.get_or_insert_with(HashMap::new).entry(self_obj as usize).or_default();
            let first = list.is_empty();
            list.push((title.clone(), list.len() as isize));
            drop(g);
            if first && !title.is_empty() {
                POPUP_SELECTED.lock().unwrap().get_or_insert_with(HashMap::new).insert(self_obj as usize, 0);
                if let Some(m) = NIB_VIEW_META.lock().unwrap().as_mut().and_then(|mp| mp.get_mut(&(self_obj as usize))) {
                    m.title = title;
                }
            }
            core::ptr::null_mut()
        }
        "addItemsWithTitles:" => {
            if !a1.is_null() {
                let n = cf::cf_array_get_count(a1).max(0);
                let sel_add = sel_register_name(c"addItemWithTitle:".as_ptr());
                for i in 0..n {
                    let v = cf::cf_array_get_value_at_index(a1, i) as *mut c_void;
                    let _ = msg_send1(self_obj, sel_add, v);
                }
            }
            core::ptr::null_mut()
        }
        "selectItemAtIndex:" => {
            let idx = a1 as usize;
            let title = POPUP_ITEMS.lock().unwrap().as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .and_then(|v| v.get(idx))
                .map(|(t, _)| t.clone())
                .or_else(|| {
                    let mp = VIEW_MENUS.lock().unwrap().as_ref().and_then(|m| m.get(&(self_obj as usize)).copied())?;
                    let items = menubar::menu_items(mp);
                    items.get(idx).map(|&ip| menubar::item_title(ip))
                });
            if let Some(t) = title {
                POPUP_SELECTED.lock().unwrap().get_or_insert_with(HashMap::new).insert(self_obj as usize, idx);
                if let Some(m) = NIB_VIEW_META.lock().unwrap().as_mut().and_then(|mp| mp.get_mut(&(self_obj as usize))) {
                    m.title = t;
                }
            }
            core::ptr::null_mut()
        }
        "selectItem:" => {
            if !a1.is_null() {
                let want_ptr = a1 as usize;
                let t = menubar::item_title(want_ptr);
                if let Some(mp) = VIEW_MENUS.lock().unwrap().as_ref().and_then(|m| m.get(&(self_obj as usize)).copied()) {
                    let items = menubar::menu_items(mp);
                    if let Some(idx) = items.iter().position(|&ip| ip == want_ptr) {
                        POPUP_SELECTED.lock().unwrap().get_or_insert_with(HashMap::new).insert(self_obj as usize, idx);
                    }
                }
                if !t.is_empty() {
                    if let Some(m) = NIB_VIEW_META.lock().unwrap().as_mut().and_then(|mp| mp.get_mut(&(self_obj as usize))) {
                        m.title = t;
                    }
                }
            }
            core::ptr::null_mut()
        }
        "selectItemWithRepresentedObject:" => {
            let idx_sel = sel_register_name(c"indexOfItemWithRepresentedObject:".as_ptr());
            let idx = msg_send1(self_obj, idx_sel, a1) as isize;
            if idx >= 0 {
                let sel_at = sel_register_name(c"selectItemAtIndex:".as_ptr());
                let _ = msg_send1(self_obj, sel_at, idx as *mut c_void);
            }
            core::ptr::null_mut()
        }
        "selectItemWithTitle:" => {
            let want = cf::read_cf_string(a1).unwrap_or_default();
            let found = POPUP_ITEMS.lock().unwrap().as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .and_then(|v| v.iter().position(|(t, _)| t == &want));
            if let Some(idx) = found {
                POPUP_SELECTED.lock().unwrap().get_or_insert_with(HashMap::new).insert(self_obj as usize, idx);
                if let Some(m) = NIB_VIEW_META.lock().unwrap().as_mut().and_then(|mp| mp.get_mut(&(self_obj as usize))) {
                    m.title = want;
                }
            }
            core::ptr::null_mut()
        }
        "selectItemWithTag:" => {
            let want = a1 as isize;
            let found = POPUP_ITEMS.lock().unwrap().as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .and_then(|v| v.iter().enumerate().find(|(_, (_, tag))| *tag == want).map(|(i, (t, _))| (i, t.clone())));
            if let Some((idx, t)) = found {
                POPUP_SELECTED.lock().unwrap().get_or_insert_with(HashMap::new).insert(self_obj as usize, idx);
                if let Some(m) = NIB_VIEW_META.lock().unwrap().as_mut().and_then(|mp| mp.get_mut(&(self_obj as usize))) {
                    m.title = t;
                }
            }
            core::ptr::null_mut()
        }
        "indexOfSelectedItem" => {
            POPUP_SELECTED.lock().unwrap().as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                .unwrap_or(0) as *mut c_void
        }
        "titleOfSelectedItem" => {
            let idx = POPUP_SELECTED.lock().unwrap().as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                .unwrap_or(0);
            let t = POPUP_ITEMS.lock().unwrap().as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .and_then(|v| v.get(idx))
                .map(|(t, _)| t.clone())
                .unwrap_or_default();
            cf::create_cf_string_from_str(&t)
        }
        "smallLabel" => CELL_SMALL_LABELS
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(self_obj as usize)).copied())
            .unwrap_or(0) as *mut c_void,
        "setImageView:" => {
            CELL_IMAGE_VIEWS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "imageView" => CELL_IMAGE_VIEWS
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(self_obj as usize)).copied())
            .unwrap_or(0) as *mut c_void,
        "numberOfRows" => TABLE_ROW_COUNT
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(self_obj as usize)).copied())
            .unwrap_or(0) as *mut c_void,
        "clickedRow" => {
            let r = TABLE_CLICKED_ROW
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                .or_else(|| {
                    TABLE_SELECTED_ROW
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&(self_obj as usize)).copied())
                })
                .unwrap_or(-1);
            r as *mut c_void
        }
        "selectedRow" => {
            let r = TABLE_SELECTED_ROW
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                .unwrap_or(-1);
            (r as usize) as *mut c_void
        }
        "selectedRowIndexes" => {
            let existing = TABLE_SELECTED_INDEX_SETS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied());
            if let Some(iset) = existing {
                iset as *mut c_void
            } else {
                let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
                let sel_row = TABLE_SELECTED_ROW
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied())
                    .unwrap_or(-1);
                let vals = if sel_row >= 0 { vec![sel_row as usize] } else { Vec::new() };
                INDEX_SETS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(obj as usize, vals);
                obj
            }
        }
        "selectRowIndexes:byExtendingSelection:" => {
            let extend = (a2 & 0xff) != 0;
            let new_vals = INDEX_SETS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(a1 as usize)).cloned())
                .unwrap_or_default();
            let merged: Vec<usize> = if extend {
                let prev_iset = TABLE_SELECTED_INDEX_SETS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied());
                let mut cur = prev_iset
                    .and_then(|p| INDEX_SETS.lock().unwrap().as_ref().and_then(|m| m.get(&p).cloned()))
                    .unwrap_or_default();
                for v in new_vals {
                    if let Err(pos) = cur.binary_search(&v) {
                        cur.insert(pos, v);
                    }
                }
                cur
            } else {
                new_vals
            };
            let first_row: isize = merged.first().map(|&r| r as isize).unwrap_or(-1);
            TABLE_SELECTED_ROW
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, first_row);
            let iset = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            INDEX_SETS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(iset as usize, merged);
            TABLE_SELECTED_INDEX_SETS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, iset as usize);
            let depth = SELECT_ROW_DEPTH.with(|d| d.get());
            if depth < 3 {
                SELECT_ROW_DEPTH.with(|d| d.set(depth + 1));
                let is_outline = OUTLINE_ROW_ITEMS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .is_some_and(|m| m.contains_key(&(self_obj as usize)))
                    || NIB_VIEW_META
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&(self_obj as usize)))
                        .is_some_and(|md| md.class_name.contains("OutlineView"));
                notify_table_selection_changed(self_obj as usize, is_outline);
                if let Some(win) = VIEW_TO_WINDOW
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied())
                {
                    mark_window_dirty(win);
                }
                SELECT_ROW_DEPTH.with(|d| d.set(depth));
            }
            core::ptr::null_mut()
        }
        "itemAtRow:" => {
            let row = a1 as usize;
            OUTLINE_ROW_ITEMS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .and_then(|v| v.get(row).copied())
                .unwrap_or(0) as *mut c_void
        }
        "rowForItem:" => {
            let item = a1 as usize;
            let idx = OUTLINE_ROW_ITEMS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .and_then(|v| v.iter().position(|&p| p == item))
                .map(|i| i as isize)
                .unwrap_or(-1);
            idx as *mut c_void
        }
        // --- Xcode 27.2 AppKit NSOutlineView.h / NSTableView.h contract methods ---
        "numberOfSelectedRows" => {
            let tv = self_obj as usize;
            let count = TABLE_SELECTED_INDEX_SETS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&tv).copied())
                .and_then(|iset| INDEX_SETS.lock().unwrap().as_ref().and_then(|m| m.get(&iset).map(|v| v.len())))
                .unwrap_or_else(|| {
                    let sr = TABLE_SELECTED_ROW
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&tv).copied())
                        .unwrap_or(-1);
                    if sr >= 0 { 1 } else { 0 }
                });
            count as *mut c_void
        }
        "isRowSelected:" => {
            let tv = self_obj as usize;
            let row = a1 as usize;
            let selected = TABLE_SELECTED_INDEX_SETS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&tv).copied())
                .and_then(|iset| INDEX_SETS.lock().unwrap().as_ref().and_then(|m| m.get(&iset).map(|v| v.contains(&row))))
                .unwrap_or_else(|| {
                    TABLE_SELECTED_ROW
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&tv).copied())
                        == Some(row as isize)
                });
            (if selected { 1usize } else { 0usize }) as *mut c_void
        }
        "deselectAll:" => {
            let tv = self_obj as usize;
            TABLE_SELECTED_ROW.lock().unwrap().get_or_insert_with(HashMap::new).insert(tv, -1);
            let iset = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            INDEX_SETS.lock().unwrap().get_or_insert_with(HashMap::new).insert(iset as usize, Vec::new());
            TABLE_SELECTED_INDEX_SETS.lock().unwrap().get_or_insert_with(HashMap::new).insert(tv, iset as usize);
            if let Some(win) = VIEW_TO_WINDOW.lock().unwrap().as_ref().and_then(|m| m.get(&tv).copied()) {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "deselectRow:" => {
            let tv = self_obj as usize;
            let row = a1 as usize;
            let prev_iset = TABLE_SELECTED_INDEX_SETS.lock().unwrap().as_ref().and_then(|m| m.get(&tv).copied());
            let mut cur = prev_iset
                .and_then(|p| INDEX_SETS.lock().unwrap().as_ref().and_then(|m| m.get(&p).cloned()))
                .unwrap_or_default();
            cur.retain(|&r| r != row);
            let first = cur.first().map(|&r| r as isize).unwrap_or(-1);
            TABLE_SELECTED_ROW.lock().unwrap().get_or_insert_with(HashMap::new).insert(tv, first);
            let iset = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            INDEX_SETS.lock().unwrap().get_or_insert_with(HashMap::new).insert(iset as usize, cur);
            TABLE_SELECTED_INDEX_SETS.lock().unwrap().get_or_insert_with(HashMap::new).insert(tv, iset as usize);
            if let Some(win) = VIEW_TO_WINDOW.lock().unwrap().as_ref().and_then(|m| m.get(&tv).copied()) {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "levelForItem:" | "levelForRow:" => 0usize as *mut c_void,
        "parentForItem:" => core::ptr::null_mut(),
        "childIndexForItem:" => {
            let item = a1 as usize;
            let idx = OUTLINE_ROW_ITEMS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .and_then(|v| v.iter().position(|&p| p == item))
                .map(|i| i as isize)
                .unwrap_or(-1);
            idx as *mut c_void
        }
        "isItemExpanded:" => {
            let tv = self_obj as usize;
            let item = a1 as usize;
            let exp = OUTLINE_EXPANDED_ITEMS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&tv))
                .is_some_and(|set| set.contains(&item));
            (if exp { 1usize } else { 0usize }) as *mut c_void
        }
        "expandItem:" | "expandItem:expandChildren:" => {
            let tv = self_obj as usize;
            let item = a1 as usize;
            if item != 0 {
                OUTLINE_EXPANDED_ITEMS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .entry(tv)
                    .or_default()
                    .insert(item);
                post_ns_notification("NSOutlineViewItemDidExpandNotification", self_obj);
                reload_outline_view_rows(tv);
                if let Some(win) = VIEW_TO_WINDOW.lock().unwrap().as_ref().and_then(|m| m.get(&tv).copied()) {
                    mark_window_dirty(win);
                }
            }
            core::ptr::null_mut()
        }
        "collapseItem:" | "collapseItem:collapseChildren:" => {
            let tv = self_obj as usize;
            let item = a1 as usize;
            if item != 0 {
                if let Some(set) = OUTLINE_EXPANDED_ITEMS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&tv)) {
                    set.remove(&item);
                }
                post_ns_notification("NSOutlineViewItemDidCollapseNotification", self_obj);
                reload_outline_view_rows(tv);
                if let Some(win) = VIEW_TO_WINDOW.lock().unwrap().as_ref().and_then(|m| m.get(&tv).copied()) {
                    mark_window_dirty(win);
                }
            }
            core::ptr::null_mut()
        }
        "numberOfColumns" => {
            let n = NIB_VIEW_META
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).map(|md| md.columns.len()))
                .unwrap_or(0);
            n.max(1) as *mut c_void
        }
        "tableColumns" => {
            let existing: Option<Vec<*const c_void>> = TABLE_COLUMN_OBJS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .map(|v| v.iter().map(|(p, _, _, _)| *p as *const c_void).collect());
            if let Some(cols) = existing {
                cf::cf_array_create(core::ptr::null(), cols.as_ptr(), cols.len() as isize, core::ptr::null())
            } else {
                let n = NIB_VIEW_META
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).map(|md| md.columns.len()))
                    .unwrap_or(0);
                let mut cols: Vec<*const c_void> = Vec::with_capacity(n);
                for _ in 0..n {
                    cols.push(objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void) as *const c_void);
                }
                cf::cf_array_create(core::ptr::null(), cols.as_ptr(), cols.len() as isize, core::ptr::null())
            }
        }
        "columnWithIdentifier:" => {
            let id = cf::read_cf_string(a1).unwrap_or_default();
            let idx = TABLE_COLUMN_OBJS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .and_then(|v| {
                    v.iter()
                        .position(|(_, cid, title, _)| cid == &id || title.eq_ignore_ascii_case(&id))
                })
                .or_else(|| {
                    NIB_VIEW_META
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&(self_obj as usize)))
                        .and_then(|md| md.columns.iter().position(|(t, _)| t.eq_ignore_ascii_case(&id)))
                })
                .map(|i| i as isize)
                .unwrap_or(-1);
            idx as *mut c_void
        }
        "rowViewAtRow:makeIfNecessary:" | "viewAtColumn:row:makeIfNecessary:" => {
            objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void)
        }
        "beginUpdates" => core::ptr::null_mut(),
        "endUpdates"
        | "noteNumberOfRowsChanged"
        | "reloadDataForRowIndexes:columnIndexes:"
        | "insertRowsAtIndexes:withAnimation:"
        | "removeRowsAtIndexes:withAnimation:"
        | "moveRowAtIndex:toIndex:" => {
            let tv = self_obj as usize;
            if !reload_outline_view_rows(tv) {
                let has_ds = TABLE_DATASOURCES
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&tv).copied())
                    .unwrap_or(0) != 0;
                if has_ds {
                    let _ = msg_send0(self_obj, c"reloadData");
                }
            }
            if let Some(win) = VIEW_TO_WINDOW.lock().unwrap().as_ref().and_then(|m| m.get(&tv).copied()) {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "reloadItem:" | "reloadItem:reloadChildren:" | "insertItemsAtIndexes:inParent:withAnimation:" | "removeItemsAtIndexes:inParent:withAnimation:" | "moveItemAtIndex:inParent:toIndex:inParent:" => {
            let tv = self_obj as usize;
            reload_outline_view_rows(tv);
            if let Some(win) = VIEW_TO_WINDOW
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&tv).copied())
            {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "font" => (&raw const OBJC_CLASS_NSFONT) as *mut c_void,
        "makeViewWithIdentifier:owner:" => {
            let id = cf::read_cf_string(a1).unwrap_or_default();
            let mapped_cls_name = if id == "AuditionOutputCellView" {
                "AuditionCellView"
            } else {
                id.as_str()
            };
            let cell_cls = CString::new(mapped_cls_name)
                .ok()
                .map(|c| objc_look_up_class(c.as_ptr()) as *mut c_void)
                .filter(|p| !p.is_null())
                .unwrap_or_else(|| (&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
            let cell = objc_alloc(cell_cls);
            if !cell.is_null() {
                let tf = objc_alloc((&raw const OBJC_CLASS_NSTEXTFIELD) as *mut c_void);
                if !tf.is_null() {
                    NIB_VIEW_META
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(
                            tf as usize,
                            NibViewMeta {
                                kind: crate::nib::NibViewKind::Label,
                                class_name: "NSTextField".to_string(),
                                title: String::new(),
                                image_name: String::new(),
                                bordered: false,
                                is_default: false,
                                is_vertical: false,
                                segments: Vec::new(),
                                columns: Vec::new(),
                                font_size: 0.0,
                                alignment: 4,
                                action: 0,
                                target: 0,
                            },
                        );
                    CELL_TEXT_FIELDS
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(cell as usize, tf as usize);
                }
                let low_id = id.to_ascii_lowercase();
                if low_id.contains("device") || low_id.contains("popup") || low_id.contains("auditionoutput") || low_id.contains("interface") || (low_id.contains("type") && low_id.contains("cell")) {
                    let pop_cls = if low_id.contains("auditionoutput") {
                        let c = objc_look_up_class(c"AuditionPopUpButton".as_ptr()) as *mut c_void;
                        if !c.is_null() { c } else { (&raw const OBJC_CLASS_NSPOPUPBUTTON) as *mut c_void }
                    } else {
                        (&raw const OBJC_CLASS_NSPOPUPBUTTON) as *mut c_void
                    };
                    let pop = objc_alloc(pop_cls);
                    if !pop.is_null() {
                        NIB_VIEW_META
                            .lock()
                            .unwrap()
                            .get_or_insert_with(HashMap::new)
                            .insert(
                                pop as usize,
                                NibViewMeta {
                                    kind: crate::nib::NibViewKind::Button,
                                    class_name: if low_id.contains("auditionoutput") { "AuditionPopUpButton".to_string() } else { "NSPopUpButton".to_string() },
                                    title: String::new(),
                                    image_name: String::new(),
                                    bordered: true,
                                    is_default: false,
                                    is_vertical: false,
                                    segments: Vec::new(),
                                    columns: Vec::new(),
                                    font_size: 0.0,
                                    alignment: 0,
                                    action: 0,
                                    target: 0,
                                },
                            );
                        let pmenu = objc_alloc((&raw const OBJC_CLASS_NSMENU) as *mut c_void);
                        if !pmenu.is_null() {
                            menubar::register_menu(pmenu as usize, "");
                            VIEW_MENUS
                                .lock()
                                .unwrap()
                                .get_or_insert_with(HashMap::new)
                                .insert(pop as usize, pmenu as usize);
                        }
                        add_subview_impl(cell as usize, pop as usize, None);
                        if low_id.contains("auditionoutput") {
                            let _ = msg_send1(cell, sel_register_name(c"setAuditionOutputPopupButton:".as_ptr()), pop);
                            if !tf.is_null() {
                                let _ = msg_send1(cell, sel_register_name(c"setPopupLabel:".as_ptr()), tf);
                            }
                            let edit_b = objc_alloc((&raw const OBJC_CLASS_NSBUTTON) as *mut c_void);
                            let mon_b = objc_alloc((&raw const OBJC_CLASS_NSBUTTON) as *mut c_void);
                            if !edit_b.is_null() {
                                let _ = msg_send1(cell, sel_register_name(c"setEditButton:".as_ptr()), edit_b);
                            }
                            if !mon_b.is_null() {
                                let _ = msg_send1(cell, sel_register_name(c"setOpenMonitorsButton:".as_ptr()), mon_b);
                            }
                        }
                    }
                }
                let sm = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
                if !sm.is_null() {
                    CELL_SMALL_LABELS
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(cell as usize, sm as usize);
                }
                if !id.is_empty() {
                    VIEW_IDENTIFIERS
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(cell as usize, id);
                }
            }
            cell
        }
        "reloadData" => {
            let tv = self_obj as usize;
            let _ = reload_outline_view_rows(tv);
            let ds = TABLE_DATASOURCES
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&tv).copied())
                .unwrap_or(0);
            let del = WINDOW_DELEGATES
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&tv).copied())
                .filter(|&d| d != 0)
                .unwrap_or(ds);
            if ds != 0 {
                let num_sel = sel_register_name(c"numberOfRowsInTableView:".as_ptr());
                let num_imp = resolve_macho_imp(ds as *mut c_void, num_sel);
                if num_imp != 0 {
                    let nf: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> isize =
                        unsafe { core::mem::transmute(num_imp) };
                    let count = nf(ds as *mut c_void, num_sel, self_obj).clamp(0, 64) as usize;
                    TABLE_ROW_COUNT
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(tv, count);
                    let mut rows_out = Vec::with_capacity(count);
                    let mut cell_rows_out: Vec<Vec<String>> = Vec::with_capacity(count);
                    let col_objs: Vec<usize> = TABLE_COLUMN_OBJS
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&tv))
                        .map(|v| v.iter().map(|(p, _, _, _)| *p).collect())
                        .unwrap_or_default();
                    let vft_sel = sel_register_name(c"tableView:viewForTableColumn:row:".as_ptr());
                    let vft_imp = if del != 0 {
                        resolve_macho_imp(del as *mut c_void, vft_sel)
                    } else {
                        0
                    };
                    let ov_sel = sel_register_name(c"tableView:objectValueForTableColumn:row:".as_ptr());
                    let ov_imp = resolve_macho_imp(ds as *mut c_void, ov_sel);
                    let extract_cell_text = |cell: *mut c_void| -> String {
                        if cell.is_null() {
                            return String::new();
                        }
                        let c_addr = cell as usize;
                        let subs_first: Vec<usize> = VIEW_SUBVIEWS
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|m| m.get(&c_addr).cloned())
                            .unwrap_or_default();
                        for sub in &subs_first {
                            let is_pop = NIB_VIEW_META
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|mp| mp.get(sub))
                                .is_some_and(|m| m.class_name.contains("PopUpButton"));
                            if is_pop {
                                if let Some(t) = NIB_VIEW_META
                                    .lock()
                                    .unwrap()
                                    .as_ref()
                                    .and_then(|mp| mp.get(sub).map(|m| m.title.clone()))
                                    .filter(|s| !s.is_empty())
                                {
                                    return format!("{t}  ▾");
                                }
                                let sel_idx = POPUP_SELECTED
                                    .lock()
                                    .unwrap()
                                    .as_ref()
                                    .and_then(|m| m.get(sub).copied())
                                    .unwrap_or(0);
                                if let Some(mp) = VIEW_MENUS
                                    .lock()
                                    .unwrap()
                                    .as_ref()
                                    .and_then(|m| m.get(sub).copied())
                                    .filter(|&p| p != 0)
                                {
                                    let items = menubar::menu_items(mp);
                                    if let Some(&ip) = items.get(sel_idx).or_else(|| items.first()) {
                                        let t = menubar::item_title(ip);
                                        if !t.is_empty() {
                                            return format!("{t}  ▾");
                                        }
                                    }
                                }
                            }
                        }
                        let tf = CELL_TEXT_FIELDS
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|m| m.get(&c_addr).copied())
                            .unwrap_or(0);
                        if tf != 0 {
                            if let Some(t) = NIB_VIEW_META
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|mp| mp.get(&tf).map(|m| m.title.clone()))
                                .filter(|s| !s.is_empty())
                            {
                                return t;
                            }
                        }
                        if let Some(t) = NIB_VIEW_META
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|mp| mp.get(&c_addr).map(|m| m.title.clone()))
                            .filter(|s| !s.is_empty())
                        {
                            return t;
                        }
                        let subs: Vec<usize> = VIEW_SUBVIEWS
                            .lock()
                            .unwrap()
                            .as_ref()
                            .and_then(|m| m.get(&c_addr).cloned())
                            .unwrap_or_default();
                        for sub in subs {
                            if let Some(t) = NIB_VIEW_META
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|mp| mp.get(&sub).map(|m| m.title.clone()))
                                .filter(|s| !s.is_empty())
                            {
                                return t;
                            }
                            let sel_idx = POPUP_SELECTED
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|m| m.get(&sub).copied())
                                .unwrap_or(0);
                            if let Some(t) = POPUP_ITEMS
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|m| m.get(&sub).and_then(|v| v.get(sel_idx)).map(|(s, _)| s.clone()))
                                .filter(|s| !s.is_empty())
                            {
                                return t;
                            }
                            if let Some(mp) = VIEW_MENUS
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|m| m.get(&sub).copied())
                                .filter(|&p| p != 0)
                            {
                                let items = menubar::menu_items(mp);
                                if let Some(&ip) = items.get(sel_idx).or_else(|| items.first()) {
                                    let t = menubar::item_title(ip);
                                    if !t.is_empty() {
                                        return t;
                                    }
                                }
                            }
                        }
                        String::new()
                    };
                    for row in 0..count {
                        let mut label = String::new();
                        let mut row_cols: Vec<String> = Vec::new();
                        if vft_imp != 0 {
                            let vf: extern "C" fn(
                                *mut c_void,
                                *const c_char,
                                *mut c_void,
                                *mut c_void,
                                isize,
                            ) -> *mut c_void = unsafe { core::mem::transmute(vft_imp) };
                            if col_objs.len() >= 2 {
                                for &col_ptr in &col_objs {
                                    let cell = vf(del as *mut c_void, vft_sel, self_obj, col_ptr as *mut c_void, row as isize);
                                    let txt = extract_cell_text(cell);
                                    if label.is_empty() && !txt.is_empty() {
                                        label = txt.clone();
                                    }
                                    row_cols.push(txt);
                                }
                            } else {
                                let col_arg = col_objs.first().copied().unwrap_or(0) as *mut c_void;
                                let cell = vf(del as *mut c_void, vft_sel, self_obj, col_arg, row as isize);
                                label = extract_cell_text(cell);
                                if !label.is_empty() {
                                    row_cols.push(label.clone());
                                }
                            }
                        } else if ov_imp != 0 {
                            let of: extern "C" fn(
                                *mut c_void,
                                *const c_char,
                                *mut c_void,
                                *mut c_void,
                                isize,
                            ) -> *mut c_void = unsafe { core::mem::transmute(ov_imp) };
                            if col_objs.len() >= 2 {
                                for &col_ptr in &col_objs {
                                    let val = of(ds as *mut c_void, ov_sel, self_obj, col_ptr as *mut c_void, row as isize);
                                    let txt = if !val.is_null() { cf::read_cf_string(val).unwrap_or_default() } else { String::new() };
                                    if label.is_empty() && !txt.is_empty() {
                                        label = txt.clone();
                                    }
                                    row_cols.push(txt);
                                }
                            } else {
                                let col_arg = col_objs.first().copied().unwrap_or(0) as *mut c_void;
                                let val = of(ds as *mut c_void, ov_sel, self_obj, col_arg, row as isize);
                                if !val.is_null() {
                                    label = cf::read_cf_string(val).unwrap_or_default();
                                }
                            }
                        }
                        rows_out.push(label);
                        cell_rows_out.push(row_cols);
                    }
                    TABLE_ROW_TEXTS
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(tv, rows_out);
                    TABLE_CELL_ROWS
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(tv, cell_rows_out);
                }
            }
            if let Some(win) = VIEW_TO_WINDOW
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&tv).copied())
            {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "imageNamed:" => {
            let name = cf::read_cf_string(a1).unwrap_or_default();
            let img = objc_alloc((&raw const OBJC_CLASS_NSIMAGE) as *mut c_void);
            if !img.is_null() && !name.is_empty() {
                NSIMAGE_NAMES
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(img as usize, name);
            }
            img
        }
        "setPosition:ofDividerAtIndex:" => {
            let pos = if xmm0.is_finite() { xmm0 } else { 0.0 };
            let idx = a1 as isize;
            let sv = self_obj as usize;
            SPLIT_DIVIDER_POS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert((sv, idx), pos);
            let is_vert = NIB_VIEW_META
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&sv))
                .is_some_and(|m| m.is_vertical);
            let sv_size = WINDOW_FRAMES
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&sv).copied())
                .map(|r| r.size);
            let visible: Vec<usize> = {
                let kids = VIEW_SUBVIEWS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&sv).cloned())
                    .unwrap_or_default();
                let hid = VIEW_HIDDEN.lock().unwrap();
                kids.into_iter()
                    .filter(|k| !hid.as_ref().and_then(|m| m.get(k).copied()).unwrap_or(false))
                    .collect()
            };
            if let Some(sz) = sv_size {
                if idx >= 0 && (idx as usize) + 1 < visible.len() && sz.width > 1.0 && sz.height > 1.0 {
                    let i = idx as usize;
                    let c0 = visible[i];
                    let c1 = visible[i + 1];
                    let p = pos.clamp(0.0, if is_vert { sz.width } else { sz.height });
                    let mut resized = Vec::new();
                    {
                        let mut g = WINDOW_FRAMES.lock().unwrap();
                        let map = g.get_or_insert_with(HashMap::new);
                        let r0 = map.get(&c0).copied().unwrap_or_default();
                        let r1 = map.get(&c1).copied().unwrap_or_default();
                        if is_vert {
                            let nr0 = darwin_gui::coregraphics::CGRect {
                                origin: darwin_gui::coregraphics::CGPoint { x: r0.origin.x, y: 0.0 },
                                size: darwin_gui::coregraphics::CGSize {
                                    width: (p - r0.origin.x).max(0.0),
                                    height: sz.height,
                                },
                            };
                            let end1 = (r1.origin.x + r1.size.width).max(sz.width);
                            let x1 = (p + 1.0).min(sz.width);
                            let nr1 = darwin_gui::coregraphics::CGRect {
                                origin: darwin_gui::coregraphics::CGPoint { x: x1, y: 0.0 },
                                size: darwin_gui::coregraphics::CGSize {
                                    width: (end1 - x1).max(0.0),
                                    height: sz.height,
                                },
                            };
                            map.insert(c0, nr0);
                            map.insert(c1, nr1);
                            resized.push((c0, r0.size, nr0.size));
                            resized.push((c1, r1.size, nr1.size));
                        } else {
                            let nr0 = darwin_gui::coregraphics::CGRect {
                                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: r0.origin.y },
                                size: darwin_gui::coregraphics::CGSize {
                                    width: sz.width,
                                    height: (p - r0.origin.y).max(0.0),
                                },
                            };
                            let y1 = (p + 1.0).min(sz.height);
                            let nr1 = darwin_gui::coregraphics::CGRect {
                                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: y1 },
                                size: darwin_gui::coregraphics::CGSize {
                                    width: sz.width,
                                    height: (sz.height - y1).max(0.0),
                                },
                            };
                            map.insert(c0, nr0);
                            map.insert(c1, nr1);
                            resized.push((c0, r0.size, nr0.size));
                            resized.push((c1, r1.size, nr1.size));
                        }
                    }
                    for (ch, osz, nsz) in resized {
                        propagate_view_resize(ch, osz, nsz);
                    }
                }
            }
            if let Some(win) = VIEW_TO_WINDOW
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&sv).copied())
            {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "setBordered:" => {
            let b = (a1 as usize & 0xff) != 0;
            if let Some(meta) = NIB_VIEW_META
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.get_mut(&(self_obj as usize)))
            {
                meta.bordered = b;
            }
            core::ptr::null_mut()
        }
        "initWithNibName:bundle:" => {
            if let Some(nib_name) = cf::read_cf_string(a1) {
                if appkit_trace() {
                    eprintln!("[macrun-appkit] initWithNibName: {nib_name:?} (vc=0x{:x})", self_obj as usize);
                }
                VIEW_CTRL_NIBS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, nib_name);
            }
            self_obj
        }
        "nibName" => {
            if let Some(name) = VIEW_CTRL_NIBS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).cloned())
            {
                cf::create_cf_string_from_str(&name)
            } else {
                core::ptr::null_mut()
            }
        }
        "loadView" => {
            ensure_view_controller_loaded(self_obj);
            core::ptr::null_mut()
        }
        "isViewLoaded" => {
            let loaded = VIEW_CTRL_VIEWS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                .unwrap_or(0)
                != 0;
            (if loaded { 1usize } else { 0usize }) as *mut c_void
        }
        "initWithWindowNibName:" => {
            if let Some(nib_name) = cf::read_cf_string(a1) {
                if appkit_trace() {
                    eprintln!("[macrun-appkit] initWithWindowNibName: {nib_name:?} (ctrl=0x{:x})", self_obj as usize);
                }
                WINDOW_CTRL_NIBS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, nib_name);
            }
            self_obj
        }
        "initWithWindowNibName:owner:" => {
            if let Some(nib_name) = cf::read_cf_string(a1) {
                WINDOW_CTRL_NIBS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, nib_name);
            }
            if a2 != 0 {
                WINDOW_CTRL_OWNERS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, a2);
            }
            self_obj
        }
        "sharedDocumentController" => {
            let existing = SHARED_DOC_CONTROLLER.load(Ordering::Acquire);
            if existing != 0 {
                return existing as *mut c_void;
            }
            let inst = msg_send0(objc_alloc(self_obj), c"init");
            if !inst.is_null() {
                let _ = SHARED_DOC_CONTROLLER.compare_exchange(
                    0,
                    inst as usize,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                );
            }
            SHARED_DOC_CONTROLLER.load(Ordering::Acquire) as *mut c_void
        }
        "documents" => {
            let docs: Vec<*const c_void> = OPEN_DOCUMENTS
                .lock()
                .unwrap()
                .iter()
                .map(|&p| p as *const c_void)
                .collect();
            cf::cf_array_create(
                core::ptr::null(),
                if docs.is_empty() { core::ptr::null() } else { docs.as_ptr() },
                docs.len() as isize,
                core::ptr::null(),
            ) as *mut c_void
        }
        "currentDocument" => {
            OPEN_DOCUMENTS
                .lock()
                .unwrap()
                .first()
                .copied()
                .unwrap_or(0) as *mut c_void
        }
        "addDocument:" => {
            if !a1.is_null() {
                let mut docs = OPEN_DOCUMENTS.lock().unwrap();
                if !docs.contains(&(a1 as usize)) {
                    docs.push(a1 as usize);
                }
            }
            core::ptr::null_mut()
        }
        "removeDocument:" => {
            if !a1.is_null() {
                OPEN_DOCUMENTS.lock().unwrap().retain(|&p| p != a1 as usize);
            }
            core::ptr::null_mut()
        }
        "defaultType" => {
            let (ty, _) = default_document_type_and_class();
            let s = ty.as_deref().unwrap_or("Document");
            cf::create_cf_string_from_str(s) as *mut c_void
        }
        "documentClassForType:" => {
            let (_, cls_name) = default_document_type_and_class();
            if let Some(name) = cls_name {
                if let Ok(c) = CString::new(name) {
                    return objc_look_up_class(c.as_ptr()) as *mut c_void;
                }
            }
            core::ptr::null_mut()
        }
        "makeUntitledDocumentOfType:error:" => {
            let cls = msg_send1(self_obj, sel_register_name(c"documentClassForType:".as_ptr()), a1);
            if cls.is_null() {
                return core::ptr::null_mut();
            }
            let raw = objc_alloc(cls);
            if raw.is_null() {
                return core::ptr::null_mut();
            }
            let init_sel = sel_register_name(c"initWithType:error:".as_ptr());
            let doc = msg_send2(raw, init_sel, a1, a2 as *mut c_void);
            if doc.is_null() { raw } else { doc }
        }
        "openUntitledDocumentAndDisplay:error:" => {
            let default_ty = msg_send0(self_obj, c"defaultType");
            let doc = msg_send2(
                self_obj,
                sel_register_name(c"makeUntitledDocumentOfType:error:".as_ptr()),
                default_ty,
                a2 as *mut c_void,
            );
            if !doc.is_null() {
                msg_send1(self_obj, sel_register_name(c"addDocument:".as_ptr()), doc);
                msg_send0(doc, c"makeWindowControllers");
                if !a1.is_null() {
                    msg_send0(doc, c"showWindows");
                }
            }
            doc
        }
        "newDocument:" => {
            msg_send2(
                self_obj,
                sel_register_name(c"openUntitledDocumentAndDisplay:error:".as_ptr()),
                1usize as *mut c_void,
                core::ptr::null_mut(),
            );
            core::ptr::null_mut()
        }
        "initWithType:error:" => {
            let sel = sel_register_name(c"init".as_ptr());
            if resolve_macho_imp(self_obj, sel) != 0 {
                msg_send0(self_obj, c"init")
            } else {
                self_obj
            }
        }
        "addWindowController:" => {
            if !a1.is_null() {
                let mut map = DOC_WINDOW_CONTROLLERS.lock().unwrap();
                let list = map.get_or_insert_with(HashMap::new).entry(self_obj as usize).or_default();
                if !list.contains(&(a1 as usize)) {
                    list.push(a1 as usize);
                }
                drop(map);
                msg_send1(a1, sel_register_name(c"setDocument:".as_ptr()), self_obj);
            }
            core::ptr::null_mut()
        }
        "windowControllers" => {
            let wcs: Vec<*const c_void> = DOC_WINDOW_CONTROLLERS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .map(|v| v.iter().map(|&p| p as *const c_void).collect())
                .unwrap_or_default();
            cf::cf_array_create(
                core::ptr::null(),
                if wcs.is_empty() { core::ptr::null() } else { wcs.as_ptr() },
                wcs.len() as isize,
                core::ptr::null(),
            ) as *mut c_void
        }
        "setDocument:" => {
            WINDOW_CTRL_DOCS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "document" => {
            WINDOW_CTRL_DOCS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                .unwrap_or(0) as *mut c_void
        }
        "makeWindowControllers" => {
            let sel = sel_register_name(c"windowNibName".as_ptr());
            if resolve_macho_imp(self_obj, sel) != 0 {
                let nib = msg_send0(self_obj, c"windowNibName");
                if !nib.is_null() {
                    let wc_cls = objc_look_up_class(c"NSWindowController".as_ptr()) as *mut c_void;
                    let wc_cls = if wc_cls.is_null() {
                        (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void
                    } else {
                        wc_cls
                    };
                    let wc = msg_send2(
                        objc_alloc(wc_cls),
                        sel_register_name(c"initWithWindowNibName:owner:".as_ptr()),
                        nib,
                        self_obj,
                    );
                    if !wc.is_null() {
                        msg_send1(self_obj, sel_register_name(c"addWindowController:".as_ptr()), wc);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "showWindows" => {
            let wcs: Vec<usize> = DOC_WINDOW_CONTROLLERS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).cloned())
                .unwrap_or_default();
            for wc in wcs {
                msg_send1(wc as *mut c_void, sel_register_name(c"showWindow:".as_ptr()), self_obj);
            }
            core::ptr::null_mut()
        }
        "performSelector:withObject:afterDelay:"
        | "performSelector:withObject:afterDelay:inModes:" => {
            if !self_obj.is_null() && !a1.is_null() {
                let delay = if xmm0.is_finite() && xmm0 > 0.0 {
                    xmm0.min(3600.0)
                } else {
                    0.0
                };
                DELAYED_PERFORMS.lock().unwrap().push(DelayedPerform {
                    target: self_obj as usize,
                    sel: a1 as usize,
                    obj: a2,
                    fire_at: std::time::Instant::now() + std::time::Duration::from_secs_f64(delay),
                });
                cf::cf_run_loop_wake_up(cf::cf_run_loop_get_main());
            }
            core::ptr::null_mut()
        }
        "cancelPreviousPerformRequestsWithTarget:selector:object:" => {
            let tgt = a1 as usize;
            let sel_ptr = a2;
            let obj_ptr = a3;
            DELAYED_PERFORMS
                .lock()
                .unwrap()
                .retain(|d| !(d.target == tgt && d.sel == sel_ptr && (obj_ptr == 0 || d.obj == obj_ptr)));
            core::ptr::null_mut()
        }
        "cancelPreviousPerformRequestsWithTarget:" => {
            let tgt = a1 as usize;
            DELAYED_PERFORMS.lock().unwrap().retain(|d| d.target != tgt);
            core::ptr::null_mut()
        }
        "setWindow:" => {
            WINDOW_CTRL_WINDOWS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, a1 as usize);
            if !a1.is_null() {
                WINDOW_TO_CTRL
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(a1 as usize, self_obj as usize);
            }
            core::ptr::null_mut()
        }
        "setWindowController:" => {
            WINDOW_TO_CTRL
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "windowController" => WINDOW_TO_CTRL
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(self_obj as usize)).copied())
            .unwrap_or(0) as *mut c_void,
        "loadWindow" => {
            ensure_window_controller_loaded(self_obj);
            core::ptr::null_mut()
        }
        "showWindow:" => {
            let win = ensure_window_controller_loaded(self_obj);
            if !win.is_null() {
                msg_send1(
                    win,
                    sel_register_name(c"makeKeyAndOrderFront:".as_ptr()),
                    a1,
                );
            }
            core::ptr::null_mut()
        }
        "loadNibNamed:owner:topLevelObjects:" => {
            if let Some(nib_name) = cf::read_cf_string(a1) {
                let res_dir = main_bundle_root().join("Contents/Resources");
                let owner = a2 as *mut c_void;
                let _ = load_main_nib(&res_dir, &nib_name, owner);
                1usize as *mut c_void
            } else {
                core::ptr::null_mut()
            }
        }
        "window" => {
            if is_ns_event(self_obj) {
                unsafe { (*(self_obj as *const NsEventObj)).window }
            } else {
                let from_view = VIEW_TO_WINDOW
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied());
                if let Some(w) = from_view {
                    w as *mut c_void
                } else {
                    ensure_window_controller_loaded(self_obj)
                }
            }
        }
        "type" => {
            if is_ns_event(self_obj) {
                unsafe { (*(self_obj as *const NsEventObj)).event_type as *mut c_void }
            } else {
                core::ptr::null_mut()
            }
        }
        "buttonNumber" => {
            if is_ns_event(self_obj) {
                unsafe { (*(self_obj as *const NsEventObj)).button_number as usize as *mut c_void }
            } else {
                core::ptr::null_mut()
            }
        }
        "clickCount" => {
            if is_ns_event(self_obj) {
                unsafe { (*(self_obj as *const NsEventObj)).click_count as usize as *mut c_void }
            } else {
                1usize as *mut c_void
            }
        }
        "modifierFlags" => {
            if is_ns_event(self_obj) {
                unsafe { (*(self_obj as *const NsEventObj)).modifier_flags as *mut c_void }
            } else {
                CURRENT_MODIFIER_FLAGS.load(Ordering::Relaxed) as *mut c_void
            }
        }
        "pressedMouseButtons" => {
            CURRENT_PRESSED_BUTTONS.load(Ordering::Relaxed) as *mut c_void
        }
        "keyCode" => {
            if is_ns_event(self_obj) {
                unsafe { ((*(self_obj as *const NsEventObj)).key_code as usize) as *mut c_void }
            } else {
                core::ptr::null_mut()
            }
        }
        "characters" | "charactersIgnoringModifiers" => {
            if is_ns_event(self_obj) {
                unsafe { (*(self_obj as *const NsEventObj)).chars_cf }
            } else {
                empty_cf_string()
            }
        }
        "hasPreciseScrollingDeltas" | "isARepeat" | "subtype" => core::ptr::null_mut(),
        "currentEvent" => CURRENT_EVENT.load(Ordering::Acquire) as *mut c_void,
        "pasteboardWithName:" => {
            let name = cf::read_cf_string(a1).unwrap_or_default();
            if name.to_ascii_lowercase().contains("drag") {
                (&raw const NSPASTEBOARD_DRAG_SINGLETON) as *mut c_void
            } else {
                (&raw const NSPASTEBOARD_GENERAL_SINGLETON) as *mut c_void
            }
        }
        "generalPasteboard" => (&raw const NSPASTEBOARD_GENERAL_SINGLETON) as *mut c_void,
        "pasteboardItems" => {
            cf::cf_array_create(core::ptr::null(), core::ptr::null(), 0, core::ptr::null())
        }
        "initWithPasteboardWriter:" | "initWithSize:" => self_obj,
        "setDraggingFrame:contents:" | "registerForDraggedTypes:" | "unregisterDraggedTypes" => {
            core::ptr::null_mut()
        }
        "initWithCGImage:size:" => {
            if !a1.is_null() {
                NSIMAGE_CGIMAGES
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, a1 as usize);
            }
            let w = darwin_gui::coregraphics::cg_image_get_width(a1);
            let h = darwin_gui::coregraphics::cg_image_get_height(a1);
            if w > 0 && h > 0 {
                IMAGE_SIZES
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(
                        self_obj as usize,
                        darwin_gui::coregraphics::CGSize {
                            width: w as f64,
                            height: h as f64,
                        },
                    );
            }
            self_obj
        }
        "initWithIconRef:" => {
            if a1.is_null() {
                return core::ptr::null_mut();
            }
            IMAGE_SIZES
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(
                    self_obj as usize,
                    darwin_gui::coregraphics::CGSize {
                        width: 32.0,
                        height: 32.0,
                    },
                );
            self_obj
        }
        "fontName" => darwin_gui::coretext::ct_font_copy_postscript_name(self_obj),
        "familyName" => darwin_gui::coretext::ct_font_copy_family_name(self_obj),
        "displayName" => darwin_gui::coretext::ct_font_copy_full_name(self_obj),
        "fontDescriptor" => darwin_gui::coretext::ct_font_copy_font_descriptor(self_obj),
        "screenFont" | "printerFont" => self_obj,
        "isFixedPitch" => {
            usize::from(darwin_gui::coretext::nsfont_is_fixed_pitch(self_obj)) as *mut c_void
        }
        "numberOfGlyphs" => 256usize as *mut c_void,
        "sharedFontManager" => (&raw const NSFONTMANAGER_SINGLETON) as *mut c_void,
        "availableFontFamilies" | "availableFonts" => {
            darwin_gui::coretext::ct_font_manager_copy_available_families()
        }
        "availableMembersOfFontFamily:" => {
            cf::cf_array_create(core::ptr::null(), core::ptr::null(), 0, core::ptr::null())
        }
        "convertFont:toHaveTrait:"
        | "convertFont:toNotHaveTrait:"
        | "convertFont:toSize:" => a1,
        "convertWeight:ofFont:" => a2 as *mut c_void,
        "traitsOfFont:" => {
            (darwin_gui::coretext::ct_font_get_symbolic_traits(a1) as usize) as *mut c_void
        }
        "fontWithName:matrix:" => {
            ensure_nsfont_class();
            darwin_gui::coretext::ct_font_create_with_name(a1, 13.0, core::ptr::null())
        }
        "fontWithDescriptor:textTransform:" => {
            ensure_nsfont_class();
            darwin_gui::coretext::ct_font_create_with_font_descriptor(a1, 0.0, core::ptr::null())
        }
        "draggingSourceOperationMask" => ACTIVE_DRAG
            .lock()
            .unwrap()
            .as_ref()
            .map(|d| d.source_op_mask)
            .unwrap_or(0) as *mut c_void,
        "draggingPasteboard" => ACTIVE_DRAG
            .lock()
            .unwrap()
            .as_ref()
            .map(|d| d.pasteboard)
            .unwrap_or((&raw const NSPASTEBOARD_DRAG_SINGLETON) as usize)
            as *mut c_void,
        "draggingSource" => ACTIVE_DRAG
            .lock()
            .unwrap()
            .as_ref()
            .map(|d| d.source_view)
            .unwrap_or(0) as *mut c_void,
        "draggingDestinationWindow" => ACTIVE_DRAG
            .lock()
            .unwrap()
            .as_ref()
            .map(|d| d.current_dest_win)
            .unwrap_or(0) as *mut c_void,
        "draggingSequenceNumber" => ACTIVE_DRAG
            .lock()
            .unwrap()
            .as_ref()
            .map(|d| d.sequence_number)
            .unwrap_or(0) as *mut c_void,
        "beginDraggingSessionWithItems:event:source:" => {
            let src = if a3 != 0 { a3 } else { self_obj as usize };
            let start_win = VIEW_TO_WINDOW
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&src).copied())
                .unwrap_or_else(|| KEY_WINDOW.load(Ordering::Acquire));
            start_drag_session(
                src,
                (&raw const NSPASTEBOARD_DRAG_SINGLETON) as usize,
                start_win,
            )
        }
        "dragImage:at:offset:event:pasteboard:source:slideBack:" => {
            let is_view = VIEW_TO_WINDOW
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|m| m.contains_key(&(self_obj as usize)));
            let (start_win, fallback_src) = if is_view {
                let w = VIEW_TO_WINDOW
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied())
                    .unwrap_or(0);
                (w, self_obj as usize)
            } else {
                let w = self_obj as usize;
                (w, view_for_window(w).unwrap_or(0))
            };
            let src = if a4 != 0 { a4 } else { fallback_src };
            let pb = if a3 != 0 {
                a3
            } else {
                (&raw const NSPASTEBOARD_DRAG_SINGLETON) as usize
            };
            let _session = start_drag_session(src, pb, start_win);
            while ACTIVE_DRAG.lock().unwrap().is_some() && !APP_STOPPED.load(Ordering::Acquire) {
                let xcnt = pump_x11_events();
                let fired = cf::pump_main_runloop();
                flush_dirty_layers();
                if xcnt == 0 && fired == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(8));
                }
            }
            if ACTIVE_DRAG.lock().unwrap().is_some() {
                finish_active_drag(None, true);
            }
            core::ptr::null_mut()
        }
        "setHidden:" => {
            let hide = (a1 as usize & 0xff) != 0;
            if is_ns_menu_item(self_obj) {
                menubar::set_item_hidden(self_obj as usize, hide);
            } else {
                VIEW_HIDDEN
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, hide);
                sync_subtree_gl_hidden(self_obj as usize);
                if let Some(win) = VIEW_TO_WINDOW
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied())
                {
                    mark_window_dirty(win);
                }
            }
            core::ptr::null_mut()
        }
        "isHidden" => {
            if is_ns_menu_item(self_obj) {
                (if menubar::item_hidden(self_obj as usize) {
                    1usize
                } else {
                    0usize
                }) as *mut c_void
            } else {
                let hidden = VIEW_HIDDEN
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied())
                    .unwrap_or(false);
                (if hidden { 1usize } else { 0usize }) as *mut c_void
            }
        }
        "isHiddenOrHasHiddenAncestor" => {
            let hidden = is_view_or_ancestor_hidden(self_obj as usize);
            (if hidden { 1usize } else { 0usize }) as *mut c_void
        }
        "arrowCursor" | "IBeamCursor" | "pointingHandCursor" | "crosshairCursor"
        | "closedHandCursor" | "openHandCursor" | "resizeLeftRightCursor"
        | "resizeUpDownCursor" | "currentCursor" => {
            (&raw const NSCURSOR_SINGLETON) as *mut c_void
        }
        "contentView" => {
            let mut created = false;
            let view = {
                let mut guard = WINDOW_VIEWS.lock().unwrap();
                let map = guard.get_or_insert_with(HashMap::new);
                *map.entry(self_obj as usize).or_insert_with(|| {
                    created = true;
                    objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void) as usize
                })
            };
            if created && view != 0 {
                let win_frame_opt = WINDOW_FRAMES
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied());
                if let Some(wf) = win_frame_opt {
                    WINDOW_FRAMES
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(
                            view,
                            darwin_gui::coregraphics::CGRect {
                                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                                size: wf.size,
                            },
                        );
                }
                VIEW_TO_WINDOW
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(view, self_obj as usize);
            }
            view as *mut c_void
        }
        "beginSheet:completionHandler:" | "beginCriticalSheet:completionHandler:" => {
            if !a1.is_null() {
                if let (Some(swid), Some(pwid)) = (
                    win_id_for_window(a1 as usize),
                    win_id_for_window(self_obj as usize),
                ) {
                    darwin_gui::x11_backend::set_transient_for(swid, pwid);
                }
                WINDOW_VISIBLE
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(a1 as usize, true);
                if let Some(wid) = win_id_for_window(a1 as usize) {
                    darwin_gui::x11_backend::show_window(wid);
                }
                if window_can_become_key(a1 as usize) {
                    set_key_window(a1 as usize);
                }
                mark_window_dirty(a1 as usize);
            }
            core::ptr::null_mut()
        }
        "endSheet:" | "endSheet:returnCode:" => {
            if !a1.is_null() {
                WINDOW_VISIBLE
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(a1 as usize, false);
                if let Some(wid) = win_id_for_window(a1 as usize) {
                    darwin_gui::x11_backend::hide_window(wid);
                }
                if KEY_WINDOW.load(Ordering::Acquire) == a1 as usize {
                    set_key_window(self_obj as usize);
                }
            }
            core::ptr::null_mut()
        }
        "beginModalSessionForWindow:" => {
            if a1.is_null() {
                return core::ptr::null_mut();
            }
            let session_id = NEXT_MODAL_SESSION.fetch_add(1, Ordering::Relaxed);
            MODAL_SESSIONS.lock().unwrap().push((session_id, a1 as usize));
            MODAL_STOPPED.store(false, Ordering::Release);
            attach_transient_parent_if_dialog(a1 as usize);
            WINDOW_VISIBLE
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(a1 as usize, true);
            if let Some(wid) = win_id_for_window(a1 as usize) {
                darwin_gui::x11_backend::show_window(wid);
            }
            set_key_window(a1 as usize);
            mark_window_dirty(a1 as usize);
            session_id as *mut c_void
        }
        "setMessageText:" | "setInformativeText:" | "addButtonWithTitle:" if is_class_named_obj(self_obj, "NSAlert") => {
            let t = cf::read_cf_string(a1).unwrap_or_default();
            let mut g = NS_ALERTS.lock().unwrap();
            let e = g.get_or_insert_with(HashMap::new).entry(self_obj as usize).or_default();
            match sname {
                "setMessageText:" => e.0 = t,
                "setInformativeText:" => e.1 = t,
                _ => e.2.push(t),
            }
            core::ptr::null_mut()
        }
        "messageText" | "informativeText" if is_class_named_obj(self_obj, "NSAlert") => {
            let g = NS_ALERTS.lock().unwrap();
            let e = g.as_ref().and_then(|m| m.get(&(self_obj as usize)));
            let s = e.map(|e| if sname == "messageText" { e.0.clone() } else { e.1.clone() }).unwrap_or_default();
            cf::create_cf_string_from_str(&s)
        }
        "runModal" | "beginSheetModalForWindow:completionHandler:" if is_class_named_obj(self_obj, "NSAlert") => {
            let (msg, info, btns) = NS_ALERTS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).cloned())
                .unwrap_or_default();
            eprintln!("[macrun] NSAlert: {msg:?} — {info:?} buttons={btns:?}");
            const NS_ALERT_FIRST_BUTTON_RETURN: usize = 1000;
            if sname == "beginSheetModalForWindow:completionHandler:" && a2 != 0 {
                #[repr(C)]
                struct Blk { _isa: *const c_void, _f: i32, _r: i32, invoke: usize }
                let b = a2 as *const Blk;
                let inv = unsafe { (*b).invoke };
                if inv != 0 {
                    let f: extern "C" fn(*mut c_void, isize) = unsafe { core::mem::transmute(inv) };
                    f(a2 as *mut c_void, NS_ALERT_FIRST_BUTTON_RETURN as isize);
                }
                return core::ptr::null_mut();
            }
            NS_ALERT_FIRST_BUTTON_RETURN as *mut c_void
        }
        "openPanel" | "savePanel" => {
            let is_save = sname == "savePanel";
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            FILE_PANELS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(
                    obj as usize,
                    FilePanelState {
                        is_save,
                        can_choose_files: true,
                        can_choose_dirs: false,
                        allows_multiple: false,
                        title: if is_save { "Save".into() } else { "Open".into() },
                        name_field: String::new(),
                        urls: Vec::new(),
                    },
                );
            obj
        }
        "setCanChooseFiles:" => {
            if let Some(st) = FILE_PANELS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&(self_obj as usize))) {
                st.can_choose_files = (a1 as usize & 0xff) != 0;
            }
            core::ptr::null_mut()
        }
        "setCanChooseDirectories:" => {
            if let Some(st) = FILE_PANELS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&(self_obj as usize))) {
                st.can_choose_dirs = (a1 as usize & 0xff) != 0;
            }
            core::ptr::null_mut()
        }
        "setAllowsMultipleSelection:" => {
            if let Some(st) = FILE_PANELS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&(self_obj as usize))) {
                st.allows_multiple = (a1 as usize & 0xff) != 0;
            }
            core::ptr::null_mut()
        }
        "setNameFieldStringValue:" => {
            if let Some(st) = FILE_PANELS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&(self_obj as usize))) {
                st.name_field = cf::read_cf_string(a1).unwrap_or_default();
            }
            core::ptr::null_mut()
        }
        "setAllowedFileTypes:" | "setAllowedContentTypes:" | "setPrompt:" | "setMessage:" => {
            core::ptr::null_mut()
        }
        "URLs" => {
            let paths = FILE_PANELS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).map(|st| st.urls.clone()))
                .unwrap_or_default();
            let nsurl_cls = (&raw const OBJC_CLASS_NSURL) as *mut c_void;
            let sel_fu = sel_register_name(c"fileURLWithPath:".as_ptr());
            let mut url_ptrs: Vec<*const c_void> = Vec::with_capacity(paths.len());
            for path in paths {
                let s_cf = cf::create_cf_string_from_str(&path);
                let u = msg_send1(nsurl_cls, sel_fu, s_cf);
                if !u.is_null() {
                    url_ptrs.push(u as *const c_void);
                }
            }
            cf::cf_array_create(core::ptr::null(), url_ptrs.as_ptr(), url_ptrs.len() as isize, core::ptr::null())
        }
        "URL" => {
            let first = FILE_PANELS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).and_then(|st| st.urls.first().cloned()));
            if let Some(path) = first {
                let nsurl_cls = (&raw const OBJC_CLASS_NSURL) as *mut c_void;
                let sel_fu = sel_register_name(c"fileURLWithPath:".as_ptr());
                msg_send1(nsurl_cls, sel_fu, cf::create_cf_string_from_str(&path))
            } else {
                core::ptr::null_mut()
            }
        }
        "runModal" | "beginSheetModalForWindow:completionHandler:" | "beginWithCompletionHandler:" => {
            let panel_opt = FILE_PANELS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).cloned());
            if let Some(st) = panel_opt {
                let chosen = run_linux_file_panel(&st);
                let resp: isize = if chosen.is_empty() { 0 } else { 1 }; // NSModalResponseCancel=0, OK=1
                if let Some(st_mut) = FILE_PANELS.lock().unwrap().as_mut().and_then(|m| m.get_mut(&(self_obj as usize))) {
                    st_mut.urls = chosen;
                }
                let blk = if sname == "beginSheetModalForWindow:completionHandler:" {
                    a2
                } else if sname == "beginWithCompletionHandler:" {
                    a1 as usize
                } else {
                    0
                };
                if blk != 0 && is_valid_ptr(blk) {
                    let inv = unsafe { *((blk + 16) as *const usize) };
                    if inv != 0 {
                        let f: extern "C" fn(*mut c_void, isize) = unsafe { core::mem::transmute(inv) };
                        f(blk as *mut c_void, resp);
                    }
                    return core::ptr::null_mut();
                }
                return (resp as usize) as *mut c_void;
            }
            core::ptr::null_mut()
        }
        "runModalSession:" => {
            let xcnt = pump_x11_events();
            let fired = cf::pump_main_runloop();
            flush_dirty_layers();
            if MODAL_STOPPED.swap(false, Ordering::AcqRel) {
                return MODAL_STOP_CODE.load(Ordering::Acquire) as usize as *mut c_void;
            }
            if xcnt == 0 && fired == 0 {
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
            (-1002isize) as usize as *mut c_void // NSModalResponseContinue
        }
        "endModalSession:" => {
            let sid = a1 as usize;
            MODAL_SESSIONS.lock().unwrap().retain(|&(s, _)| s != sid);
            core::ptr::null_mut()
        }
        "stopModal" => {
            MODAL_STOP_CODE.store(-1000, Ordering::Release);
            MODAL_STOPPED.store(true, Ordering::Release);
            core::ptr::null_mut()
        }
        "stopModalWithCode:" => {
            MODAL_STOP_CODE.store(a1 as isize, Ordering::Release);
            MODAL_STOPPED.store(true, Ordering::Release);
            core::ptr::null_mut()
        }
        "modalWindow" => MODAL_SESSIONS
            .lock()
            .unwrap()
            .last()
            .map(|&(_, w)| w as *mut c_void)
            .unwrap_or(core::ptr::null_mut()),
        "isActive" | "acceptsFirstResponder" | "acceptsFirstMouse:" => 1usize as *mut c_void,
        "canBecomeKeyWindow" | "canBecomeMainWindow" => {
            let mask = window_style_mask(self_obj as usize);
            let ok = (mask & menubar::NS_WINDOW_STYLE_MASK_NONACTIVATING_PANEL) == 0
                && (mask & menubar::NS_WINDOW_STYLE_MASK_TITLED) != 0;
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "isKeyWindow" => {
            let kw = KEY_WINDOW.load(Ordering::Acquire);
            let vis = WINDOW_VISIBLE
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                .unwrap_or(false);
            (if kw == self_obj as usize || (kw == 0 && vis) {
                1usize
            } else {
                0usize
            }) as *mut c_void
        }
        "isMainWindow" => {
            let kw = KEY_WINDOW.load(Ordering::Acquire);
            let vis = WINDOW_VISIBLE
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                .unwrap_or(false);
            let res = kw == self_obj as usize || (kw == 0 && vis);
            if std::env::var_os("MACRUN_TRACE_MENUS").is_some() {
                eprintln!(
                    "[macrun-menus] isMainWindow self={:#x} kw={:#x} vis={} -> {}",
                    self_obj as usize, kw, vis, res
                );
            }
            (if res { 1usize } else { 0usize }) as *mut c_void
        }
        "keyWindow" | "mainWindow" => KEY_WINDOW.load(Ordering::Acquire) as *mut c_void,
        "makeKeyWindow" | "makeMainWindow" => {
            if WINDOW_IDS
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|m| m.contains_key(&(self_obj as usize)))
            {
                set_key_window(self_obj as usize);
            }
            core::ptr::null_mut()
        }
        "raise:format:" | "exceptionWithName:reason:userInfo:" => {
            if std::env::var_os("MACRUN_TRACE_MENUS").is_some() {
                let n = cf::read_cf_string(a1).unwrap_or_default();
                let r = cf::read_cf_string(a2 as *const c_void).unwrap_or_default();
                eprintln!("[macrun-menus] NSException {sname}: name={n:?} reason/fmt={r:?}");
            }
            core::ptr::null_mut()
        }
        "initWithBitmapDataPlanes:pixelsWide:pixelsHigh:bitsPerSample:samplesPerPixel:hasAlpha:isPlanar:colorSpaceName:bytesPerRow:bitsPerPixel:"
        | "initWithBitmapDataPlanes:pixelsWide:pixelsHigh:bitsPerSample:samplesPerPixel:hasAlpha:isPlanar:colorSpaceName:bitmapFormat:bytesPerRow:bitsPerPixel:" => {
            static BITMAP_REPS_INIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
            let _ = BITMAP_REPS_INIT.load(Ordering::Relaxed);
            let w = a2.clamp(1, 4096);
            let h = a3.clamp(1, 4096);
            let bps = a4.clamp(8, 32);
            let bpp = (bps / 8).max(1) * 4;
            let bpr = w * bpp;
            let buf = unsafe { calloc(1, bpr * h + 64) } as usize;
            BITMAP_IMAGE_REPS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(self_obj as usize, (buf, w, h, bpr));
            self_obj
        }
        "bitmapData" => {
            let mut g = BITMAP_IMAGE_REPS.lock().unwrap();
            let map = g.get_or_insert_with(HashMap::new);
            let entry = map.entry(self_obj as usize).or_insert_with(|| {
                let buf = unsafe { calloc(1, 256 * 256 * 4) } as usize;
                (buf, 256, 256, 256 * 4)
            });
            entry.0 as *mut c_void
        }
        "pixelsWide" => BITMAP_IMAGE_REPS
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(self_obj as usize)).map(|e| e.1))
            .unwrap_or(1) as *mut c_void,
        "pixelsHigh" => BITMAP_IMAGE_REPS
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(self_obj as usize)).map(|e| e.2))
            .unwrap_or(1) as *mut c_void,
        "bytesPerRow" => BITMAP_IMAGE_REPS
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(self_obj as usize)).map(|e| e.3))
            .unwrap_or(4) as *mut c_void,
        "UUID" => {
            static NEXT_UUID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            let n = NEXT_UUID.fetch_add(1, Ordering::Relaxed);
            cf::create_cf_string_from_str(&format!("A1B2C3D4-E5F6-4000-8000-{n:012X}"))
        }
        "UUIDString" => {
            if cf::read_cf_string(self_obj).is_some() {
                self_obj
            } else {
                static NEXT_UUID_STR: std::sync::atomic::AtomicU64 =
                    std::sync::atomic::AtomicU64::new(0x10000);
                let n = NEXT_UUID_STR.fetch_add(1, Ordering::Relaxed);
                cf::create_cf_string_from_str(&format!("A1B2C3D4-E5F6-4000-8000-{n:012X}"))
            }
        }
        "makeFirstResponder:" => {
            if !self_obj.is_null() {
                if a1.is_null() {
                    if let Some(m) = WINDOW_FIRST_RESPONDER.lock().unwrap().as_mut() {
                        m.remove(&(self_obj as usize));
                    }
                } else {
                    WINDOW_FIRST_RESPONDER
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(self_obj as usize, a1 as usize);
                }
            }
            1usize as *mut c_void
        }
        "firstResponder" => WINDOW_FIRST_RESPONDER
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(self_obj as usize)).copied())
            .unwrap_or(self_obj as usize) as *mut c_void,
        "addObserverForName:object:queue:usingBlock:" => {
            let token = NEXT_OBSERVER_TOKEN.fetch_add(1, Ordering::Relaxed);
            let name = cf::read_cf_string(a1);
            let copied = crate::dispatch::block_copy(a4 as *mut c_void);
            if !copied.is_null() {
                NOTIFICATION_OBSERVERS.lock().unwrap().push(NotificationObserver {
                    token,
                    name,
                    object: a2,
                    block: copied as usize,
                    target: 0,
                    selector: 0,
                });
            }
            token as *mut c_void
        }
        "addObserver:selector:name:object:" => {
            if !a1.is_null() && a2 != 0 {
                let token = NEXT_OBSERVER_TOKEN.fetch_add(1, Ordering::Relaxed);
                let name = cf::read_cf_string(a3 as *const c_void);
                NOTIFICATION_OBSERVERS.lock().unwrap().push(NotificationObserver {
                    token,
                    name,
                    object: a4,
                    block: 0,
                    target: a1 as usize,
                    selector: a2,
                });
            }
            core::ptr::null_mut()
        }
        "removeObserver:" => {
            let key = a1 as usize;
            if key != 0 {
                NOTIFICATION_OBSERVERS
                    .lock()
                    .unwrap()
                    .retain(|o| o.token != key && o.target != key);
            }
            core::ptr::null_mut()
        }
        "removeObserver:name:object:" => {
            let key = a1 as usize;
            let name = cf::read_cf_string(a2 as *const c_void);
            if key != 0 {
                NOTIFICATION_OBSERVERS.lock().unwrap().retain(|o| {
                    let target_match = o.token == key || o.target == key;
                    let name_match = name.as_ref().is_none_or(|n| o.name.as_ref() == Some(n));
                    let obj_match = a3 == 0 || o.object == a3;
                    !(target_match && name_match && obj_match)
                });
            }
            core::ptr::null_mut()
        }
        "postNotificationName:object:" | "postNotificationName:object:userInfo:" => {
            if let Some(n) = cf::read_cf_string(a1) {
                post_ns_notification(&n, a2 as *mut c_void);
            }
            core::ptr::null_mut()
        }
        "notificationWithName:object:" | "notificationWithName:object:userInfo:" => {
            let user_info = if sname == "notificationWithName:object:userInfo:" {
                a3 as *mut c_void
            } else {
                core::ptr::null_mut()
            };
            let boxed = Box::new(NsNotificationObj {
                isa: &raw const OBJC_CLASS_NSNOTIFICATION,
                name: a1,
                object: a2 as *mut c_void,
                user_info,
            });
            Box::into_raw(boxed) as *mut c_void
        }
        "postNotification:" => {
            if is_ns_notification(a1) {
                let n = unsafe { &*(a1 as *const NsNotificationObj) };
                if let Some(name) = cf::read_cf_string(n.name) {
                    post_ns_notification(&name, n.object);
                }
            }
            core::ptr::null_mut()
        }
        "defaultQueue" => {
            static NOTIF_QUEUE: AtomicUsize = AtomicUsize::new(0);
            let mut p = NOTIF_QUEUE.load(Ordering::Acquire);
            if p == 0 {
                p = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void) as usize;
                NOTIF_QUEUE.store(p, Ordering::Release);
            }
            p as *mut c_void
        }
        "enqueueNotification:postingStyle:"
        | "enqueueNotification:postingStyle:coalesceMask:forModes:" => {
            if is_ns_notification(a1) {
                let n = unsafe { &*(a1 as *const NsNotificationObj) };
                if let Some(name) = cf::read_cf_string(n.name) {
                    post_ns_notification(&name, n.object);
                }
            }
            core::ptr::null_mut()
        }
        "userInfo" => {
            if is_ns_notification(self_obj) {
                unsafe { (*(self_obj as *const NsNotificationObj)).user_info }
            } else {
                core::ptr::null_mut()
            }
        }
        "name" => {
            if let Some(gpu_name) = MTL_DEVICE_NAMES
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).cloned())
            {
                cf::create_cf_string_from_str(&gpu_name)
            } else if is_ns_notification(self_obj) {
                unsafe { (*(self_obj as *const NsNotificationObj)).name }
            } else {
                core::ptr::null_mut()
            }
        }
        "object" => {
            if is_ns_notification(self_obj) {
                unsafe { (*(self_obj as *const NsNotificationObj)).object }
            } else {
                core::ptr::null_mut()
            }
        }
        "validateMenuItem:" => {
            (if validate_nsapp_menu_item(a1 as usize) {
                1usize
            } else {
                0usize
            }) as *mut c_void
        }
        "sendAction:to:from:" => {
            let action = a1 as *const c_char;
            if action.is_null() {
                return core::ptr::null_mut();
            }
            if sel_str(action) == "setPatchDevice:" && a3 != 0 {
                let title = menubar::item_title(a3);
                if let Some(dev) = crate::host_bridges::enumerate_host_audio_devices()
                    .into_iter()
                    .find(|d| d.description == title || d.node_name == title || title.contains(&d.description))
                {
                    crate::video_player::set_selected_audio_sink(dev.node_name);
                }
            }
            if sel_str(action) == "setSimpleStage:" && a3 != 0 {
                let rep = menubar::item_represented_object(a3);
                if let Some(kp) = cf::read_cf_string(rep as *const c_void) {
                    // KeyPath from +[F53VideoOutputDestinationDisplay keyPathForDisplayID:] is e.g. "display:2" or ends with digits
                    let num_part: String = kp.chars().rev().take_while(|c| c.is_ascii_digit()).collect::<String>().chars().rev().collect();
                    if let Ok(did) = num_part.parse::<u32>() {
                        if did > 0 {
                            crate::video_player::set_selected_display_id(did);
                        }
                    }
                } else {
                    let t = menubar::item_title(a3);
                    if let Some(d) = darwin_gui::x11_backend::list_displays().into_iter().find(|d| d.name == t || t.contains(&d.name)) {
                        crate::video_player::set_selected_display_id(d.display_id);
                    }
                }
                // Sync the parent NSPopUpButton's displayed title to the newly chosen display
                let title = menubar::item_title(a3);
                let pmenu = menubar::item_parent_menu(a3);
                if !title.is_empty() && pmenu != 0 {
                    let pop_view = VIEW_MENUS
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.iter().find(|(_, mp)| **mp == pmenu).map(|(v, _)| *v));
                    if let Some(pv) = pop_view {
                        if let Some(meta) = NIB_VIEW_META.lock().unwrap().as_mut().and_then(|m| m.get_mut(&pv)) {
                            meta.title = title;
                        }
                        if let Some(w) = VIEW_TO_WINDOW.lock().unwrap().as_ref().and_then(|m| m.get(&pv).copied()) {
                            mark_window_dirty(w);
                        }
                    }
                }
            }
            let recv = resolve_action_target(a2, action);
            let send_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
                unsafe { core::mem::transmute(objc_msg_send as *const ()) };
            send_fn(recv, action, a3 as *mut c_void);
            1usize as *mut c_void
        }
        "stop:" => {
            APP_STOPPED.store(true, Ordering::Release);
            core::ptr::null_mut()
        }
        "finishLaunching" => {
            if APP_MAIN_MODE.load(Ordering::Acquire) && is_nsapp(self_obj) {
                app_finish_launching();
            }
            core::ptr::null_mut()
        }
        "terminate:" => {
            if APP_MAIN_MODE.load(Ordering::Acquire) && is_nsapp(self_obj) && !app_should_terminate() {
                return core::ptr::null_mut();
            }
            APP_STOPPED.store(true, Ordering::Release);
            std::process::exit(0);
        }
        "isRunning" => (if APP_IS_RUNNING.load(Ordering::Relaxed) {
            1usize
        } else {
            0usize
        }) as *mut c_void,
        "run" => {
            if is_ns_runloop_receiver(self_obj) {
                crate::cf::cf_run_loop_run();
                return core::ptr::null_mut();
            }
            if APP_MAIN_MODE.load(Ordering::Acquire) && is_nsapp(self_obj) {
                // `NSApplicationMain` owns the main thread: block in the AppKit event loop until `stop:`.
                run_app_main_loop(self_obj);
                return core::ptr::null_mut();
            }
            APP_IS_RUNNING.store(true, Ordering::Relaxed);
            // Pump one pass so Qt's QCocoaEventDispatcher::processEvents returns cleanly to main/exec loops
            let xcnt = pump_x11_events();
            let fired = cf::pump_main_runloop();
            flush_dirty_layers();
            if xcnt == 0 && fired == 0 {
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
            core::ptr::null_mut()
        }
        "distantFuture" => (&raw const NSDATE_DISTANT_FUTURE_SINGLETON) as *mut c_void,
        "distantPast" => (&raw const NSDATE_DISTANT_PAST_SINGLETON) as *mut c_void,
        "date" => alloc_ns_date_with_abs_time(self_obj, current_cf_absolute_time()),
        "mainRunLoop" => main_ns_runloop(),
        "currentRunLoop" => current_ns_runloop(),
        "getCFRunLoop" => cf_runloop_for_nsrunloop(self_obj),
        "currentMode" => {
            let rl = cf_runloop_for_nsrunloop(self_obj);
            crate::cf::cf_run_loop_copy_current_mode(rl)
        }
        "runMode:beforeDate:" => {
            let secs = ns_date_to_timeout_secs(a2);
            let res = crate::cf::cf_run_loop_run_in_mode_abi(a1 as *const c_void, secs, 1);
            let handled = res == 4 || res == 2;
            (if handled { 1usize } else { 0usize }) as *mut c_void
        }
        "runUntilDate:" => {
            let secs = ns_date_to_timeout_secs(a1 as usize);
            let _ = crate::cf::cf_run_loop_run_in_mode_abi(core::ptr::null(), secs, 0);
            core::ptr::null_mut()
        }
        "addTimer:forMode:" => {
            let rl = cf_runloop_for_nsrunloop(self_obj);
            crate::cf::cf_run_loop_add_timer(rl, a1, a2 as *const c_void);
            crate::cf::cf_run_loop_wake_up(rl);
            core::ptr::null_mut()
        }
        "performBlock:" => {
            let rl = cf_runloop_for_nsrunloop(self_obj);
            crate::cf::cf_run_loop_perform_block(rl, core::ptr::null(), a1);
            crate::cf::cf_run_loop_wake_up(rl);
            core::ptr::null_mut()
        }
        "performInModes:block:" => {
            let rl = cf_runloop_for_nsrunloop(self_obj);
            crate::cf::cf_run_loop_perform_block(rl, core::ptr::null(), a2 as *mut c_void);
            crate::cf::cf_run_loop_wake_up(rl);
            core::ptr::null_mut()
        }
        "addPort:forMode:" | "removePort:forMode:" => core::ptr::null_mut(),
        "nextEventMatchingMask:untilDate:inMode:dequeue:" => {
            let xcnt = pump_x11_events();
            let fired = cf::pump_main_runloop();
            flush_dirty_layers();
            if xcnt == 0 && fired == 0 && a2 != 0 {
                let timeout = ns_date_to_timeout_secs(a2);
                if timeout > 0.001 {
                    cf::wait_main_runloop(timeout.min(0.020));
                    let _ = pump_x11_events();
                    let _ = cf::pump_main_runloop();
                    flush_dirty_layers();
                }
            }
            core::ptr::null_mut()
        }
        // ---- Complete Xcode 27.2 `objc/NSObject.h` & Foundation NSObject methods ----
        "hash" => {
            if let Some(st) = cf::read_cf_string(self_obj) {
                let mut h: usize = 0xcbf29ce484222325;
                for b in st.as_bytes() {
                    h ^= *b as usize;
                    h = h.wrapping_mul(0x100000001b3);
                }
                h as *mut c_void
            } else {
                (self_obj as usize).wrapping_mul(0x9e3779b97f4a7c15) as *mut c_void
            }
        }
        "superclass" => {
            if is_valid_ptr(self_obj as usize) {
                let cls = object_get_class(self_obj as *const *const ObjcClass);
                let target_cls = if cls as usize == (&raw const OBJC_METACLASS_NSOBJECT) as usize
                    || unsafe { (*cls).vtable as usize == OBJC_CLASS_MAGIC }
                {
                    let self_mc = unsafe { &*(self_obj as *const MachOObjcClass) };
                    if self_mc.vtable as usize == OBJC_CLASS_MAGIC {
                        self_obj as *const ObjcClass
                    } else {
                        cls
                    }
                } else {
                    cls
                };
                if !target_cls.is_null() {
                    unsafe { (*target_cls).superclass as *mut c_void }
                } else {
                    core::ptr::null_mut()
                }
            } else {
                core::ptr::null_mut()
            }
        }
        "isSubclassOfClass:" => {
            if !is_valid_ptr(self_obj as usize) || a1.is_null() {
                core::ptr::null_mut()
            } else {
                let mut cur = self_obj as usize;
                let target = a1 as usize;
                let mut found = false;
                for _ in 0..32 {
                    if cur == target {
                        found = true;
                        break;
                    }
                    if cur == 0 || !is_valid_ptr(cur) {
                        break;
                    }
                    cur = unsafe { (*(cur as *const ObjcClass)).superclass as usize };
                }
                (if found { 1usize } else { 0usize }) as *mut c_void
            }
        }
        "performSelector:" => {
            if a1.is_null() {
                core::ptr::null_mut()
            } else {
                let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
                    unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                f(self_obj, a1 as *const c_char)
            }
        }
        "performSelector:withObject:" => {
            if a1.is_null() {
                core::ptr::null_mut()
            } else {
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
                    unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                f(self_obj, a1 as *const c_char, a2 as *mut c_void)
            }
        }
        "performSelector:withObject:withObject:" => {
            if a1.is_null() {
                core::ptr::null_mut()
            } else {
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> *mut c_void =
                    unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                f(self_obj, a1 as *const c_char, a2 as *mut c_void, a3 as *mut c_void)
            }
        }
        "performSelectorOnMainThread:withObject:waitUntilDone:"
        | "performSelectorOnMainThread:withObject:waitUntilDone:modes:" => {
            ensure_main_thread_selector_hook();
            if !a1.is_null() {
                if cf::is_main_thread() {
                    let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
                        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                    let _ = f(self_obj, a1 as *const c_char, a2 as *mut c_void);
                } else {
                    let wait = (a3 & 0xff) != 0;
                    let pair = if wait {
                        Some(std::sync::Arc::new((
                            std::sync::Mutex::new(false),
                            std::sync::Condvar::new(),
                        )))
                    } else {
                        None
                    };
                    objc_retain(self_obj);
                    if a2 != 0 && is_valid_ptr(a2) {
                        objc_retain(a2 as *mut c_void);
                    }
                    MAIN_THREAD_SELECTOR_QUEUE.lock().unwrap().push_back((
                        self_obj as usize,
                        a1 as usize,
                        a2,
                        pair.clone(),
                    ));
                    cf::wake_main_runloop();
                    if let Some(p) = pair {
                        let (lock, cv) = &*p;
                        let mut g = lock.lock().unwrap();
                        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(2000);
                        while !*g {
                            let rem = deadline.saturating_duration_since(std::time::Instant::now());
                            if rem.is_zero() {
                                break;
                            }
                            let (ng, res) = cv.wait_timeout(g, rem).unwrap();
                            g = ng;
                            if res.timed_out() && !*g {
                                break;
                            }
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "performSelectorInBackground:withObject:" => {
            if !a1.is_null() {
                let tgt = self_obj as usize;
                let sel_u = a1 as usize;
                let arg_u = a2;
                objc_retain(self_obj);
                if arg_u != 0 && is_valid_ptr(arg_u) {
                    objc_retain(arg_u as *mut c_void);
                }
                let _ = std::thread::Builder::new().name("nsbg".into()).spawn(move || {
                    let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
                        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                    let _ = f(tgt as *mut c_void, sel_u as *const c_char, arg_u as *mut c_void);
                    objc_release(tgt as *mut c_void);
                    if arg_u != 0 && is_valid_ptr(arg_u) {
                        objc_release(arg_u as *mut c_void);
                    }
                });
            }
            core::ptr::null_mut()
        }
        "mainQueue" => {
            let mut p = OP_QUEUE_MAIN_SINGLETON.load(Ordering::Acquire);
            if p == 0 {
                p = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void) as usize;
                OP_QUEUE_MAIN_SINGLETON.store(p, Ordering::Release);
            }
            p as *mut c_void
        }
        "blockOperationWithBlock:" => {
            let op = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            if !op.is_null() && !a1.is_null() {
                let copied = crate::dispatch::block_copy(a1);
                if !copied.is_null() {
                    BLOCK_OP_BLOCKS
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .entry(op as usize)
                        .or_default()
                        .push(copied as usize);
                }
            }
            op
        }
        "addExecutionBlock:" => {
            if !self_obj.is_null() && !a1.is_null() {
                let copied = crate::dispatch::block_copy(a1);
                if !copied.is_null() {
                    BLOCK_OP_BLOCKS
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .entry(self_obj as usize)
                        .or_default()
                        .push(copied as usize);
                }
            }
            core::ptr::null_mut()
        }
        "addOperationWithBlock:" => {
            if !a1.is_null() {
                let copied = crate::dispatch::block_copy(a1);
                if !copied.is_null() {
                    let is_main = OP_QUEUE_MAIN_SINGLETON.load(Ordering::Acquire) == self_obj as usize;
                    let q = if is_main {
                        (&raw const crate::dispatch::DISPATCH_MAIN_Q) as *mut c_void
                    } else {
                        crate::dispatch::dispatch_get_global_queue(0, 0) as *mut c_void
                    };
                    crate::dispatch::dispatch_async(q, copied);
                    crate::dispatch::block_release(copied);
                }
            }
            core::ptr::null_mut()
        }
        "addOperation:" => {
            if !a1.is_null() {
                let blocks = BLOCK_OP_BLOCKS
                    .lock()
                    .unwrap()
                    .as_mut()
                    .and_then(|m| m.remove(&(a1 as usize)))
                    .unwrap_or_default();
                if !blocks.is_empty() {
                    let is_main = OP_QUEUE_MAIN_SINGLETON.load(Ordering::Acquire) == self_obj as usize;
                    let q = if is_main {
                        (&raw const crate::dispatch::DISPATCH_MAIN_Q) as *mut c_void
                    } else {
                        crate::dispatch::dispatch_get_global_queue(0, 0) as *mut c_void
                    };
                    for blk in blocks {
                        crate::dispatch::dispatch_async(q, blk as *mut c_void);
                        crate::dispatch::block_release(blk as *mut c_void);
                    }
                } else {
                    let main_sel = sel_register_name(c"main".as_ptr());
                    let start_sel = sel_register_name(c"start".as_ptr());
                    let imp = resolve_macho_imp(a1, main_sel);
                    let imp = if imp != 0 { imp } else { resolve_macho_imp(a1, start_sel) };
                    if imp != 0 {
                        let op_u = a1 as usize;
                        objc_retain(a1);
                        std::thread::spawn(move || {
                            let f: extern "C" fn(*mut c_void, *const c_char) =
                                unsafe { core::mem::transmute(imp) };
                            let s = sel_register_name(c"main".as_ptr());
                            f(op_u as *mut c_void, s);
                            objc_release(op_u as *mut c_void);
                        });
                    }
                }
            }
            core::ptr::null_mut()
        }
        "cancelAllOperations" | "waitUntilAllOperationsAreFinished" | "setMaxConcurrentOperationCount:" | "setSuspended:" => {
            core::ptr::null_mut()
        }
        "operationCount" => core::ptr::null_mut(),
        "detachNewThreadSelector:toTarget:withObject:" => {
            ensure_main_thread_selector_hook();
            if !a1.is_null() && a2 != 0 {
                let sel_u = a1 as usize;
                let tgt_u = a2;
                let arg_u = a3;
                if is_valid_ptr(tgt_u) {
                    objc_retain(tgt_u as *mut c_void);
                }
                if arg_u != 0 && is_valid_ptr(arg_u) {
                    objc_retain(arg_u as *mut c_void);
                }
                let _ = std::thread::Builder::new().name("nsthread".into()).spawn(move || {
                    let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
                        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                    let _ = f(tgt_u as *mut c_void, sel_u as *const c_char, arg_u as *mut c_void);
                    if is_valid_ptr(tgt_u) {
                        objc_release(tgt_u as *mut c_void);
                    }
                    if arg_u != 0 && is_valid_ptr(arg_u) {
                        objc_release(arg_u as *mut c_void);
                    }
                });
            }
            core::ptr::null_mut()
        }
        "sleepForTimeInterval:" => {
            if xmm0.is_finite() && xmm0 > 0.0 {
                std::thread::sleep(std::time::Duration::from_secs_f64(xmm0.min(60.0)));
            }
            core::ptr::null_mut()
        }
        "sleepUntilDate:" => {
            if let Some(target_abs) = ns_date_abs_time(a1 as usize) {
                let now_abs = cf::cf_absolute_time_get_current();
                let dt = target_abs - now_abs;
                if dt > 0.0 && dt.is_finite() {
                    std::thread::sleep(std::time::Duration::from_secs_f64(dt.min(60.0)));
                }
            }
            core::ptr::null_mut()
        }
        "setThreadPriority:" => 1usize as *mut c_void,
        "threadPriority" => core::ptr::null_mut(),
        "performSelector:onThread:withObject:waitUntilDone:"
        | "performSelector:onThread:withObject:waitUntilDone:modes:" => {
            if !a1.is_null() {
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
                    unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                let _ = f(self_obj, a1 as *const c_char, a3 as *mut c_void);
            }
            core::ptr::null_mut()
        }
        "isProxy" | "resolveClassMethod:" | "resolveInstanceMethod:" => core::ptr::null_mut(),
        "retainCount" | "allowsWeakReference" | "retainWeakReference" => 1usize as *mut c_void,
        "zone" => crate::foundation_ext::darwin_ns_default_malloc_zone(),
        "debugDescription" => {
            let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
                unsafe { core::mem::transmute(objc_msg_send as *const ()) };
            f(self_obj, sel_register_name(c"description".as_ptr()))
        }
        "load" | "initialize" | "finalize" | "doesNotRecognizeSelector:" | "forwardInvocation:" => {
            core::ptr::null_mut()
        }
        "forwardingTargetForSelector:" => core::ptr::null_mut(),
        "copyWithZone:"
        | "replacementObjectForCoder:"
        | "replacementObjectForKeyedArchiver:"
        | "awakeAfterUsingCoder:"
        | "autoContentAccessingProxy" => objc_retain(self_obj),
        "classForCoder" | "classForKeyedArchiver" | "classForArchiver" => {
            object_get_class(self_obj as *const *const ObjcClass) as *mut c_void
        }
        "instancesRespondToSelector:" => {
            if a1.is_null() || !is_valid_ptr(self_obj as usize) {
                core::ptr::null_mut()
            } else {
                let imp = lookup_imp_from_class(self_obj as *const MachOObjcClass, sel_str(a1 as *const c_char));
                (if imp != 0 { 1usize } else { 1usize }) as *mut c_void
            }
        }
        "instanceMethodForSelector:" => {
            if a1.is_null() || !is_valid_ptr(self_obj as usize) {
                core::ptr::null_mut()
            } else {
                let imp = lookup_imp_from_class(self_obj as *const MachOObjcClass, sel_str(a1 as *const c_char));
                if imp != 0 { imp as *mut c_void } else { objc_msg_send as *const () as *mut c_void }
            }
        }
        "methodSignatureForSelector:" | "instanceMethodSignatureForSelector:" => {
            if a1.is_null() {
                core::ptr::null_mut()
            } else {
                let sig_cls = objc_look_up_class(c"NSMethodSignature".as_ptr());
                let cls_ptr = if sig_cls.is_null() {
                    (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void
                } else {
                    sig_cls as *mut c_void
                };
                objc_alloc(cls_ptr)
            }
        }
        "version" => {
            crate::objc_runtime_ext::darwin_class_get_version(self_obj) as isize as usize as *mut c_void
        }
        "setVersion:" => {
            crate::objc_runtime_ext::darwin_class_set_version(self_obj, a1 as isize as core::ffi::c_int);
            core::ptr::null_mut()
        }
        "isNSObject__" => 1usize as *mut c_void,
        "isNSString__" => (if cf::read_cf_string(self_obj).is_some() { 1usize } else { 0usize }) as *mut c_void,
        "isNSArray__" => (objc_opt_is_kind_of_class(self_obj, (&raw const OBJC_CLASS_NSARRAY) as *const c_void) as usize) as *mut c_void,
        "isNSDictionary__" => (objc_opt_is_kind_of_class(self_obj, (&raw const OBJC_CLASS_NSDICTIONARY) as *const c_void) as usize) as *mut c_void,
        "isNSData__" => (objc_opt_is_kind_of_class(self_obj, (&raw const OBJC_CLASS_NSDATA) as *const c_void) as usize) as *mut c_void,
        "isNSDate__" => (objc_opt_is_kind_of_class(self_obj, (&raw const OBJC_CLASS_NSDATE) as *const c_void) as usize) as *mut c_void,
        "isNSTimeZone__" => (objc_opt_is_kind_of_class(self_obj, (&raw const OBJC_CLASS_NSTIMEZONE) as *const c_void) as usize) as *mut c_void,
        "isNSNumber__" | "isNSValue__" => {
            let cls = objc_look_up_class(c"NSNumber".as_ptr());
            let vcls = objc_look_up_class(c"NSValue".as_ptr());
            let ok = (!cls.is_null() && objc_opt_is_kind_of_class(self_obj, cls) != 0)
                || (!vcls.is_null() && objc_opt_is_kind_of_class(self_obj, vcls) != 0);
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "isNSSet__" | "isNSOrderedSet__" | "isCFType__" => core::ptr::null_mut(),
        "isKindOfClass:" => (objc_opt_is_kind_of_class(self_obj, a1) as usize) as *mut c_void,
        "isMemberOfClass:" => {
            if is_valid_ptr(self_obj as usize) && !a1.is_null() {
                let cls = unsafe { *(self_obj as *const *const c_void) };
                (if cls == a1 { 1usize } else { 0usize }) as *mut c_void
            } else {
                core::ptr::null_mut()
            }
        }
        "class" => objc_class_of(self_obj) as *mut c_void,
        "respondsToSelector:" => {
            (objc_opt_responds_to_selector(self_obj, a1) as usize) as *mut c_void
        }
        "isOperatingSystemAtLeastVersion:" => {
            let req = unsafe {
                *(&stack_rect as *const darwin_gui::coregraphics::CGRect as *const NsOperatingSystemVersion)
            };
            let os = darwin_sys::os_version::active_os_strings();
            let ok = if (10..=99).contains(&req.major) {
                (req.major, req.minor, req.patch)
                    <= (os.major as i64, os.minor as i64, os.patch as i64)
            } else {
                true
            };
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "isMainThread" => (if cf::is_main_thread() { 1usize } else { 0usize }) as *mut c_void,
        "mainThread" => (&raw const NSTHREAD_MAIN_SINGLETON) as *mut c_void,
        "currentThread" => {
            if cf::is_main_thread() {
                (&raw const NSTHREAD_MAIN_SINGLETON) as *mut c_void
            } else {
                objc_alloc((&raw const OBJC_CLASS_NSTHREAD) as *mut c_void)
            }
        }
        "isEqual:" | "isEqualTo:" | "isEqualToData:" | "isEqualToURL:" => {
            let eq = if self_obj == a1 {
                1usize
            } else if let (Some(a), Some(b)) = (
                ns_date_abs_time(self_obj as usize),
                ns_date_abs_time(a1 as usize),
            ) {
                usize::from((a - b).abs() < 1e-9)
            } else if !self_obj.is_null() && !a1.is_null() {
                cf::cf_equal(self_obj, a1) as usize
            } else {
                0usize
            };
            eq as *mut c_void
        }
        "interpretKeyEvents:" => {
            let n = cf::cf_array_get_count(a1).max(0) as usize;
            let insert_sel = sel_register_name(c"insertText:replacementRange:".as_ptr());
            let cmd_sel_dispatch = sel_register_name(c"doCommandBySelector:".as_ptr());
            for i in 0..n {
                let ev_ptr = cf::cf_array_get_value_at_index(a1, i as isize) as *mut c_void;
                if !is_ns_event(ev_ptr) {
                    continue;
                }
                let (mods, chars_cf) = unsafe {
                    let ev = &*(ev_ptr as *const NsEventObj);
                    (ev.modifier_flags, ev.chars_cf)
                };
                let text = cf::read_cf_string(chars_cf).unwrap_or_default();
                let has_cmd_or_ctrl = (mods & ((1 << 18) | (1 << 20))) != 0;
                let printable = !has_cmd_or_ctrl
                    && !text.is_empty()
                    && text
                        .chars()
                        .all(|c| c >= ' ' && c != '\x7f' && !('\u{f700}'..='\u{f8ff}').contains(&c));
                if printable {
                    let imp = resolve_macho_imp(self_obj, insert_sel);
                    if imp != 0 {
                        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, usize, usize) =
                            unsafe { core::mem::transmute(imp) };
                        f(self_obj, insert_sel, chars_cf, usize::MAX, 0);
                    }
                } else {
                    let cmd_name: &CStr = match text.chars().next() {
                        Some('\x7f') => c"deleteBackward:",
                        Some('\u{f728}') => c"deleteForward:",
                        Some('\r') | Some('\n') => c"insertNewline:",
                        Some('\t') => c"insertTab:",
                        Some('\x1b') => c"cancelOperation:",
                        Some('\u{f702}') => c"moveLeft:",
                        Some('\u{f703}') => c"moveRight:",
                        Some('\u{f700}') => c"moveUp:",
                        Some('\u{f701}') => c"moveDown:",
                        Some('\u{f729}') => c"moveToBeginningOfLine:",
                        Some('\u{f72b}') => c"moveToEndOfLine:",
                        _ => c"noop:",
                    };
                    let cmd_sel = sel_register_name(cmd_name.as_ptr());
                    let imp = resolve_macho_imp(self_obj, cmd_sel_dispatch);
                    if imp != 0 {
                        let f: extern "C" fn(*mut c_void, *const c_char, *const c_char) =
                            unsafe { core::mem::transmute(imp) };
                        f(self_obj, cmd_sel_dispatch, cmd_sel);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "sharedWorkspace" => (&raw const NSWORKSPACE_SINGLETON) as *mut c_void,
        "fileURLWithPath:" | "initFileURLWithPath:" => {
            cf::cf_url_create_with_file_system_path(core::ptr::null(), a1, 0, 0)
        }
        "bookmarkDataWithOptions:includingResourceValuesForKeys:relativeToURL:error:" => {
            if a4 != 0 && is_valid_ptr(a4) {
                unsafe { *(a4 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            let path = cf::read_cf_string(cf::cf_url_copy_file_system_path(self_obj, 0))
                .or_else(|| cf::read_cf_url_path(self_obj))
                .unwrap_or_default();
            if path.is_empty() {
                core::ptr::null_mut()
            } else {
                let mut payload = b"MACRUN_BM:".to_vec();
                payload.extend_from_slice(path.as_bytes());
                cf::cf_data_create(core::ptr::null(), payload.as_ptr(), payload.len() as isize)
            }
        }
        "URLByResolvingBookmarkData:options:relativeToURL:bookmarkDataIsStale:error:" => {
            if a4 >= 0x10000 && a4 < 0x0000_7fff_ffff_ffff {
                unsafe { *(a4 as *mut u8) = 0 };
            }
            let len = cf::cf_data_get_length(a1).max(0) as usize;
            let ptr = cf::cf_data_get_byte_ptr(a1);
            if ptr.is_null() || len == 0 {
                core::ptr::null_mut()
            } else {
                let bytes = unsafe { std::slice::from_raw_parts(ptr, len) };
                let raw_path = bytes.strip_prefix(b"MACRUN_BM:").unwrap_or(bytes);
                let s = String::from_utf8_lossy(raw_path);
                let clean = s.strip_prefix("file://").unwrap_or(&s);
                let path_cf = cf::create_cf_string_from_str(clean);
                cf::cf_url_create_with_file_system_path(core::ptr::null(), path_cf, 0, 0)
            }
        }
        "startAccessingSecurityScopedResource" => 1usize as *mut c_void,
        "stopAccessingSecurityScopedResource" => core::ptr::null_mut(),
        "openURL:" | "launchApplication:" | "openFile:" => {
            let raw_path = if sname == "openURL:" {
                let fs_str = cf::cf_url_copy_file_system_path(a1, 0);
                cf::read_cf_string(fs_str).or_else(|| cf::read_cf_url_path(a1))
            } else {
                cf::read_cf_string(a1)
            };
            let ok = if let Some(vp) = raw_path {
                let host_path = darwin_sys::vfs::translate_path_str(&vp);
                let target = std::path::Path::new(&host_path);
                if target.exists() {
                    if let Ok(exe) = std::env::current_exe() {
                        let mut cmd = std::process::Command::new(exe);
                        cmd.arg("run");
                        if let Some(macos_root) = darwin_sys::vfs::get_prefix_macos_root() {
                            let mr = std::path::Path::new(&macos_root);
                            let prefix_root = if mr.file_name().and_then(|s| s.to_str()) == Some("macos") {
                                mr.parent().unwrap_or(mr)
                            } else {
                                mr
                            };
                            cmd.arg("--prefix").arg(prefix_root);
                        }
                        cmd.arg(target);
                        cmd.spawn().is_ok()
                    } else {
                        false
                    }
                } else {
                    if std::env::var("MACRUN_TRACE_GUI").is_ok() {
                        eprintln!(
                            "[macrun-gui] NSWorkspace {sname} target not found: {vp:?} -> {}",
                            target.display()
                        );
                    }
                    false
                }
            } else {
                false
            };
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "initWithAttributes:" => {
            let mut pix: *mut c_void = core::ptr::null_mut();
            let mut npix: c_int = 0;
            let err = darwin_gui::opengl::cgl_choose_pixel_format(
                a1 as *const c_int,
                &raw mut pix,
                &raw mut npix,
            );
            if err == 0 && !pix.is_null() {
                let prev = OPENGL_PIXEL_FORMATS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(
                        self_obj as usize,
                        OpenGLPixelFormatState {
                            cgl_pixfmt: pix as usize,
                            objc_refcount: 1,
                        },
                    );
                if let Some(old) = prev {
                    if old.cgl_pixfmt != 0 && old.cgl_pixfmt != pix as usize {
                        darwin_gui::opengl::cgl_release_pixel_format(old.cgl_pixfmt as *mut c_void);
                    }
                } else {
                    ACTIVE_NSGL_OBJECTS.fetch_add(1, Ordering::Release);
                }
                self_obj
            } else {
                core::ptr::null_mut()
            }
        }
        "initWithCGLPixelFormatObj:" => {
            if a1.is_null() {
                return core::ptr::null_mut();
            }
            darwin_gui::opengl::cgl_retain_pixel_format(a1);
            let prev = OPENGL_PIXEL_FORMATS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(
                    self_obj as usize,
                    OpenGLPixelFormatState {
                        cgl_pixfmt: a1 as usize,
                        objc_refcount: 1,
                    },
                );
            if let Some(old) = prev {
                if old.cgl_pixfmt != 0 && old.cgl_pixfmt != a1 as usize {
                    darwin_gui::opengl::cgl_release_pixel_format(old.cgl_pixfmt as *mut c_void);
                }
            } else {
                ACTIVE_NSGL_OBJECTS.fetch_add(1, Ordering::Release);
            }
            self_obj
        }
        "CGLPixelFormatObj" => OPENGL_PIXEL_FORMATS
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(self_obj as usize)).map(|st| st.cgl_pixfmt))
            .unwrap_or(0) as *mut c_void,
        "getValues:forAttribute:forVirtualScreen:" => {
            let cgl_pf = OPENGL_PIXEL_FORMATS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).map(|st| st.cgl_pixfmt))
                .unwrap_or(0);
            if cgl_pf != 0 {
                darwin_gui::opengl::cgl_describe_pixel_format(
                    cgl_pf as *mut c_void,
                    a3 as c_int,
                    a2 as c_int,
                    a1 as *mut c_int,
                );
            }
            core::ptr::null_mut()
        }
        "numberOfVirtualScreens" => 1usize as *mut c_void,
        "initWithFormat:shareContext:" => {
            if a1.is_null() {
                return core::ptr::null_mut();
            }
            let cgl_pf = OPENGL_PIXEL_FORMATS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(a1 as usize)).map(|st| st.cgl_pixfmt))
                .unwrap_or(0);
            if cgl_pf == 0 {
                return core::ptr::null_mut();
            }
            let share_cgl = if a2 != 0 {
                OPENGL_CONTEXTS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&a2).map(|st| st.cgl_ctx))
                    .unwrap_or(0)
            } else {
                0
            };
            let mut cgl_ctx: *mut c_void = core::ptr::null_mut();
            let err = darwin_gui::opengl::cgl_create_context(
                cgl_pf as *mut c_void,
                share_cgl as *mut c_void,
                &raw mut cgl_ctx,
            );
            if err == 0 && !cgl_ctx.is_null() {
                let _ = retain_nsgl_object(a1);
                let prev = OPENGL_CONTEXTS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(
                        self_obj as usize,
                        OpenGLContextState {
                            cgl_ctx: cgl_ctx as usize,
                            pixel_format_obj: a1 as usize,
                            view_obj: 0,
                            objc_refcount: 1,
                        },
                    );
                if let Some(old) = prev {
                    if old.cgl_ctx != 0 && old.cgl_ctx != cgl_ctx as usize {
                        darwin_gui::opengl::cgl_release_context(old.cgl_ctx as *mut c_void);
                    }
                    if old.pixel_format_obj != 0 {
                        let _ = release_nsgl_object(old.pixel_format_obj as *mut c_void);
                    }
                } else {
                    ACTIVE_NSGL_OBJECTS.fetch_add(1, Ordering::Release);
                }
                self_obj
            } else {
                core::ptr::null_mut()
            }
        }
        "initWithCGLContextObj:" => {
            if a1.is_null() {
                return core::ptr::null_mut();
            }
            darwin_gui::opengl::cgl_retain_context(a1);
            if darwin_gui::opengl::cgl_get_context_retain_count(a1) == 0 {
                return core::ptr::null_mut();
            }
            let prev = OPENGL_CONTEXTS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(
                    self_obj as usize,
                    OpenGLContextState {
                        cgl_ctx: a1 as usize,
                        pixel_format_obj: 0,
                        view_obj: 0,
                        objc_refcount: 1,
                    },
                );
            if let Some(old) = prev {
                if old.cgl_ctx != 0 && old.cgl_ctx != a1 as usize {
                    darwin_gui::opengl::cgl_release_context(old.cgl_ctx as *mut c_void);
                }
                if old.pixel_format_obj != 0 {
                    let _ = release_nsgl_object(old.pixel_format_obj as *mut c_void);
                }
            } else {
                ACTIVE_NSGL_OBJECTS.fetch_add(1, Ordering::Release);
            }
            self_obj
        }
        "CGLContextObj" => OPENGL_CONTEXTS
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(self_obj as usize)).map(|st| st.cgl_ctx))
            .unwrap_or(0) as *mut c_void,
        "pixelFormat" => {
            let st_opt = OPENGL_CONTEXTS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied());
            let Some(st) = st_opt else {
                return core::ptr::null_mut();
            };
            if st.pixel_format_obj != 0 {
                return st.pixel_format_obj as *mut c_void;
            }
            if st.cgl_ctx == 0 {
                return core::ptr::null_mut();
            }
            let cgl_pf = darwin_gui::opengl::cgl_get_pixel_format(st.cgl_ctx as *mut c_void);
            if cgl_pf.is_null() {
                return core::ptr::null_mut();
            }
            let pf_obj = objc_alloc((&raw const OBJC_CLASS_NSOPENGLPIXELFORMAT) as *mut c_void);
            if pf_obj.is_null() {
                return core::ptr::null_mut();
            }
            darwin_gui::opengl::cgl_retain_pixel_format(cgl_pf);
            OPENGL_PIXEL_FORMATS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(
                    pf_obj as usize,
                    OpenGLPixelFormatState {
                        cgl_pixfmt: cgl_pf as usize,
                        objc_refcount: 1,
                    },
                );
            ACTIVE_NSGL_OBJECTS.fetch_add(1, Ordering::Release);
            if let Some(ctx_st) = OPENGL_CONTEXTS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.get_mut(&(self_obj as usize)))
            {
                ctx_st.pixel_format_obj = pf_obj as usize;
            }
            pf_obj
        }
        "setView:" => {
            let new_view = a1 as usize;
            let update_info = {
                let mut guard = OPENGL_CONTEXTS.lock().unwrap();
                guard.as_mut().and_then(|m| {
                    m.get_mut(&(self_obj as usize)).map(|st| {
                        let old_view = st.view_obj;
                        st.view_obj = new_view;
                        (old_view, st.cgl_ctx)
                    })
                })
            };
            if let Some((old_view, cgl_ctx)) = update_info {
                if old_view != 0 && old_view != new_view {
                    if let Some(vec) = VIEW_GL_CONTEXTS
                        .lock()
                        .unwrap()
                        .as_mut()
                        .and_then(|m| m.get_mut(&old_view))
                    {
                        vec.retain(|&c| c != self_obj as usize);
                    }
                }
                if new_view == 0 {
                    if cgl_ctx != 0 {
                        darwin_gui::opengl::cgl_clear_drawable(cgl_ctx as *mut c_void);
                    }
                } else {
                    {
                        let mut guard = VIEW_GL_CONTEXTS.lock().unwrap();
                        let vec = guard
                            .get_or_insert_with(HashMap::new)
                            .entry(new_view)
                            .or_insert_with(Vec::new);
                        if !vec.contains(&(self_obj as usize)) {
                            vec.push(self_obj as usize);
                        }
                    }
                    if cgl_ctx != 0 {
                        if let Some((win_id, x, y, w, h)) = view_window_and_x11_rect(new_view) {
                            darwin_gui::opengl::cgl_set_view_window(
                                cgl_ctx as *mut c_void,
                                win_id,
                                x,
                                y,
                                w,
                                h,
                            );
                            darwin_gui::opengl::cgl_set_view_hidden(
                                cgl_ctx as *mut c_void,
                                is_view_or_ancestor_hidden(new_view),
                            );
                        }
                    }
                }
            }
            if update_info.is_none() {
                VIEW_CTRL_VIEWS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, new_view);
            }
            core::ptr::null_mut()
        }
        "view" => {
            if let Some(v) = OPENGL_CONTEXTS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).map(|st| st.view_obj))
            {
                v as *mut c_void
            } else {
                ensure_view_controller_loaded(self_obj)
            }
        }
        "clearDrawable" => {
            let clear_info = {
                let mut guard = OPENGL_CONTEXTS.lock().unwrap();
                guard.as_mut().and_then(|m| {
                    m.get_mut(&(self_obj as usize)).map(|st| {
                        let old_view = st.view_obj;
                        st.view_obj = 0;
                        (old_view, st.cgl_ctx)
                    })
                })
            };
            if let Some((old_view, cgl_ctx)) = clear_info {
                if old_view != 0 {
                    if let Some(vec) = VIEW_GL_CONTEXTS
                        .lock()
                        .unwrap()
                        .as_mut()
                        .and_then(|m| m.get_mut(&old_view))
                    {
                        vec.retain(|&c| c != self_obj as usize);
                    }
                }
                if cgl_ctx != 0 {
                    darwin_gui::opengl::cgl_clear_drawable(cgl_ctx as *mut c_void);
                }
            }
            core::ptr::null_mut()
        }
        "makeCurrentContext" => {
            let cgl_ctx = OPENGL_CONTEXTS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).map(|st| st.cgl_ctx))
                .unwrap_or(0);
            if cgl_ctx != 0 {
                darwin_gui::opengl::cgl_set_current_context(cgl_ctx as *mut c_void);
                CURRENT_NSGL_CONTEXT.with(|c| c.set(self_obj as usize));
            }
            core::ptr::null_mut()
        }
        "clearCurrentContext" => {
            if is_nsgl_context_receiver(self_obj) {
                CURRENT_NSGL_CONTEXT.with(|c| c.set(0));
                darwin_gui::opengl::cgl_set_current_context(core::ptr::null_mut());
            }
            core::ptr::null_mut()
        }
        "currentContext" => {
            if !is_nsgl_context_receiver(self_obj) {
                return CURRENT_NS_GRAPHICS_CTX.with(|c| c.get()) as *mut c_void;
            }
            let cgl_cur = darwin_gui::opengl::cgl_get_current_context() as usize;
            if cgl_cur == 0 {
                CURRENT_NSGL_CONTEXT.with(|c| c.set(0));
                return core::ptr::null_mut();
            }
            let ns_cur = CURRENT_NSGL_CONTEXT.with(|c| c.get());
            let resolved = {
                let guard = OPENGL_CONTEXTS.lock().unwrap();
                if let Some(map) = guard.as_ref() {
                    if ns_cur != 0 && map.get(&ns_cur).is_some_and(|st| st.cgl_ctx == cgl_cur) {
                        ns_cur
                    } else {
                        map.iter()
                            .find_map(|(&k, st)| if st.cgl_ctx == cgl_cur { Some(k) } else { None })
                            .unwrap_or(0)
                    }
                } else {
                    0
                }
            };
            CURRENT_NSGL_CONTEXT.with(|c| c.set(resolved));
            resolved as *mut c_void
        }
        "setCurrentContext:" => {
            CURRENT_NS_GRAPHICS_CTX.with(|c| c.set(a1 as usize));
            core::ptr::null_mut()
        }
        "graphicsContextWithCGContext:flipped:" | "graphicsContextWithGraphicsPort:flipped:" => {
            let gctx = Box::into_raw(Box::new(NsGraphicsContextObj {
                isa: &raw const OBJC_CLASS_NSGRAPHICSCONTEXT,
                cg_ctx: a1,
                flipped: (a2 & 0xff) != 0,
            }));
            gctx as *mut c_void
        }
        "CGContext" | "graphicsPort" => {
            if !self_obj.is_null() {
                unsafe { (*(self_obj as *const NsGraphicsContextObj)).cg_ctx }
            } else {
                core::ptr::null_mut()
            }
        }
        "saveGraphicsState" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                darwin_gui::coregraphics::cg_context_save_gstate(ctx);
            }
            core::ptr::null_mut()
        }
        "restoreGraphicsState" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                darwin_gui::coregraphics::cg_context_restore_gstate(ctx);
            }
            core::ptr::null_mut()
        }
        "clearColor" => alloc_ns_color([0.0, 0.0, 0.0, 0.0]),
        "blackColor" => alloc_ns_color([0.0, 0.0, 0.0, 1.0]),
        "whiteColor" => alloc_ns_color([1.0, 1.0, 1.0, 1.0]),
        "darkGrayColor" => alloc_ns_color([0.33, 0.33, 0.33, 1.0]),
        "grayColor" => alloc_ns_color([0.5, 0.5, 0.5, 1.0]),
        "lightGrayColor" => alloc_ns_color([0.67, 0.67, 0.67, 1.0]),
        "redColor" => alloc_ns_color([1.0, 0.23, 0.19, 1.0]),
        "greenColor" => alloc_ns_color([0.2, 0.78, 0.35, 1.0]),
        "blueColor" | "systemBlueColor" => alloc_ns_color([0.04, 0.52, 1.0, 1.0]),
        "yellowColor" => alloc_ns_color([1.0, 0.84, 0.04, 1.0]),
        "orangeColor" => alloc_ns_color([1.0, 0.62, 0.04, 1.0]),
        "purpleColor" => alloc_ns_color([0.75, 0.35, 0.95, 1.0]),
        "controlBackgroundColor" | "windowBackgroundColor" => alloc_ns_color([0.16, 0.16, 0.17, 1.0]),
        "textBackgroundColor" => alloc_ns_color([0.12, 0.12, 0.13, 1.0]),
        "labelColor" | "controlTextColor" => alloc_ns_color([0.92, 0.92, 0.94, 1.0]),
        "secondaryLabelColor" => alloc_ns_color([0.65, 0.65, 0.68, 1.0]),
        "separatorColor" | "gridColor" => alloc_ns_color([0.30, 0.30, 0.32, 1.0]),
        "colorWithRed:green:blue:alpha:"
        | "colorWithCalibratedRed:green:blue:alpha:"
        | "colorWithSRGBRed:green:blue:alpha:"
        | "colorWithDeviceRed:green:blue:alpha:"
        | "colorWithDisplayP3Red:green:blue:alpha:" => {
            let r = if xmm0.is_finite() { xmm0.clamp(0.0, 1.0) } else { 0.0 };
            let g = if xmm1.is_finite() { xmm1.clamp(0.0, 1.0) } else { 0.0 };
            let b = if xmm2.is_finite() { xmm2.clamp(0.0, 1.0) } else { 0.0 };
            let a = if xmm3.is_finite() { xmm3.clamp(0.0, 1.0) } else { 1.0 };
            alloc_ns_color([r, g, b, a])
        }
        "colorWithWhite:alpha:"
        | "colorWithCalibratedWhite:alpha:"
        | "colorWithDeviceWhite:alpha:"
        | "colorWithGenericGamma22White:alpha:" => {
            let w = if xmm0.is_finite() { xmm0.clamp(0.0, 1.0) } else { 0.0 };
            let a = if xmm1.is_finite() { xmm1.clamp(0.0, 1.0) } else { 1.0 };
            alloc_ns_color([w, w, w, a])
        }
        "colorNamed:" | "colorNamed:bundle:" => {
            if let Some(name) = cf::read_cf_string(a1) {
                let colors = cached_car_colors();
                if let Some(&rgba) = colors.get(&name) {
                    return alloc_ns_color(rgba);
                }
                // Try common dark-mode suffix fallback
                if let Some(&rgba) = colors.get(&format!("{name}-dark")) {
                    return alloc_ns_color(rgba);
                }
            }
            alloc_ns_color([0.22, 0.22, 0.24, 1.0])
        }
        "drawAtPoint:withAttributes:" | "drawAtPoint:" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                let text = cf::read_cf_string(self_obj).unwrap_or_else(|| {
                    let s = msg_send0(self_obj, c"string");
                    cf::read_cf_string(s).unwrap_or_default()
                });
                if !text.is_empty() {
                    let x = if xmm0.is_finite() { xmm0 } else { 0.0 };
                    let y = if xmm1.is_finite() { xmm1 } else { 0.0 };
                    darwin_gui::coregraphics::cg_context_draw_text(
                        ctx,
                        x,
                        y + 12.0,
                        12.5,
                        [0.92, 0.92, 0.94, 1.0],
                        &text,
                    );
                }
            }
            core::ptr::null_mut()
        }
        "drawInRect:withAttributes:"
        | "drawInRect:"
        | "drawWithRect:options:attributes:"
        | "drawWithRect:options:attributes:context:"
        | "drawWithRect:options:"
        | "drawWithRect:options:context:" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                let text = cf::read_cf_string(self_obj).unwrap_or_else(|| {
                    let s = msg_send0(self_obj, c"string");
                    cf::read_cf_string(s).unwrap_or_default()
                });
                if !text.is_empty() {
                    let x = stack_rect.origin.x + 2.0;
                    let y = stack_rect.origin.y + (stack_rect.size.height * 0.5).max(12.0);
                    darwin_gui::coregraphics::cg_context_draw_text(
                        ctx,
                        x,
                        y,
                        12.5,
                        [0.92, 0.92, 0.94, 1.0],
                        &text,
                    );
                }
            }
            core::ptr::null_mut()
        }
        "colorWithAlphaComponent:" => {
            let mut rgba = read_ns_color_rgba(self_obj).unwrap_or([0.5, 0.5, 0.5, 1.0]);
            if xmm0.is_finite() {
                rgba[3] = xmm0.clamp(0.0, 1.0);
            }
            alloc_ns_color(rgba)
        }
        "colorWithPatternImage:" => {
            alloc_ns_color([0.16, 0.16, 0.18, 1.0])
        }
        "setFill" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                if let Some([r, g, b, a]) = read_ns_color_rgba(self_obj) {
                    darwin_gui::coregraphics::cg_context_set_rgb_fill_color(ctx, r, g, b, a);
                }
            }
            core::ptr::null_mut()
        }
        "setStroke" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                if let Some([r, g, b, a]) = read_ns_color_rgba(self_obj) {
                    darwin_gui::coregraphics::cg_context_set_rgb_stroke_color(ctx, r, g, b, a);
                }
            }
            core::ptr::null_mut()
        }
        "drawSwatchInRect:" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                if let Some([r, g, b, a]) = read_ns_color_rgba(self_obj) {
                    darwin_gui::coregraphics::cg_context_save_gstate(ctx);
                    darwin_gui::coregraphics::cg_context_set_rgb_fill_color(ctx, r, g, b, a);
                    darwin_gui::coregraphics::cg_context_fill_rect(ctx, stack_rect);
                    darwin_gui::coregraphics::cg_context_restore_gstate(ctx);
                }
            }
            core::ptr::null_mut()
        }
        "initWithStartingColor:endingColor:" => {
            if !self_obj.is_null() {
                let c0 = read_ns_color_rgba(a1).unwrap_or([0.22, 0.22, 0.25, 1.0]);
                let c1 = read_ns_color_rgba(a2 as *const c_void).unwrap_or([0.15, 0.15, 0.18, 1.0]);
                NS_GRADIENTS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, vec![(0.0, c0), (1.0, c1)]);
            }
            self_obj
        }
        "initWithColors:" | "initWithColors:atLocations:colorSpace:" => {
            if !self_obj.is_null() && !a1.is_null() {
                let count = cf::cf_array_get_count(a1).max(0) as usize;
                let mut stops = Vec::with_capacity(count);
                let has_locs = sname == "initWithColors:atLocations:colorSpace:" && a2 != 0;
                for i in 0..count.min(64) {
                    let col = cf::cf_array_get_value_at_index(a1, i as isize);
                    let rgba = read_ns_color_rgba(col).unwrap_or([0.2, 0.2, 0.22, 1.0]);
                    let loc = if has_locs {
                        unsafe { *(a2 as *const f64).add(i) }
                    } else if count <= 1 {
                        0.0
                    } else {
                        i as f64 / (count - 1) as f64
                    };
                    stops.push((loc.clamp(0.0, 1.0), rgba));
                }
                if !stops.is_empty() {
                    NS_GRADIENTS
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(self_obj as usize, stops);
                }
            }
            self_obj
        }
        "drawInRect:angle:" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                let stops = NS_GRADIENTS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).cloned())
                    .unwrap_or_else(|| vec![(0.0, [0.22, 0.22, 0.25, 1.0]), (1.0, [0.15, 0.15, 0.18, 1.0])]);
                let mut comps = Vec::with_capacity(stops.len() * 4);
                let mut locs = Vec::with_capacity(stops.len());
                for (loc, rgba) in &stops {
                    locs.push(*loc);
                    comps.extend_from_slice(rgba);
                }
                let grad = darwin_gui::coregraphics::cg_gradient_create_with_color_components(
                    core::ptr::null(),
                    comps.as_ptr(),
                    locs.as_ptr(),
                    stops.len(),
                );
                if !grad.is_null() {
                    let angle_rad = if xmm0.is_finite() { xmm0.to_radians() } else { 0.0 };
                    let cx = stack_rect.origin.x + stack_rect.size.width * 0.5;
                    let cy = stack_rect.origin.y + stack_rect.size.height * 0.5;
                    let (sa, ca) = angle_rad.sin_cos();
                    let half_span = (stack_rect.size.width * 0.5 * ca.abs()
                        + stack_rect.size.height * 0.5 * sa.abs())
                        .max(0.5);
                    let start = darwin_gui::coregraphics::CGPoint {
                        x: cx - ca * half_span,
                        y: cy - sa * half_span,
                    };
                    let end = darwin_gui::coregraphics::CGPoint {
                        x: cx + ca * half_span,
                        y: cy + sa * half_span,
                    };
                    darwin_gui::coregraphics::cg_context_save_gstate(ctx);
                    darwin_gui::coregraphics::cg_context_clip_to_rect(ctx, stack_rect);
                    darwin_gui::coregraphics::cg_context_draw_linear_gradient(ctx, grad, start, end, 3);
                    darwin_gui::coregraphics::cg_context_restore_gstate(ctx);
                    darwin_gui::coregraphics::cg_gradient_release(grad);
                }
            }
            core::ptr::null_mut()
        }
        "CGColor" => {
            let [r, g, b, a] = read_ns_color_rgba(self_obj).unwrap_or([0.2, 0.2, 0.2, 1.0]);
            darwin_gui::coregraphics::cg_color_create_generic_rgb(r, g, b, a)
        }
        "fillRect:" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                darwin_gui::coregraphics::cg_context_fill_rect(ctx, stack_rect);
            }
            core::ptr::null_mut()
        }
        "strokeRect:" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                darwin_gui::coregraphics::cg_context_stroke_rect(ctx, stack_rect);
            }
            core::ptr::null_mut()
        }
        "bezierPathWithRect:" | "bezierPathWithRoundedRect:xRadius:yRadius:" => {
            let obj = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSBEZIERPATH) as *mut c_void);
            if !obj.is_null() {
                let (rx, ry) = if sname == "bezierPathWithRoundedRect:xRadius:yRadius:" {
                    (
                        if xmm0.is_finite() { xmm0.max(0.0) } else { 0.0 },
                        if xmm1.is_finite() { xmm1.max(0.0) } else { 0.0 },
                    )
                } else {
                    (0.0, 0.0)
                };
                BEZIER_PATH_RECTS
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(
                        obj as usize,
                        BezierPathInfo {
                            rect: stack_rect,
                            rx,
                            ry,
                            line_width: 1.0,
                        },
                    );
            }
            obj
        }
        "setLineWidth:" => {
            if let Some(info) = BEZIER_PATH_RECTS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.get_mut(&(self_obj as usize)))
            {
                if xmm0.is_finite() && xmm0 >= 0.0 {
                    info.line_width = xmm0;
                }
            }
            core::ptr::null_mut()
        }
        "fill" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                if let Some(info) = BEZIER_PATH_RECTS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied())
                {
                    if info.rx > 0.0 || info.ry > 0.0 {
                        let p = darwin_gui::coregraphics::cg_path_create_with_rounded_rect(
                            info.rect,
                            info.rx,
                            info.ry,
                            core::ptr::null(),
                        );
                        if !p.is_null() {
                            darwin_gui::coregraphics::cg_context_begin_path(ctx);
                            darwin_gui::coregraphics::cg_context_add_path(ctx, p);
                            darwin_gui::coregraphics::cg_context_fill_path(ctx);
                            darwin_gui::coregraphics::cg_path_release(p);
                        }
                    } else {
                        darwin_gui::coregraphics::cg_context_fill_rect(ctx, info.rect);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "stroke" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                if let Some(info) = BEZIER_PATH_RECTS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied())
                {
                    darwin_gui::coregraphics::cg_context_save_gstate(ctx);
                    darwin_gui::coregraphics::cg_context_set_line_width(ctx, info.line_width);
                    if info.rx > 0.0 || info.ry > 0.0 {
                        let p = darwin_gui::coregraphics::cg_path_create_with_rounded_rect(
                            info.rect,
                            info.rx,
                            info.ry,
                            core::ptr::null(),
                        );
                        if !p.is_null() {
                            darwin_gui::coregraphics::cg_context_begin_path(ctx);
                            darwin_gui::coregraphics::cg_context_add_path(ctx, p);
                            darwin_gui::coregraphics::cg_context_stroke_path(ctx);
                            darwin_gui::coregraphics::cg_path_release(p);
                        }
                    } else {
                        darwin_gui::coregraphics::cg_context_stroke_rect(ctx, info.rect);
                    }
                    darwin_gui::coregraphics::cg_context_restore_gstate(ctx);
                }
            }
            core::ptr::null_mut()
        }
        "flushBuffer" => {
            let cgl_ctx = OPENGL_CONTEXTS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).map(|st| st.cgl_ctx))
                .unwrap_or(0);
            if cgl_ctx != 0 {
                darwin_gui::opengl::cgl_flush_drawable(cgl_ctx as *mut c_void);
            }
            core::ptr::null_mut()
        }
        "setValues:forParameter:" => {
            let cgl_ctx = OPENGL_CONTEXTS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).map(|st| st.cgl_ctx))
                .unwrap_or(0);
            if cgl_ctx != 0 {
                darwin_gui::opengl::cgl_set_parameter(
                    cgl_ctx as *mut c_void,
                    a2 as c_int,
                    a1 as *const c_int,
                );
            }
            core::ptr::null_mut()
        }
        "getValues:forParameter:" => {
            let cgl_ctx = OPENGL_CONTEXTS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).map(|st| st.cgl_ctx))
                .unwrap_or(0);
            if cgl_ctx != 0 {
                darwin_gui::opengl::cgl_get_parameter(
                    cgl_ctx as *mut c_void,
                    a2 as c_int,
                    a1 as *mut c_int,
                );
            }
            core::ptr::null_mut()
        }
        "setSubviews:" => {
            let parent = self_obj as usize;
            if let Some(old) = VIEW_SUBVIEWS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.remove(&parent))
            {
                let mut sg = VIEW_TO_SUPER.lock().unwrap();
                if let Some(smap) = sg.as_mut() {
                    for c in old {
                        if smap.get(&c).copied() == Some(parent) {
                            smap.remove(&c);
                        }
                    }
                }
            }
            if !a1.is_null() {
                let n = cf::cf_array_get_count(a1).clamp(0, 512);
                for i in 0..n {
                    let ch = cf::cf_array_get_value_at_index(a1, i) as usize;
                    if ch != 0 {
                        add_subview_impl(parent, ch, None);
                    }
                }
            }
            if let Some(win) = VIEW_TO_WINDOW
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&parent).copied())
            {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "addSubview:" | "addArrangedSubview:" => {
            add_subview_impl(self_obj as usize, a1 as usize, None);
            if let Some(win) = VIEW_TO_WINDOW
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
            {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "insertArrangedSubview:atIndex:" => {
            add_subview_impl(self_obj as usize, a1 as usize, None);
            let idx = a2;
            if let Some(vec) = VIEW_SUBVIEWS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.get_mut(&(self_obj as usize)))
            {
                if let Some(pos) = vec.iter().position(|&v| v == a1 as usize) {
                    let v = vec.remove(pos);
                    let target_pos = idx.min(vec.len());
                    vec.insert(target_pos, v);
                }
            }
            let is_split = NIB_VIEW_META
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .is_some_and(|m| m.class_name.contains("SplitView"));
            if is_split {
                let _ = msg_send0(self_obj, c"adjustSubviews");
            }
            if let Some(win) = VIEW_TO_WINDOW
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
            {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "removeArrangedSubview:" => {
            let win_opt = VIEW_TO_WINDOW
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(a1 as usize)).copied())
                .or_else(|| {
                    VIEW_TO_WINDOW
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&(self_obj as usize)).copied())
                });
            remove_from_superview_impl(a1 as usize);
            let is_split = NIB_VIEW_META
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .is_some_and(|m| m.class_name.contains("SplitView"));
            if is_split {
                let _ = msg_send0(self_obj, c"adjustSubviews");
            }
            if let Some(win) = win_opt {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "addSubview:positioned:relativeTo:" => {
            add_subview_impl(self_obj as usize, a1 as usize, Some((a2 as isize, a3)));
            if let Some(win) = VIEW_TO_WINDOW
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
            {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "removeFromSuperview" | "removeFromSuperviewWithoutNeedingDisplay" => {
            let win_opt = VIEW_TO_WINDOW
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied());
            remove_from_superview_impl(self_obj as usize);
            if let Some(win) = win_opt {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "replaceSubview:with:" => {
            let old_v = a1 as usize;
            let new_v = a2;
            if old_v != 0 {
                remove_from_superview_impl(old_v);
            }
            if new_v != 0 {
                add_subview_impl(self_obj as usize, new_v, None);
            }
            if let Some(win) = VIEW_TO_WINDOW
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
            {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "superview" => VIEW_TO_SUPER
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(self_obj as usize)).copied())
            .unwrap_or(0) as *mut c_void,
        "enclosingScrollView" => {
            let guard = VIEW_TO_SUPER.lock().unwrap();
            let mut cur = self_obj as usize;
            for _ in 0..16 {
                let Some(parent) = guard.as_ref().and_then(|m| m.get(&cur).copied()) else {
                    break;
                };
                if parent == 0 {
                    break;
                }
                let cls = obj_class_label(parent as *mut c_void);
                if cls.contains("ScrollView") {
                    return parent as *mut c_void;
                }
                cur = parent;
            }
            core::ptr::null_mut()
        }
        "tile" => {
            let sv = self_obj as usize;
            let sv_sz = WINDOW_FRAMES
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&sv).copied())
                .map(|r| r.size);
            if let Some(sz) = sv_sz {
                if sz.width > 0.0 && sz.height > 0.0 {
                    let children: Vec<usize> = VIEW_SUBVIEWS
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&sv).cloned())
                        .unwrap_or_default();
                    for ch in children {
                        let cls = obj_class_label(ch as *mut c_void);
                        if cls.contains("ClipView") {
                            let old_sz = WINDOW_FRAMES
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|m| m.get(&ch).copied())
                                .map(|r| r.size)
                                .unwrap_or_default();
                            WINDOW_FRAMES
                                .lock()
                                .unwrap()
                                .get_or_insert_with(HashMap::new)
                                .insert(
                                    ch,
                                    darwin_gui::coregraphics::CGRect {
                                        origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                                        size: sz,
                                    },
                                );
                            propagate_view_resize(ch, old_sz, sz);
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "hasVerticalScroller" => {
            let v = SCROLL_VIEW_FLAGS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).map(|f| f.0))
                .unwrap_or(true);
            (if v { 1usize } else { 0usize }) as *mut c_void
        }
        "hasHorizontalScroller" => {
            let v = SCROLL_VIEW_FLAGS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).map(|f| f.1))
                .unwrap_or(false);
            (if v { 1usize } else { 0usize }) as *mut c_void
        }
        "setHasVerticalScroller:" => {
            let b = (a1 as usize & 0xff) != 0;
            let mut g = SCROLL_VIEW_FLAGS.lock().unwrap();
            let e = g.get_or_insert_with(HashMap::new).entry(self_obj as usize).or_insert((true, false));
            e.0 = b;
            core::ptr::null_mut()
        }
        "setHasHorizontalScroller:" => {
            let b = (a1 as usize & 0xff) != 0;
            let mut g = SCROLL_VIEW_FLAGS.lock().unwrap();
            let e = g.get_or_insert_with(HashMap::new).entry(self_obj as usize).or_insert((true, false));
            e.1 = b;
            core::ptr::null_mut()
        }
        "verticalScroller" | "horizontalScroller" => {
            let is_vert = sname == "verticalScroller";
            let mut g = SCROLL_VIEW_SCROLLERS.lock().unwrap();
            let e = g.get_or_insert_with(HashMap::new).entry(self_obj as usize).or_insert((0, 0));
            let slot = if is_vert { &mut e.0 } else { &mut e.1 };
            if *slot == 0 {
                let sc = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSSCROLLER) as *mut c_void);
                *slot = sc as usize;
            }
            *slot as *mut c_void
        }
        "layout" | "layoutSubtreeIfNeeded" => {
            let v = self_obj as usize;
            if is_valid_ptr(v) {
                let sz = WINDOW_FRAMES
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&v).copied())
                    .map(|r| r.size);
                if let Some(sz) = sz {
                    if sz.width > 0.0 && sz.height > 0.0 {
                        propagate_view_resize(v, sz, sz);
                    }
                }
                if sname == "layoutSubtreeIfNeeded" {
                    let kids: Vec<usize> = VIEW_SUBVIEWS
                        .lock()
                        .unwrap()
                        .as_ref()
                        .and_then(|m| m.get(&v).cloned())
                        .unwrap_or_default();
                    let lay_sel = sel_register_name(c"layout".as_ptr());
                    for k in kids {
                        if is_valid_ptr(k) {
                            let imp = resolve_macho_imp(k as *mut c_void, lay_sel);
                            if imp != 0 {
                                let f: extern "C" fn(*mut c_void, *const c_char) =
                                    unsafe { core::mem::transmute(imp) };
                                f(k as *mut c_void, lay_sel);
                            }
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "updateConstraints" | "updateConstraintsForSubtreeIfNeeded" => {
            if sname == "updateConstraintsForSubtreeIfNeeded" && is_valid_ptr(self_obj as usize) {
                let kids: Vec<usize> = VIEW_SUBVIEWS
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).cloned())
                    .unwrap_or_default();
                let uc_sel = sel_register_name(c"updateConstraints".as_ptr());
                for k in kids {
                    if is_valid_ptr(k) {
                        let imp = resolve_macho_imp(k as *mut c_void, uc_sel);
                        if imp != 0 {
                            let f: extern "C" fn(*mut c_void, *const c_char) =
                                unsafe { core::mem::transmute(imp) };
                            f(k as *mut c_void, uc_sel);
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "wantsUpdateLayer" => core::ptr::null_mut(),
        "updateLayer" => core::ptr::null_mut(),
        "subviews" | "arrangedSubviews" => {
            let subs: Vec<*const c_void> = VIEW_SUBVIEWS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)))
                .map(|v| v.iter().map(|&p| p as *const c_void).collect())
                .unwrap_or_default();
            cf::cf_array_create(
                core::ptr::null(),
                subs.as_ptr(),
                subs.len() as isize,
                core::ptr::null(),
            )
        }
        "setWantsBestResolutionOpenGLSurface:" => {
            if !is_objc_class(self_obj) {
                VIEW_BEST_RES_GL
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, (a1 as usize & 0xff) != 0);
            }
            core::ptr::null_mut()
        }
        "wantsBestResolutionOpenGLSurface" => {
            let wants = VIEW_BEST_RES_GL
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                .unwrap_or(false);
            (if wants { 1usize } else { 0usize }) as *mut c_void
        }
        "retain" => objc_retain(self_obj),
        "release" => {
            objc_release(self_obj);
            core::ptr::null_mut()
        }
        "dealloc" => {
            if !dealloc_nsgl_object(self_obj) && !is_objc_class(self_obj) {
                remove_from_superview_impl(self_obj as usize);
                if let Some(children) = VIEW_SUBVIEWS
                    .lock()
                    .unwrap()
                    .as_mut()
                    .and_then(|m| m.remove(&(self_obj as usize)))
                {
                    let mut guard = VIEW_TO_SUPER.lock().unwrap();
                    if let Some(map) = guard.as_mut() {
                        for c in children {
                            map.remove(&c);
                        }
                    }
                }
                let _ = VIEW_HIDDEN
                    .lock()
                    .unwrap()
                    .as_mut()
                    .and_then(|m| m.remove(&(self_obj as usize)));
                let _ = VIEW_BEST_RES_GL
                    .lock()
                    .unwrap()
                    .as_mut()
                    .and_then(|m| m.remove(&(self_obj as usize)));
                let _ = VIEW_GL_CONTEXTS
                    .lock()
                    .unwrap()
                    .as_mut()
                    .and_then(|m| m.remove(&(self_obj as usize)));
                let _ = NSDATES
                    .lock()
                    .unwrap()
                    .as_mut()
                    .and_then(|m| m.remove(&(self_obj as usize)));
            }
            core::ptr::null_mut()
        }
        "copy" => {
            if self_obj.is_null() {
                return core::ptr::null_mut();
            }
            if is_ns_menu(self_obj) {
                let dst = objc_alloc((&raw const OBJC_CLASS_NSMENU) as *mut c_void);
                if !dst.is_null() {
                    menubar::clone_menu_into(self_obj as usize, dst as usize, || {
                        objc_alloc((&raw const OBJC_CLASS_NSMENUITEM) as *mut c_void) as usize
                    });
                    return dst;
                }
            }
            let set_clone = MUTABLE_SETS
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).cloned());
            if let Some(items) = set_clone {
                let dst = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
                if !dst.is_null() {
                    MUTABLE_SETS
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(dst as usize, items);
                }
                return dst;
            }
            let tid = cf::cf_get_type_id(self_obj);
            if tid == cf::cf_array_get_type_id() {
                return cf::cf_array_create_mutable_copy(core::ptr::null(), 0, self_obj);
            }
            if tid == cf::cf_dictionary_get_type_id() {
                let n = cf::cf_dictionary_get_count(self_obj).max(0) as usize;
                let mut keys = vec![core::ptr::null::<c_void>(); n];
                let mut vals = vec![core::ptr::null::<c_void>(); n];
                if n > 0 {
                    cf::cf_dictionary_get_keys_and_values(
                        self_obj,
                        keys.as_mut_ptr(),
                        vals.as_mut_ptr(),
                    );
                }
                return cf::cf_dictionary_create(
                    core::ptr::null(),
                    keys.as_ptr(),
                    vals.as_ptr(),
                    n as isize,
                    core::ptr::null(),
                    core::ptr::null(),
                );
            }
            self_obj
        }
        "self" | "autorelease" => self_obj,
        _ => {
            if trace_unknown_sel() {
                eprintln!("[macrun-unknown-sel] -[{} {sname}] (self=0x{:x})", obj_class_label(self_obj), self_obj as usize);
            }
            core::ptr::null_mut()
        }
    }
}

fn trace_unknown_sel() -> bool {
    static CACHED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CACHED.get_or_init(|| std::env::var_os("MACRUN_TRACE_UNKNOWN").is_some())
}

fn obj_class_label(obj: *mut c_void) -> String {
    if obj.is_null() {
        return "nil".into();
    }
    if cf::read_cf_string(obj).is_some() {
        return "NSString".into();
    }
    let cls = objc_class_of(obj as *const c_void) as usize;
    macho_class_name(cls).map(|s| s.to_string()).unwrap_or_else(|| "?".into())
}

/// `MACRUN_TRACE_SEL=sel1,sel2` prints guest dispatches of the listed selectors.
fn trace_sel_filter() -> &'static Option<Vec<String>> {
    static CACHED: std::sync::OnceLock<Option<Vec<String>>> = std::sync::OnceLock::new();
    CACHED.get_or_init(|| {
        std::env::var("MACRUN_TRACE_SEL")
            .ok()
            .map(|v| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
    })
}

/// System V AMD64 hidden `sret` return for struct-returning ObjC methods (> 16 bytes),
/// such as `-[NSProcessInfo operatingSystemVersion]` (24-byte `NSOperatingSystemVersion`).
pub extern "C" fn objc_msg_send_stret(
    sret: *mut c_void,
    self_obj: *mut c_void,
    sel: *const c_char,
    _a1: usize,
    _a2: usize,
    _a3: usize,
    stack_rect: darwin_gui::coregraphics::CGRect,
) -> *mut c_void {
    let sname = sel_str(sel);
    if trace_objc() {
        eprintln!("[macrun-objc-stret] {sname}");
    }
    if !sret.is_null() {
        match sname {
            "duration" => {
                if let Some(t) = crate::avfoundation::av_duration_cmtime(self_obj as usize) {
                    unsafe { *(sret as *mut crate::media::CMTime) = t };
                } else {
                    unsafe { core::ptr::write_bytes(sret as *mut u8, 0, 24) };
                }
            }
            "timeRange" => {
                if let Some(r) = crate::avfoundation::av_time_range(self_obj as usize) {
                    unsafe { *(sret as *mut crate::media::CMTimeRange) = r };
                } else {
                    unsafe { core::ptr::write_bytes(sret as *mut u8, 0, 48) };
                }
            }
            "operatingSystemVersion" => unsafe {
                let os = darwin_sys::os_version::active_os_strings();
                let ver = sret as *mut NsOperatingSystemVersion;
                (*ver).major = os.major as i64;
                (*ver).minor = os.minor as i64;
                (*ver).patch = os.patch as i64;
            },
            "boundingRectForFont" => unsafe {
                *(sret as *mut darwin_gui::coregraphics::CGRect) =
                    darwin_gui::coretext::ct_font_get_bbox(self_obj);
            },
            "convertRectToBacking:"
            | "convertRectFromBacking:"
            | "contentRectForFrameRect:"
            | "frameRectForContentRect:"
            | "contentRectForFrameRect:styleMask:"
            | "frameRectForContentRect:styleMask:" => unsafe {
                *(sret as *mut darwin_gui::coregraphics::CGRect) = sanitize_rect(stack_rect);
            },
            "convertRect:toView:" => unsafe {
                *(sret as *mut darwin_gui::coregraphics::CGRect) =
                    convert_rect_impl(self_obj as usize, stack_rect, _a1, true);
            },
            "convertRect:fromView:" => unsafe {
                *(sret as *mut darwin_gui::coregraphics::CGRect) =
                    convert_rect_impl(self_obj as usize, stack_rect, _a1, false);
            },
            "convertRectToScreen:" => {
                sync_window_origin_from_x11(self_obj as usize);
                let frame = window_frame_or_default(self_obj as usize);
                let ox = if stack_rect.origin.x.is_finite() {
                    stack_rect.origin.x
                } else {
                    0.0
                };
                let oy = if stack_rect.origin.y.is_finite() {
                    stack_rect.origin.y
                } else {
                    0.0
                };
                let sw = if stack_rect.size.width.is_finite() {
                    stack_rect.size.width
                } else {
                    0.0
                };
                let sh = if stack_rect.size.height.is_finite() {
                    stack_rect.size.height
                } else {
                    0.0
                };
                unsafe {
                    *(sret as *mut darwin_gui::coregraphics::CGRect) =
                        darwin_gui::coregraphics::CGRect {
                            origin: darwin_gui::coregraphics::CGPoint {
                                x: frame.origin.x + ox,
                                y: frame.origin.y + oy,
                            },
                            size: darwin_gui::coregraphics::CGSize {
                                width: sw,
                                height: sh,
                            },
                        };
                }
            }
            "convertRectFromScreen:" => {
                sync_window_origin_from_x11(self_obj as usize);
                let frame = window_frame_or_default(self_obj as usize);
                let ox = if stack_rect.origin.x.is_finite() {
                    stack_rect.origin.x
                } else {
                    0.0
                };
                let oy = if stack_rect.origin.y.is_finite() {
                    stack_rect.origin.y
                } else {
                    0.0
                };
                let sw = if stack_rect.size.width.is_finite() {
                    stack_rect.size.width
                } else {
                    0.0
                };
                let sh = if stack_rect.size.height.is_finite() {
                    stack_rect.size.height
                } else {
                    0.0
                };
                unsafe {
                    *(sret as *mut darwin_gui::coregraphics::CGRect) =
                        darwin_gui::coregraphics::CGRect {
                            origin: darwin_gui::coregraphics::CGPoint {
                                x: ox - frame.origin.x,
                                y: oy - frame.origin.y,
                            },
                            size: darwin_gui::coregraphics::CGSize {
                                width: sw,
                                height: sh,
                            },
                        };
                }
            }
            "frame" | "visibleFrame" | "bounds" | "documentVisibleRect" => {
                if sname == "frame" {
                    sync_window_origin_from_x11(self_obj as usize);
                }
                let stored = {
                    let guard = WINDOW_FRAMES.lock().unwrap();
                    let map = guard.as_ref();
                    let self_frame = map.and_then(|m| m.get(&(self_obj as usize)).copied());
                    self_frame.or_else(|| {
                        if sname == "bounds" || sname == "documentVisibleRect" {
                            VIEW_TO_WINDOW
                                .lock()
                                .unwrap()
                                .as_ref()
                                .and_then(|vw| vw.get(&(self_obj as usize)).copied())
                                .and_then(|w| map.and_then(|m| m.get(&w).copied()))
                        } else {
                            None
                        }
                    })
                };
                let rect_val = if let Some(r) = stored {
                    if sname == "bounds" || sname == "documentVisibleRect" {
                        darwin_gui::coregraphics::CGRect {
                            origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                            size: r.size,
                        }
                    } else {
                        r
                    }
                } else {
                    let (w, h) = darwin_gui::x11_backend::screen_dimensions();
                    darwin_gui::coregraphics::CGRect {
                        origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                        size: darwin_gui::coregraphics::CGSize {
                            width: w,
                            height: h,
                        },
                    }
                };
                unsafe {
                    *(sret as *mut darwin_gui::coregraphics::CGRect) = rect_val;
                }
            }
            _ => unsafe {
                core::ptr::write_bytes(sret as *mut u8, 0, 32);
            },
        }
    }
    sret
}

pub extern "C" fn objc_msg_send_fpret(self_obj: *mut c_void, sel: *const c_char) -> f64 {
    match sel_str(sel) {
        "backingScaleFactor" | "userSpaceScaleFactor" => 1.0,
        "systemUptime" => objc_system_uptime(self_obj, sel),
        "timeIntervalSinceNow" => ns_date_abs_time(self_obj as usize)
            .map(|t| t - current_cf_absolute_time())
            .unwrap_or(0.0),
        "timeIntervalSinceReferenceDate" => {
            if is_objc_class(self_obj) {
                current_cf_absolute_time()
            } else {
                ns_date_abs_time(self_obj as usize).unwrap_or(0.0)
            }
        }
        "timeIntervalSince1970" => ns_date_abs_time(self_obj as usize)
            .map(|t| t + NSDATE_EPOCH_OFFSET)
            .unwrap_or(0.0),
        _ => 0.0,
    }
}

pub extern "C" fn objc_set_associated_object(
    obj: *mut c_void,
    key: *const c_void,
    value: *mut c_void,
    _policy: usize,
) {
    let mut guard = ASSOC_OBJECTS.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    if value.is_null() {
        map.remove(&(obj as usize, key as usize));
    } else {
        map.insert((obj as usize, key as usize), value as usize);
    }
}

pub extern "C" fn objc_get_associated_object(obj: *const c_void, key: *const c_void) -> *mut c_void {
    let guard = ASSOC_OBJECTS.lock().unwrap();
    guard
        .as_ref()
        .and_then(|m| m.get(&(obj as usize, key as usize)).copied())
        .map(|p| p as *mut c_void)
        .unwrap_or(core::ptr::null_mut())
}

pub extern "C" fn objc_get_property(
    obj: *const c_void,
    _sel: *const c_char,
    offset: isize,
    _atomic: u8,
) -> *mut c_void {
    if obj.is_null() || offset < 0 {
        return core::ptr::null_mut();
    }
    unsafe { *((obj as *const u8).offset(offset) as *const *mut c_void) }
}

pub extern "C" fn objc_set_property(
    obj: *mut c_void,
    _sel: *const c_char,
    offset: isize,
    new_val: *mut c_void,
    _atomic: u8,
    _copy: u8,
) {
    if obj.is_null() || offset < 0 {
        return;
    }
    unsafe { *((obj as *mut u8).offset(offset) as *mut *mut c_void) = new_val };
}

pub extern "C" fn objc_set_property_simple(
    obj: *mut c_void,
    _sel: *const c_char,
    new_val: *mut c_void,
    offset: isize,
) {
    if obj.is_null() || offset < 0 {
        return;
    }
    unsafe { *((obj as *mut u8).offset(offset) as *mut *mut c_void) = new_val };
}

pub extern "C" fn sel_register_name(name: *const c_char) -> *const c_char {
    if name.is_null() {
        return core::ptr::null();
    }
    let s = unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned();
    let mut guard = SELECTORS.lock().unwrap();
    let map = guard.get_or_insert_with(HashMap::new);
    if let Some(&ptr) = map.get(&s) {
        return ptr as *const c_char;
    }
    let leaked = CString::new(s.as_str()).unwrap().into_raw() as usize;
    map.insert(s, leaked);
    leaked as *const c_char
}

pub extern "C" fn objc_look_up_class(name: *const c_char) -> *const c_void {
    if name.is_null() {
        return core::ptr::null();
    }
    let s = unsafe { CStr::from_ptr(name) }.to_string_lossy();
    match s.as_ref() {
        "NSObject" => return (&raw const OBJC_CLASS_NSOBJECT) as *const c_void,
        "NSProcessInfo" => return (&raw const OBJC_CLASS_NSPROCESSINFO) as *const c_void,
        "NSBundle" => return (&raw const OBJC_CLASS_NSBUNDLE) as *const c_void,
        "NSString" => return (&raw const OBJC_CLASS_NSSTRING) as *const c_void,
        "NSAutoreleasePool" => return (&raw const OBJC_CLASS_NSAUTORELEASEPOOL) as *const c_void,
        "NSNotificationCenter" => {
            return (&raw const OBJC_CLASS_NSNOTIFICATIONCENTER) as *const c_void;
        }
        "NSLocale" => return (&raw const OBJC_CLASS_NSLOCALE) as *const c_void,
        "NSUserDefaults" => return (&raw const OBJC_CLASS_NSUSERDEFAULTS) as *const c_void,
        "NSFileManager" => return (&raw const OBJC_CLASS_NSFILEMANAGER) as *const c_void,
        "NSThread" => return (&raw const OBJC_CLASS_NSTHREAD) as *const c_void,
        "NSRunLoop" => return (&raw const OBJC_CLASS_NSRUNLOOP) as *const c_void,
        "NSDate" => return (&raw const OBJC_CLASS_NSDATE) as *const c_void,
        "NSApplication" => return (&raw const OBJC_CLASS_NSAPPLICATION) as *const c_void,
        "NSScreen" => return (&raw const OBJC_CLASS_NSSCREEN) as *const c_void,
        "NSWindow" => return (&raw const OBJC_CLASS_NSWINDOW) as *const c_void,
        "NSPanel" => return (&raw const OBJC_CLASS_NSPANEL) as *const c_void,
        "NSView" => return (&raw const OBJC_CLASS_NSVIEW) as *const c_void,
        "NSImage" => return (&raw const OBJC_CLASS_NSIMAGE) as *const c_void,
        "NSFont" => return (&raw const OBJC_CLASS_NSFONT) as *const c_void,
        "NSFontManager" => return (&raw const OBJC_CLASS_NSFONTMANAGER) as *const c_void,
        "NSAlert" => return (&raw const OBJC_CLASS_NSALERT) as *const c_void,
        "NSButton" => return (&raw const OBJC_CLASS_NSBUTTON) as *const c_void,
        "NSPopUpButton" => return (&raw const OBJC_CLASS_NSPOPUPBUTTON) as *const c_void,
        "NSPopUpButtonCell" => return (&raw const OBJC_CLASS_NSPOPUPBUTTONCELL) as *const c_void,
        "NSTextField" => return (&raw const OBJC_CLASS_NSTEXTFIELD) as *const c_void,
        "NSOpenPanel" => return (&raw const OBJC_CLASS_NSOPENPANEL) as *const c_void,
        "NSSavePanel" => return (&raw const OBJC_CLASS_NSSAVEPANEL) as *const c_void,
        "NSOpenGLContext" => return (&raw const OBJC_CLASS_NSOPENGLCONTEXT) as *const c_void,
        "NSOpenGLPixelFormat" => {
            return (&raw const OBJC_CLASS_NSOPENGLPIXELFORMAT) as *const c_void;
        }
        "CALayer" => return (&raw const OBJC_CLASS_CALAYER) as *const c_void,
        "CATransaction" => return (&raw const OBJC_CLASS_CATRANSACTION) as *const c_void,
        "NSBitmapImageRep" => return (&raw const OBJC_CLASS_NSBITMAPIMAGEREP) as *const c_void,
        "NSGraphicsContext" => return (&raw const OBJC_CLASS_NSGRAPHICSCONTEXT) as *const c_void,
        "NSArray" => return (&raw const OBJC_CLASS_NSARRAY) as *const c_void,
        "NSConstantArray" => return (&raw const OBJC_CLASS_NSCONSTANTARRAY) as *const c_void,
        "NSData" => return (&raw const OBJC_CLASS_NSDATA) as *const c_void,
        "NSTimeZone" => return (&raw const OBJC_CLASS_NSTIMEZONE) as *const c_void,
        "NSHost" => return (&raw const OBJC_CLASS_NSHOST) as *const c_void,
        "NSUUID" => return (&raw const OBJC_CLASS_NSUUID) as *const c_void,
        "MTLCaptureManager" => return (&raw const OBJC_CLASS_MTLCAPTUREMANAGER) as *const c_void,
        "MTLCompileOptions" => return (&raw const OBJC_CLASS_MTLCOMPILEOPTIONS) as *const c_void,
        "MTLComputePipelineDescriptor" => return (&raw const OBJC_CLASS_MTLCOMPUTEPIPELINEDESCRIPTOR) as *const c_void,
        "MTLDepthStencilDescriptor" => return (&raw const OBJC_CLASS_MTLDEPTHSTENCILDESCRIPTOR) as *const c_void,
        "MTLRenderPassDescriptor" => return (&raw const OBJC_CLASS_MTLRENDERPASSDESCRIPTOR) as *const c_void,
        "MTLRenderPipelineDescriptor" => return (&raw const OBJC_CLASS_MTLRENDERPIPELINEDESCRIPTOR) as *const c_void,
        "MTLSamplerDescriptor" => return (&raw const OBJC_CLASS_MTLSAMPLERDESCRIPTOR) as *const c_void,
        "MTLStageInputOutputDescriptor" => return (&raw const OBJC_CLASS_MTLSTAGEINPUTOUTPUTDESCRIPTOR) as *const c_void,
        "MTLStencilDescriptor" => return (&raw const OBJC_CLASS_MTLSTENCILDESCRIPTOR) as *const c_void,
        "MTLTextureDescriptor" => return (&raw const OBJC_CLASS_MTLTEXTUREDESCRIPTOR) as *const c_void,
        "MTLVertexDescriptor" => return (&raw const OBJC_CLASS_MTLVERTEXDESCRIPTOR) as *const c_void,
        _ => {}
    }
    if let Some(p) = crate::objc_extra::lookup_extra_class(s.as_ref()) {
        return p;
    }
    let registered = CLASSES
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(s.as_ref()).copied());
    if let Some(p) = registered {
        return p as *const c_void;
    }
    lookup_guest_class(s.as_ref())
}

// ============================================================================
// Guest (Mach-O `__objc_classlist`) class registry
// ============================================================================

/// Name -> class pointer for every class compiled into a loaded guest image, plus the number of
/// dyld images already indexed (new `dlopen`ed images are indexed incrementally on lookup miss).
static GUEST_CLASS_INDEX: Mutex<(usize, Option<HashMap<String, usize>>)> = Mutex::new((0, None));

const MH_MAGIC_64_LE: u32 = 0xfeed_facf;
const LC_SEGMENT_64_CMD: u32 = 0x19;
/// `class_ro_t::ivars` (after flags/instanceStart/instanceSize/reserved/ivarLayout/name/baseMethods/baseProtocols).
const CLASS_RO_IVARS_OFFSET: usize = 48;

fn macho_class_name(cls: usize) -> Option<&'static str> {
    if !is_valid_ptr(cls) {
        return None;
    }
    let mc = unsafe { &*(cls as *const MachOObjcClass) };
    if mc.vtable as usize == OBJC_CLASS_MAGIC {
        let name = unsafe { (*(cls as *const ObjcClass)).name };
        return (!name.is_null())
            .then(|| unsafe { CStr::from_ptr(name) }.to_str().ok())
            .flatten();
    }
    let ro = mc.data & !7usize;
    if !is_valid_ptr(ro) {
        return None;
    }
    let name = unsafe { (*(ro as *const MachOClassRo)).name };
    if (name as usize) < 0x10000 || (name as usize) >= 0x0000_7fff_ffff_ffff {
        return None;
    }
    unsafe { CStr::from_ptr(name) }.to_str().ok()
}

/// Collect `(class name, class ptr)` from every `__objc_classlist` section of a mapped image.
fn scan_image_classlist(header: usize, slide: isize, out: &mut HashMap<String, usize>) {
    if !is_valid_ptr(header) || unsafe { *(header as *const u32) } != MH_MAGIC_64_LE {
        return;
    }
    let ncmds = unsafe { *((header + 16) as *const u32) } as usize;
    let sizeofcmds = unsafe { *((header + 20) as *const u32) } as usize;
    let mut cmd = header + 32;
    let cmds_end = cmd + sizeofcmds;
    for _ in 0..ncmds.min(4096) {
        if cmd + 8 > cmds_end {
            break;
        }
        let (lc, lc_size) = unsafe { (*(cmd as *const u32), *((cmd + 4) as *const u32) as usize) };
        if lc_size < 8 {
            break;
        }
        if lc == LC_SEGMENT_64_CMD && lc_size >= 72 {
            let nsects = unsafe { *((cmd + 64) as *const u32) } as usize;
            for i in 0..nsects.min((lc_size - 72) / 80) {
                let sect = cmd + 72 + i * 80;
                let sectname = unsafe { core::slice::from_raw_parts(sect as *const u8, 16) };
                if !sectname.starts_with(b"__objc_classlist") {
                    continue;
                }
                let addr = unsafe { *((sect + 32) as *const u64) } as isize;
                let size = unsafe { *((sect + 40) as *const u64) } as usize;
                let base = addr.wrapping_add(slide) as usize;
                if !is_valid_ptr(base) {
                    continue;
                }
                for j in 0..size / 8 {
                    let cls = unsafe { core::ptr::read_unaligned((base + j * 8) as *const usize) };
                    if let Some(name) = macho_class_name(cls) {
                        out.entry(name.to_string()).or_insert(cls);
                    }
                }
            }
        }
        cmd += lc_size;
    }
}

/// Resolve a class defined by a loaded guest image (main executable, bundled frameworks, plugins).
/// Main executables rarely export `_OBJC_CLASS_$_*`, so `objc_getClass("AppDelegate")`,
/// `NSClassFromString(...)` and `NSPrincipalClass` lookups go through `__objc_classlist` instead.
pub(crate) fn lookup_guest_class(name: &str) -> *const c_void {
    if name.is_empty() {
        return core::ptr::null();
    }
    {
        let guard = GUEST_CLASS_INDEX.lock().unwrap();
        if let Some(&p) = guard.1.as_ref().and_then(|m| m.get(name)) {
            return p as *const c_void;
        }
    }
    let count = darwin_dyld::runtime::rt_dyld_image_count() as usize;
    let start = GUEST_CLASS_INDEX.lock().unwrap().0;
    if count <= start {
        return core::ptr::null();
    }
    // Query dyld before taking our own lock (dyld locks its runtime per call).
    let images: Vec<(usize, isize)> = (start..count)
        .map(|i| {
            (
                darwin_dyld::runtime::rt_dyld_get_image_header(i as u32) as usize,
                darwin_dyld::runtime::rt_dyld_get_image_vmaddr_slide(i as u32),
            )
        })
        .collect();
    let mut found = HashMap::new();
    for (hdr, slide) in images {
        scan_image_classlist(hdr, slide, &mut found);
    }
    let mut guard = GUEST_CLASS_INDEX.lock().unwrap();
    guard.0 = guard.0.max(count);
    let map = guard.1.get_or_insert_with(HashMap::new);
    for (k, v) in found {
        map.entry(k).or_insert(v);
    }
    map.get(name)
        .map(|&p| p as *const c_void)
        .unwrap_or(core::ptr::null())
}

/// True when `cls` is a class object that is (or inherits from) `ancestor`.
fn class_inherits_from(cls: *const c_void, ancestor: *const c_void) -> bool {
    let mut cur = cls as *const MachOObjcClass;
    for _ in 0..64 {
        if !is_valid_ptr(cur as usize) {
            return false;
        }
        if cur as *const c_void == ancestor {
            return true;
        }
        let next = unsafe { (*cur).superclass };
        if next == cur {
            return false;
        }
        cur = next;
    }
    false
}

/// Byte offset of the first ivar named one of `names`, searching guest classes from `cls` upward.
fn find_ivar_offset(cls: *const c_void, names: &[&str]) -> Option<usize> {
    let mut cur = cls as *const MachOObjcClass;
    for _ in 0..64 {
        if !is_valid_ptr(cur as usize) {
            return None;
        }
        let mc = unsafe { &*cur };
        if mc.vtable as usize != OBJC_CLASS_MAGIC {
            let ro = mc.data & !7usize;
            if is_valid_ptr(ro) {
                let ivars = unsafe { *((ro + CLASS_RO_IVARS_OFFSET) as *const usize) };
                if is_valid_ptr(ivars) {
                    let entsize = (unsafe { *(ivars as *const u32) } & 0xffff) as usize;
                    let count = unsafe { *((ivars + 4) as *const u32) } as usize;
                    if entsize >= 32 && count <= 65536 {
                        for i in 0..count {
                            let ent = ivars + 8 + i * entsize;
                            let off_ptr = unsafe { *(ent as *const usize) };
                            let name_ptr = unsafe { *((ent + 8) as *const usize) };
                            if !(0x10000..0x0000_7fff_ffff_ffff).contains(&name_ptr)
                                || !(0x10000..0x0000_7fff_ffff_ffff).contains(&off_ptr)
                            {
                                continue;
                            }
                            let ivar_name = unsafe { CStr::from_ptr(name_ptr as *const c_char) };
                            if names.iter().any(|n| ivar_name.to_bytes() == n.as_bytes()) {
                                return Some(unsafe { *(off_ptr as *const u32) } as usize);
                            }
                        }
                    }
                }
            }
        }
        if mc.superclass == cur {
            return None;
        }
        cur = mc.superclass;
    }
    None
}

// ============================================================================
// NSApplication bootstrap (`+sharedApplication`, `NSApplicationMain`, main nib, launch sequence)
// ============================================================================

fn msg_send0(obj: *mut c_void, sel: &CStr) -> *mut c_void {
    let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    f(obj, sel_register_name(sel.as_ptr()))
}

fn msg_send1(obj: *mut c_void, sel: *const c_char, arg: *mut c_void) -> *mut c_void {
    let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    f(obj, sel, arg)
}

fn msg_send2(
    obj: *mut c_void,
    sel: *const c_char,
    arg1: *mut c_void,
    arg2: *mut c_void,
) -> *mut c_void {
    let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    f(obj, sel, arg1, arg2)
}

fn appkit_trace() -> bool {
    std::env::var_os("MACRUN_TRACE_APPKIT").is_some() || std::env::var_os("MACRUN_TRACE_OBJC").is_some()
}

/// `+[NSApplication sharedApplication]`: returns the existing `NSApp`, or creates it. When sent to a
/// guest subclass (`NSPrincipalClass`), a real instance of that subclass becomes `NSApp` so its
/// overrides (`-sendEvent:`, `-terminate:`, custom IBOutlets/ivars...) are honored.
fn shared_application(cls: *mut c_void) -> *mut c_void {
    let existing = unsafe { *(&raw const DARWIN_NSAPP) };
    if !existing.is_null() {
        return existing;
    }
    let builtin = (&raw const OBJC_CLASS_NSAPPLICATION) as *const c_void;
    if is_objc_class(cls) && cls as *const c_void != builtin && class_inherits_from(cls, builtin) {
        let inst = objc_alloc(cls);
        if !inst.is_null() {
            // AppKit publishes NSApp from -[NSApplication init], before subclass init code runs.
            unsafe { DARWIN_NSAPP = inst };
            let init_sel = sel_register_name(c"init".as_ptr());
            let imp = resolve_macho_imp(inst, init_sel);
            if imp != 0 {
                let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
                    unsafe { core::mem::transmute(imp) };
                let r = f(inst, init_sel);
                if !r.is_null() && r != inst {
                    unsafe { DARWIN_NSAPP = r };
                }
            }
            if appkit_trace() {
                eprintln!(
                    "[macrun-appkit] NSApp = <{} 0x{:x}>",
                    macho_class_name(cls as usize).unwrap_or("?"),
                    nsapp_ptr() as usize
                );
            }
            return nsapp_ptr();
        }
    }
    let app = (&raw const NSAPP_SINGLETON) as *mut c_void;
    unsafe { DARWIN_NSAPP = app };
    app
}

/// Deliver an `NSApplication` lifecycle callback to the app delegate and notification observers.
fn notify_app_lifecycle(delegate_sel: &CStr, notification: &str) {
    let app = nsapp_ptr();
    let del = app_delegate();
    if del != 0 {
        let sel = sel_register_name(delegate_sel.as_ptr());
        let imp = resolve_macho_imp(del as *mut c_void, sel);
        if imp != 0 {
            let notif = NsNotificationObj {
                isa: &raw const OBJC_CLASS_NSNOTIFICATION,
                name: cf::create_cf_string_from_str(notification),
                object: app,
                user_info: core::ptr::null_mut(),
            };
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                unsafe { core::mem::transmute(imp) };
            f(del as *mut c_void, sel, (&raw const notif) as *mut c_void);
        }
    }
    post_ns_notification(notification, app);
}

/// `-[NSApplication finishLaunching]` launch sequence (runs once).
fn app_finish_launching() {
    if APP_LAUNCHED.swap(true, Ordering::AcqRel) {
        return;
    }
    if appkit_trace() {
        eprintln!("[macrun-appkit] finishLaunching (delegate=0x{:x})", app_delegate());
    }
    notify_app_lifecycle(
        c"applicationWillFinishLaunching:",
        "NSApplicationWillFinishLaunchingNotification",
    );
    notify_app_lifecycle(
        c"applicationDidFinishLaunching:",
        "NSApplicationDidFinishLaunchingNotification",
    );
    activate_app_if_needed();
    // Standard AppKit untitled document open if no visible window was opened during launch.
    let any_visible = WINDOW_VISIBLE
        .lock()
        .unwrap()
        .as_ref()
        .map(|m| m.values().any(|&v| v))
        .unwrap_or(false);
    if !any_visible {
        let app = nsapp_ptr();
        let del = app_delegate();
        let mut should_open = default_document_type_and_class().1.is_some();
        if del != 0 {
            let sel = sel_register_name(c"applicationShouldOpenUntitledFile:".as_ptr());
            let imp = resolve_macho_imp(del as *mut c_void, sel);
            if imp != 0 {
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> u8 =
                    unsafe { core::mem::transmute(imp) };
                should_open = f(del as *mut c_void, sel, app) != 0;
            }
        }
        if appkit_trace() {
            eprintln!("[macrun-appkit] finishLaunching: any_visible=false should_open={should_open}");
        }
        if should_open {
            let mut handled = false;
            if del != 0 {
                let sel = sel_register_name(c"applicationOpenUntitledFile:".as_ptr());
                let imp = resolve_macho_imp(del as *mut c_void, sel);
                if imp != 0 {
                    let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> u8 =
                        unsafe { core::mem::transmute(imp) };
                    handled = f(del as *mut c_void, sel, app) != 0;
                }
            }
            if appkit_trace() {
                eprintln!("[macrun-appkit] finishLaunching: applicationOpenUntitledFile handled={handled}");
            }
            if !handled {
                let dc = SHARED_DOC_CONTROLLER.load(Ordering::Acquire) as *mut c_void;
                if !dc.is_null() {
                    if appkit_trace() {
                        eprintln!("[macrun-appkit] opening untitled document via NSDocumentController 0x{:x}", dc as usize);
                    }
                    msg_send2(
                        dc,
                        sel_register_name(c"openUntitledDocumentAndDisplay:error:".as_ptr()),
                        1usize as *mut c_void,
                        core::ptr::null_mut(),
                    );
                }
            }
        }
    }
    // Drain immediate (afterDelay:0) coalesced UI updates before main loop starts.
    for _ in 0..4 {
        if pump_delayed_performs() == 0 {
            break;
        }
    }
    if std::env::var_os("MACRUN_TRACE_MENUS").is_some() {
        let mm = menubar::main_menu();
        for item in menubar::menu_items(mm) {
            let sub = menubar::item_submenu(item);
            let title = menubar::menu_title(sub);
            if title == "Cues" {
                notify_menu_will_open(sub);
            }
            let sub_items: Vec<String> = menubar::menu_items(sub)
                .into_iter()
                .map(|it| menubar::item_title(it))
                .collect();
            eprintln!("[macrun-menus] {title:?} ({} items): {:?}", sub_items.len(), &sub_items[..sub_items.len().min(10)]);
        }
    }
}

/// `applicationShouldTerminate:` / `applicationWillTerminate:` for `-terminate:` in NSApplicationMain mode.
/// Returns false when the delegate replied `NSTerminateCancel`.
fn app_should_terminate() -> bool {
    let app = nsapp_ptr();
    let del = app_delegate();
    if del != 0 {
        let sel = sel_register_name(c"applicationShouldTerminate:".as_ptr());
        let imp = resolve_macho_imp(del as *mut c_void, sel);
        if imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> usize =
                unsafe { core::mem::transmute(imp) };
            // NSTerminateCancel = 0, NSTerminateNow = 1, NSTerminateLater = 2 (treated as now).
            if f(del as *mut c_void, sel, app) == 0 {
                return false;
            }
        }
    }
    notify_app_lifecycle(c"applicationWillTerminate:", "NSApplicationWillTerminateNotification");
    true
}

/// Blocking `-[NSApplication run]` used once `NSApplicationMain` owns the process.
fn run_app_main_loop(app: *mut c_void) {
    if !APP_LAUNCHED.load(Ordering::Acquire) {
        // Dispatch through objc_msgSend so guest `-finishLaunching` overrides run (they call super).
        msg_send0(app, c"finishLaunching");
        app_finish_launching();
    }
    APP_STOPPED.store(false, Ordering::Release);
    APP_IS_RUNNING.store(true, Ordering::Release);
    while !APP_STOPPED.load(Ordering::Acquire) {
        let xcnt = pump_x11_events();
        let fired = cf::pump_main_runloop() + pump_delayed_performs();
        flush_dirty_layers();
        if xcnt == 0 && fired == 0 {
            cf::wait_main_runloop(0.016);
        }
    }
    APP_IS_RUNNING.store(false, Ordering::Release);
}

/// Wire one nib outlet: guest setter (`-setFoo:`), then ivar (`foo` / `_foo`), then built-in setters.
fn connect_nib_outlet(src: *mut c_void, label: &str, dst: *mut c_void) -> bool {
    if label.is_empty() || src.is_null() {
        return false;
    }
    let mut chars = label.chars();
    let first = chars.next().map(|c| c.to_ascii_uppercase()).unwrap_or('_');
    let Ok(setter) = CString::new(format!("set{first}{}:", chars.as_str())) else {
        return false;
    };
    let sel = sel_register_name(setter.as_ptr());
    if resolve_macho_imp(src, sel) != 0 {
        msg_send1(src, sel, dst);
        return true;
    }
    let cls = unsafe { *(src as *const *const c_void) };
    let underscored = format!("_{label}");
    if let Some(off) = find_ivar_offset(cls, &[label, underscored.as_str()]) {
        if off >= core::mem::size_of::<usize>() && off < macho_instance_size(cls) {
            unsafe { *((src as usize + off) as *mut *mut c_void) = dst };
            if label == "dataSource" {
                TABLE_DATASOURCES
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(src as usize, dst as usize);
            } else if label == "delegate" {
                WINDOW_DELEGATES
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(src as usize, dst as usize);
            }
            return true;
        }
    }
    if matches!(
        label,
        "delegate"
            | "dataSource"
            | "menu"
            | "mainMenu"
            | "windowsMenu"
            | "servicesMenu"
            | "window"
            | "view"
            | "textField"
            | "imageView"
            | "initialFirstResponder"
    ) {
        msg_send1(src, sel, dst);
        return true;
    }
    false
}

/// Instantiate the main nib's custom objects with `owner` as File's Owner, connect their outlets, and
/// send `-awakeFromNib`. UI objects (windows, views, menus) are not materialized yet.
fn load_main_nib(resources: &std::path::Path, nib_name: &str, owner: *mut c_void) -> *mut c_void {
    let lang = std::env::var("LANG")
        .ok()
        .and_then(|l| l.split(['_', '.', '-']).next().map(str::to_string))
        .filter(|l| !l.is_empty() && l != "C" && l != "POSIX")
        .unwrap_or_else(|| "en".to_string());
    let Some(path) = crate::nib::locate_nib(resources, nib_name, &lang) else {
        eprintln!("[macrun] NSApplicationMain: main nib '{nib_name}' not found under {}", resources.display());
        return core::ptr::null_mut();
    };
    let Ok(data) = std::fs::read(&path) else {
        eprintln!("[macrun] NSApplicationMain: cannot read {}", path.display());
        return core::ptr::null_mut();
    };
    if !crate::nib::NibArchive::is_nib_archive(&data) {
        eprintln!(
            "[macrun] NSApplicationMain: {} is a legacy NSKeyedArchiver nib (unsupported); continuing without it",
            path.display()
        );
        return core::ptr::null_mut();
    }
    let nib = match crate::nib::NibArchive::parse(&data) {
        Ok(n) => n,
        Err(e) => {
            eprintln!("[macrun] NSApplicationMain: failed to parse {}: {e}", path.display());
            return core::ptr::null_mut();
        }
    };
    let plan = nib.main_plan();
    let app = nsapp_ptr();
    let mut live: HashMap<usize, *mut c_void> = HashMap::new();
    let mut created: Vec<*mut c_void> = Vec::new();
    let mut visible_wins: Vec<*mut c_void> = Vec::new();
    let mut win_count = 0usize;
    let mut menu_count = 0usize;
    for (idx, role) in &plan.roles {
        match role {
            crate::nib::NibRole::Owner => {
                live.insert(*idx, owner);
            }
            crate::nib::NibRole::Application => {
                live.insert(*idx, app);
            }
            crate::nib::NibRole::FirstResponder => {}
            crate::nib::NibRole::Custom(cls_name) => {
                let Ok(c) = CString::new(cls_name.as_str()) else {
                    continue;
                };
                let cls = objc_look_up_class(c.as_ptr()) as *mut c_void;
                // Built-in placeholders (NSFontManager, ...) are served by their singletons.
                if !is_valid_ptr(cls as usize)
                    || unsafe { (*(cls as *const MachOObjcClass)).vtable } as usize == OBJC_CLASS_MAGIC
                {
                    if appkit_trace() {
                        eprintln!("[macrun-appkit] nib: skipping custom object of class {cls_name}");
                    }
                    continue;
                }
                let obj = msg_send0(msg_send0(cls, c"alloc"), c"init");
                if !obj.is_null() {
                    if cls_name.contains("DocumentController")
                        && SHARED_DOC_CONTROLLER.load(Ordering::Acquire) == 0
                    {
                        SHARED_DOC_CONTROLLER.store(obj as usize, Ordering::Release);
                    }
                    live.insert(*idx, obj);
                    created.push(obj);
                }
            }
            crate::nib::NibRole::Window(spec) => {
                let cls = CString::new(spec.class_name.as_str())
                    .ok()
                    .map(|c| objc_look_up_class(c.as_ptr()) as *mut c_void)
                    .filter(|p| !p.is_null())
                    .unwrap_or_else(|| (&raw const OBJC_CLASS_NSWINDOW) as *mut c_void);
                let raw_win = objc_alloc(cls);
                if !raw_win.is_null() {
                    let rect = darwin_gui::coregraphics::CGRect {
                        origin: darwin_gui::coregraphics::CGPoint {
                            x: spec.x,
                            y: spec.y,
                        },
                        size: darwin_gui::coregraphics::CGSize {
                            width: spec.width,
                            height: spec.height,
                        },
                    };
                    let init_fn: extern "C" fn(
                        *mut c_void,
                        *const c_char,
                        darwin_gui::coregraphics::CGRect,
                        usize,
                        usize,
                        u8,
                    ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                    let win = init_fn(
                        raw_win,
                        sel_register_name(c"initWithContentRect:styleMask:backing:defer:".as_ptr()),
                        rect,
                        spec.style_mask,
                        2,
                        1,
                    );
                    if !win.is_null() {
                        if !spec.title.is_empty() {
                            let cf_title = cf::create_cf_string_from_str(&spec.title);
                            msg_send1(win, sel_register_name(c"setTitle:".as_ptr()), cf_title);
                        }
                        live.insert(*idx, win);
                        created.push(win);
                        win_count += 1;
                        if spec.visible_at_launch {
                            visible_wins.push(win);
                        }
                    }
                }
            }
            crate::nib::NibRole::Menu(spec) => {
                let menu = objc_alloc((&raw const OBJC_CLASS_NSMENU) as *mut c_void);
                if !menu.is_null() {
                    menubar::register_menu(menu as usize, &spec.title);
                    live.insert(*idx, menu);
                    menu_count += 1;
                }
            }
            crate::nib::NibRole::MenuItem(spec) => {
                let item = objc_alloc((&raw const OBJC_CLASS_NSMENUITEM) as *mut c_void);
                if !item.is_null() {
                    if spec.is_separator {
                        menubar::register_menu_item(item as usize, true);
                    } else {
                        menubar::init_menu_item(item as usize, &spec.title, 0, &spec.key_equiv);
                    }
                    live.insert(*idx, item);
                }
            }
            crate::nib::NibRole::View(spec) => {
                let cls = CString::new(spec.class_name.as_str())
                    .ok()
                    .map(|c| objc_look_up_class(c.as_ptr()) as *mut c_void)
                    .filter(|p| !p.is_null())
                    .unwrap_or_else(|| match spec.kind {
                        crate::nib::NibViewKind::Button => (&raw const OBJC_CLASS_NSBUTTON) as *mut c_void,
                        crate::nib::NibViewKind::Label | crate::nib::NibViewKind::TextField => {
                            (&raw const OBJC_CLASS_NSTEXTFIELD) as *mut c_void
                        }
                        _ => (&raw const OBJC_CLASS_NSVIEW) as *mut c_void,
                    });
                let view = objc_alloc(cls);
                if !view.is_null() {
                    live.insert(*idx, view);
                }
            }
        }
    }

    // Wire NSMenu -> NSMenuItem hierarchy and NSMenuItem -> submenu links.
    for (idx, role) in &plan.roles {
        match role {
            crate::nib::NibRole::Menu(spec) => {
                if let Some(&menu_ptr) = live.get(idx) {
                    for item_idx in &spec.item_indices {
                        if let Some(&item_ptr) = live.get(item_idx) {
                            menubar::menu_insert_item(menu_ptr as usize, item_ptr as usize, None);
                        }
                    }
                }
            }
            crate::nib::NibRole::MenuItem(spec) => {
                if let (Some(&item_ptr), Some(sub_idx)) = (live.get(idx), spec.submenu_idx) {
                    if let Some(&sub_ptr) = live.get(&sub_idx) {
                        menubar::set_item_submenu(item_ptr as usize, sub_ptr as usize);
                    }
                }
            }
            _ => {}
        }
    }

    // Wire NSNibControlConnector actions onto menu items and buttons.
    let mut actions_wired = 0usize;
    let mut view_actions: HashMap<usize, (usize, usize)> = HashMap::new();
    for act in &plan.actions {
        if let Some(&src) = live.get(&act.source) {
            if let Ok(cs) = CString::new(act.selector.as_str()) {
                let sel = sel_register_name(cs.as_ptr()) as usize;
                let tgt = act
                    .target
                    .and_then(|t_idx| live.get(&t_idx).copied())
                    .map(|p| p as usize)
                    .unwrap_or(0);
                if is_ns_menu_item(src) {
                    menubar::set_item_action(src as usize, sel);
                    if tgt != 0 {
                        menubar::set_item_target(src as usize, tgt);
                    }
                    actions_wired += 1;
                } else {
                    view_actions.insert(act.source, (sel, tgt));
                    actions_wired += 1;
                }
            }
        }
    }

    // Flatten each nib window's view hierarchy into NIB_WINDOW_CONTROLS for rendering & button clicks.
    fn collect_nib_controls(
        plan: &crate::nib::NibMainPlan,
        live: &HashMap<usize, *mut c_void>,
        view_actions: &HashMap<usize, (usize, usize)>,
        idx: usize,
        ox: f64,
        oy: f64,
        out: &mut Vec<NibControlEntry>,
        depth: usize,
    ) {
        if depth > 24 {
            return;
        }
        let Some(crate::nib::NibRole::View(spec)) = plan.role_of(idx) else {
            return;
        };
        let ax = ox + spec.x;
        let ay = oy + spec.y;
        if spec.kind != crate::nib::NibViewKind::Container {
            let view = live.get(&idx).copied().unwrap_or(core::ptr::null_mut()) as usize;
            let (action, target) = view_actions.get(&idx).copied().unwrap_or((0, 0));
            out.push(NibControlEntry {
                view,
                kind: spec.kind,
                class_name: spec.class_name.clone(),
                title: spec.title.clone(),
                image_name: spec.image_name.clone(),
                bordered: spec.bordered,
                is_default: spec.is_default,
                segments: spec.segments.clone(),
                columns: spec.columns.clone(),
                x: ax,
                y: ay,
                w: spec.width,
                h: spec.height,
                font_size: spec.font_size,
                alignment: spec.alignment,
                action,
                target,
            });
        }
        for &ch in &spec.children {
            collect_nib_controls(plan, live, view_actions, ch, ax, ay, out, depth + 1);
        }
    }

    // Register every nib view's live frame, metadata, and subview hierarchy so runtime
    // `addSubview:`, `setHidden:`, `setStringValue:`, and `setTitle:` update the rendered UI.
    for (idx, role) in &plan.roles {
        if let crate::nib::NibRole::View(spec) = role {
            if let Some(&view_ptr) = live.get(idx) {
                let v = view_ptr as usize;
                let (action, target) = view_actions.get(idx).copied().unwrap_or((0, 0));
                NIB_VIEW_META
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(
                        v,
                        NibViewMeta {
                            kind: spec.kind,
                            class_name: spec.class_name.clone(),
                            title: spec.title.clone(),
                            image_name: spec.image_name.clone(),
                            bordered: spec.bordered,
                            is_default: spec.is_default,
                            is_vertical: spec.is_vertical,
                            segments: spec.segments.clone(),
                            columns: spec.columns.clone(),
                            font_size: spec.font_size,
                            alignment: spec.alignment,
                            action,
                            target,
                        },
                    );
                if !spec.placeholder.is_empty() {
                    TEXT_PLACEHOLDERS
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(v, spec.placeholder.clone());
                }
                if spec.hidden {
                    VIEW_HIDDEN
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(v, true);
                }
                crate::layout::set_view_layout_props(
                    v,
                    crate::layout::ViewLayoutProps {
                        autoresizing_mask: spec.autoresizing_mask,
                        autoresizes_subviews: spec.autoresizes_subviews,
                        translates_autoresizing_mask: spec.translates_autoresizing_mask,
                    },
                );
                WINDOW_FRAMES
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(
                        v,
                        darwin_gui::coregraphics::CGRect {
                            origin: darwin_gui::coregraphics::CGPoint {
                                x: spec.x,
                                y: spec.y,
                            },
                            size: darwin_gui::coregraphics::CGSize {
                                width: spec.width,
                                height: spec.height,
                            },
                        },
                    );
            }
        }
    }
    for (idx, role) in &plan.roles {
        if let crate::nib::NibRole::View(spec) = role {
            if let Some(&parent_ptr) = live.get(idx) {
                let pv = parent_ptr as usize;
                for &ch in &spec.children {
                    if let Some(&child_ptr) = live.get(&ch) {
                        add_subview_impl(pv, child_ptr as usize, None);
                    }
                }
                if let Some(menu_idx) = spec.popup_menu {
                    if let Some(&menu_ptr) = live.get(&menu_idx) {
                        VIEW_MENUS
                            .lock()
                            .unwrap()
                            .get_or_insert_with(HashMap::new)
                            .insert(pv, menu_ptr as usize);
                        let item_ptrs = menubar::menu_items(menu_ptr as usize);
                        let mut pitems: Vec<(String, isize)> = Vec::new();
                        for ip in item_ptrs {
                            if !menubar::item_is_separator(ip) {
                                let t = menubar::item_title(ip);
                                let tg = menubar::item_tag(ip);
                                pitems.push((t, tg));
                            }
                        }
                        if !pitems.is_empty() {
                            POPUP_ITEMS
                                .lock()
                                .unwrap()
                                .get_or_insert_with(HashMap::new)
                                .insert(pv, pitems);
                        }
                    }
                }
                if !spec.columns.is_empty() {
                    let mut col_objs: Vec<(usize, String, String, f64)> = Vec::new();
                    for (ci, (col_title, col_w)) in spec.columns.iter().enumerate() {
                        let col_id = spec
                            .column_ids
                            .get(ci)
                            .cloned()
                            .unwrap_or_else(|| col_title.clone());
                        let col_obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
                        if !col_obj.is_null() {
                            VIEW_IDENTIFIERS
                                .lock()
                                .unwrap()
                                .get_or_insert_with(HashMap::new)
                                .insert(col_obj as usize, col_id.clone());
                            col_objs.push((col_obj as usize, col_id, col_title.clone(), *col_w));
                        }
                    }
                    if !col_objs.is_empty() {
                        TABLE_COLUMN_OBJS
                            .lock()
                            .unwrap()
                            .get_or_insert_with(HashMap::new)
                            .insert(pv, col_objs);
                    }
                }
            }
        }
    }
    // Invoke guest custom NSView subclass `initWithCoder:` (e.g. TabBarView::initWithCoder: -> setup,
    // QLabHotKeyTextView::initWithCoder:, F53TableView::initWithCoder:) BEFORE wiring outlets, and
    // queue guest views with `awakeFromNib` so they awaken AFTER outlets are connected.
    let init_coder_sel = sel_register_name(c"initWithCoder:".as_ptr());
    let awake_chk_sel = sel_register_name(c"awakeFromNib".as_ptr());
    let dummy_coder = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    for (idx, role) in &plan.roles {
        if let crate::nib::NibRole::View(_) = role {
            if let Some(&view_ptr) = live.get(idx) {
                if !view_ptr.is_null() {
                    if resolve_macho_imp(view_ptr, init_coder_sel) != 0 {
                        let _ = msg_send1(view_ptr, init_coder_sel, dummy_coder);
                    }
                    if resolve_macho_imp(view_ptr, awake_chk_sel) != 0 {
                        created.push(view_ptr);
                    }
                }
            }
        }
    }
    if !plan.constraints.is_empty() {
        let mut holders = Vec::new();
        for cspec in &plan.constraints {
            let Some(&first_ptr) = live.get(&cspec.first_item) else {
                continue;
            };
            let holder_ptr = live.get(&cspec.holder).copied().map(|p| p as usize).unwrap_or(0);
            let second_ptr = cspec
                .second_item
                .and_then(|si| live.get(&si).copied())
                .map(|p| p as usize)
                .unwrap_or(0);
            let c_obj = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSLAYOUTCONSTRAINT) as *mut c_void);
            if !c_obj.is_null() {
                crate::layout::insert_constraint(
                    c_obj as usize,
                    crate::layout::ConstraintSpec {
                        holder: holder_ptr,
                        first_item: first_ptr as usize,
                        first_attr: cspec.first_attr,
                        relation: cspec.relation,
                        second_item: second_ptr,
                        second_attr: cspec.second_attr,
                        multiplier: cspec.multiplier,
                        constant: cspec.constant,
                        priority: cspec.priority,
                        active: true,
                    },
                );
                if holder_ptr != 0 {
                    crate::layout::attach_constraint_to_view(holder_ptr, c_obj as usize);
                    if !holders.contains(&holder_ptr) {
                        holders.push(holder_ptr);
                    }
                }
            }
        }
        for holder in holders {
            solve_container_layout(holder);
        }
    }

    for (idx, role) in &plan.roles {
        if let crate::nib::NibRole::Window(spec) = role {
            if let (Some(&win_ptr), Some(cv)) = (live.get(idx), spec.content_view) {
                if let Some(&cv_ptr) = live.get(&cv) {
                    WINDOW_VIEWS
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(win_ptr as usize, cv_ptr as usize);
                    attach_subtree_to_window(cv_ptr as usize, win_ptr as usize);
                }
                let mut ctrls = Vec::new();
                collect_nib_controls(&plan, &live, &view_actions, cv, 0.0, 0.0, &mut ctrls, 0);
                if !ctrls.is_empty() {
                    NIB_WINDOW_CONTROLS
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashMap::new)
                        .insert(win_ptr as usize, ctrls);
                    NIB_WINDOWS_DIRTY
                        .lock()
                        .unwrap()
                        .get_or_insert_with(HashSet::new)
                        .insert(win_ptr as usize);
                }
            }
        }
    }

    // Install `_NSMainMenu` onto `NSApp` so windows display the app's menu bar.
    if let Some(mm_idx) = plan.main_menu {
        if let Some(&mm_ptr) = live.get(&mm_idx) {
            msg_send1(app, sel_register_name(c"setMainMenu:".as_ptr()), mm_ptr);
        }
    }

    let mut wired = 0usize;
    for out in &plan.outlets {
        let (Some(&src), Some(&dst)) = (live.get(&out.source), live.get(&out.destination)) else {
            if std::env::var_os("MACRUN_TRACE_MENUS").is_some()
                && (out.label == "toolboxController" || out.label == "cueBarController" || out.label == "cuesMenu")
            {
                eprintln!("[macrun-menus] nib outlet MISSING live obj: label={} src={}({}) dst={}({})",
                    out.label, out.source, live.contains_key(&out.source), out.destination, live.contains_key(&out.destination));
            }
            continue;
        };
        if std::env::var_os("MACRUN_TRACE_MENUS").is_some()
            && (out.label == "toolboxController" || out.label == "cueBarController" || out.label == "cuesMenu")
        {
            eprintln!("[macrun-menus] nib outlet CONNECT: label={} src={:#x} dst={:#x}", out.label, src as usize, dst as usize);
        }
        if connect_nib_outlet(src, &out.label, dst) {
            wired += 1;
        } else if appkit_trace() {
            eprintln!("[macrun-appkit] nib: unresolved outlet '{}'", out.label);
        }
    }
    let awake = sel_register_name(c"awakeFromNib".as_ptr());
    let mut awakened: Vec<*mut c_void> = Vec::new();
    for obj in created.iter().copied().chain(core::iter::once(owner)) {
        if obj.is_null() || awakened.contains(&obj) {
            continue;
        }
        awakened.push(obj);
        if resolve_macho_imp(obj, awake) != 0 {
            let cname = macho_class_name(object_get_class(obj as *const *const ObjcClass) as usize)
                .unwrap_or("");
            if std::env::var_os("MACRUN_TRACE_MENUS").is_some()
                && (cname.contains("Toolbox") || cname.contains("CueBar"))
            {
                eprintln!("[macrun-menus] awakeFromNib START on {} ({:#x})", cname, obj as usize);
            }
            msg_send0(obj, c"awakeFromNib");
            if std::env::var_os("MACRUN_TRACE_MENUS").is_some() && cname == "ToolboxController" {
                let kc = msg_send0(obj, c"keyCommands");
                let cnt = if kc.is_null() { -1 } else { cf::cf_array_get_count(kc) };
                let first_type = if cnt > 0 {
                    let it0 = cf::cf_array_get_value_at_index(kc, 0) as *mut c_void;
                    let t = msg_send0(it0, c"type");
                    cf::read_cf_string(t).unwrap_or_else(|| format!("nil({:#x})", t as usize))
                } else {
                    String::new()
                };
                eprintln!("[macrun-menus] ToolboxController after awakeFromNib: keyCommands={:#x} count={} first_type={:?}", kc as usize, cnt, first_type);
            }
        }
    }
    for win in visible_wins {
        msg_send1(
            win,
            sel_register_name(c"makeKeyAndOrderFront:".as_ptr()),
            app,
        );
    }
    if appkit_trace() {
        eprintln!(
            "[macrun-appkit] loaded main nib {} (owner={:?}, {} objects, {} windows, {} menus, {}/{} outlets, {} actions wired, {} skipped)",
            path.display(),
            plan.owner_class,
            created.len(),
            win_count,
            menu_count,
            wired,
            plan.outlets.len(),
            actions_wired,
            plan.skipped_connections
        );
    }
    plan.roles
        .iter()
        .find_map(|(idx, role)| {
            matches!(role, crate::nib::NibRole::Window(_))
                .then(|| live.get(idx).copied())
                .flatten()
        })
        .unwrap_or(core::ptr::null_mut())
}

/// Strict `<key>K</key><string>V</string>` lookup in an XML property list.
fn info_plist_string(xml: &str, key: &str) -> Option<String> {
    let needle = format!("<key>{key}</key>");
    let rest = &xml[xml.find(&needle)? + needle.len()..];
    let rest = rest.trim_start().strip_prefix("<string>")?;
    let val = &rest[..rest.find("</string>")?];
    Some(
        val.trim()
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&"),
    )
}

fn main_bundle_root() -> std::path::PathBuf {
    let exe = crate::get_executable_path();
    let mut root = exe
        .rfind("/Contents/MacOS/")
        .map(|i| exe[..i].to_string())
        .unwrap_or_else(|| {
            std::path::Path::new(&exe)
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
    if !std::path::Path::new(&root).exists() {
        root = darwin_sys::vfs::translate_path_str(&root);
    }
    std::path::PathBuf::from(root)
}

/// `int NSApplicationMain(int argc, const char *argv[])` (AppKit).
///
/// Creates `NSApp` from `NSPrincipalClass`, loads `NSMainNibFile` with `NSApp` as File's Owner, then
/// runs the app until `-stop:`/`-terminate:`. Like AppKit, it never returns to `main`.
pub extern "C" fn ns_application_main(_argc: c_int, _argv: *const *const c_char) -> c_int {
    APP_MAIN_MODE.store(true, Ordering::Release);
    let bundle = main_bundle_root();
    let info = std::fs::read_to_string(bundle.join("Contents/Info.plist")).unwrap_or_default();
    if !info.is_empty() && !info.trim_start().starts_with("<?xml") && !info.trim_start().starts_with("<plist") {
        eprintln!("[macrun] NSApplicationMain: non-XML Info.plist is not supported; using defaults");
    }
    let principal = info_plist_string(&info, "NSPrincipalClass")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "NSApplication".to_string());
    let mut cls = CString::new(principal.as_str())
        .map(|c| objc_look_up_class(c.as_ptr()))
        .unwrap_or(core::ptr::null()) as *mut c_void;
    if cls.is_null() {
        eprintln!("[macrun] NSApplicationMain: NSPrincipalClass '{principal}' not found; using NSApplication");
        cls = (&raw const OBJC_CLASS_NSAPPLICATION) as *mut c_void;
    }
    if appkit_trace() {
        eprintln!(
            "[macrun-appkit] NSApplicationMain: bundle={} principal={principal}",
            bundle.display()
        );
    }
    let mut app = msg_send0(cls, c"sharedApplication");
    if app.is_null() {
        app = nsapp_ptr();
    }
    if let Some(nib) = info_plist_string(&info, "NSMainNibFile").filter(|s| !s.is_empty()) {
        load_main_nib(&bundle.join("Contents/Resources"), &nib, app);
    } else if let Some(sb) = info_plist_string(&info, "NSMainStoryboardFile") {
        eprintln!("[macrun] NSApplicationMain: storyboards are not supported yet (NSMainStoryboardFile='{sb}')");
    }
    msg_send0(app, c"run");
    std::process::exit(0);
}

pub extern "C" fn class_get_superclass(cls: *const ObjcClass) -> *const ObjcClass {
    if cls.is_null() {
        core::ptr::null()
    } else {
        unsafe { (*cls).superclass }
    }
}

pub extern "C" fn object_get_class(obj: *const *const ObjcClass) -> *const ObjcClass {
    if obj.is_null() {
        core::ptr::null()
    } else {
        unsafe { *obj }
    }
}

pub extern "C" fn object_get_class_name(obj: *const *const ObjcClass) -> *const c_char {
    let obj_addr = obj as usize;
    if obj_addr < 0x10000 || obj_addr >= 0x0000_7fff_ffff_ffff || (obj_addr & 7) != 0 {
        return c"TaggedOrNil".as_ptr();
    }
    let cls = object_get_class(obj);
    let cls_addr = cls as usize;
    if cls_addr < 0x10000 || cls_addr >= 0x0000_7fff_ffff_ffff || (cls_addr & 7) != 0 {
        return c"MachOObject".as_ptr();
    }
    // Only read `(*cls).name` on our own ObjcClass descriptors; real Mach-O objc2 classes
    // store `class_rw_t*` bits at offset 32, not a `const char*`.
    let magic = unsafe { (*cls).vtable as usize };
    if magic != OBJC_CLASS_MAGIC {
        return c"MachOObject".as_ptr();
    }
    let name = unsafe { (*cls).name };
    if name.is_null() {
        c"NSObject".as_ptr()
    } else {
        name
    }
}

fn objc_class_of(obj: *const c_void) -> *const c_void {
    if !is_valid_ptr(obj as usize) {
        return core::ptr::null();
    }
    let self_mc = unsafe { &*(obj as *const MachOObjcClass) };
    if self_mc.vtable as usize == OBJC_CLASS_MAGIC {
        return obj;
    }
    let cls = self_mc.isa;
    if is_valid_ptr(cls as usize) {
        let cls_mc = unsafe { &*cls };
        if cls_mc.vtable as usize != OBJC_CLASS_MAGIC {
            let ro_addr = cls_mc.data & !7usize;
            if is_valid_ptr(ro_addr) {
                let flags = unsafe { (*(ro_addr as *const MachOClassRo)).flags };
                if (flags & 1) != 0 {
                    // `cls` is a metaclass -> `obj` is already a class object (`+class` returns self)
                    return obj;
                }
            }
        }
        return cls as *const c_void;
    }
    core::ptr::null()
}

pub extern "C" fn objc_opt_class(obj: *const *const ObjcClass) -> *const ObjcClass {
    objc_class_of(obj as *const c_void) as *const ObjcClass
}

pub extern "C" fn objc_opt_responds_to_selector(obj: *const c_void, sel: *const c_void) -> c_int {
    if !is_valid_ptr(obj as usize) || sel.is_null() {
        return 0;
    }
    if resolve_macho_imp(obj as *mut c_void, sel as *const c_char) != 0 {
        return 1;
    }
    let sname = sel_str(sel as *const c_char);
    if matches!(
        sname,
        "setWantsBestResolutionOpenGLSurface:"
            | "wantsBestResolutionOpenGLSurface"
            | "addSubview:"
            | "addSubview:positioned:relativeTo:"
            | "removeFromSuperview"
            | "superview"
            | "subviews"
    ) && (obj == (&raw const OBJC_CLASS_NSVIEW) as *const c_void
        || objc_opt_is_kind_of_class(obj, (&raw const OBJC_CLASS_NSVIEW) as *const c_void) != 0)
    {
        return 1;
    }
    if matches!(
        sname,
        "initWithFormat:shareContext:"
            | "initWithCGLContextObj:"
            | "CGLContextObj"
            | "pixelFormat"
            | "setView:"
            | "view"
            | "clearDrawable"
            | "update"
            | "makeCurrentContext"
            | "clearCurrentContext"
            | "currentContext"
            | "flushBuffer"
            | "setValues:forParameter:"
            | "getValues:forParameter:"
    ) && is_nsgl_context_receiver(obj)
    {
        return 1;
    }
    if matches!(
        sname,
        "initWithAttributes:"
            | "initWithCGLPixelFormatObj:"
            | "CGLPixelFormatObj"
            | "getValues:forAttribute:forVirtualScreen:"
            | "numberOfVirtualScreens"
    ) && is_nsgl_pixfmt_receiver(obj)
    {
        return 1;
    }
    if matches!(
        sname,
        "distantFuture"
            | "distantPast"
            | "date"
            | "init"
            | "dateWithTimeIntervalSinceNow:"
            | "initWithTimeIntervalSinceNow:"
            | "dateWithTimeIntervalSinceReferenceDate:"
            | "initWithTimeIntervalSinceReferenceDate:"
            | "dateWithTimeIntervalSince1970:"
            | "initWithTimeIntervalSince1970:"
            | "dateWithTimeInterval:sinceDate:"
            | "initWithTimeInterval:sinceDate:"
            | "timeIntervalSinceNow"
            | "timeIntervalSinceReferenceDate"
            | "timeIntervalSince1970"
            | "timeIntervalSinceDate:"
            | "isEqualToDate:"
            | "compare:"
    ) && is_ns_date_receiver(obj)
    {
        return 1;
    }
    if matches!(
        sname,
        "mainRunLoop"
            | "currentRunLoop"
            | "getCFRunLoop"
            | "currentMode"
            | "runMode:beforeDate:"
            | "runUntilDate:"
            | "run"
            | "addTimer:forMode:"
            | "performBlock:"
            | "performInModes:block:"
            | "addPort:forMode:"
            | "removePort:forMode:"
    ) && is_ns_runloop_receiver(obj)
    {
        return 1;
    }
    0
}

pub extern "C" fn objc_opt_is_kind_of_class(obj: *const c_void, target_cls: *const c_void) -> c_int {
    if !is_valid_ptr(obj as usize) || !is_valid_ptr(target_cls as usize) {
        return 0;
    }
    let mut cur = unsafe { *(obj as *const *const MachOObjcClass) };
    for _ in 0..16 {
        if !is_valid_ptr(cur as usize) {
            break;
        }
        if cur as *const c_void == target_cls {
            return 1;
        }
        let next = unsafe { (*cur).superclass };
        if next == cur {
            break;
        }
        cur = next;
    }
    0
}

pub extern "C" fn objc_opt_new(cls: *const c_void) -> *mut c_void {
    let addr = cls as usize;
    if !is_valid_ptr(addr) || !is_objc_class(cls) {
        return core::ptr::null_mut();
    }
    if addr == (&raw const OBJC_CLASS_NSARRAY) as usize
        || addr == (&raw const OBJC_CLASS_NSMUTABLEARRAY) as usize
    {
        return cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null());
    }
    if addr == (&raw const OBJC_CLASS_NSDICTIONARY) as usize
        || addr == (&raw const crate::objc_extra::OBJC_CLASS_NSMUTABLEDICTIONARY) as usize
    {
        return cf::cf_dictionary_create_mutable(
            core::ptr::null(),
            0,
            core::ptr::null(),
            core::ptr::null(),
        );
    }
    if addr == (&raw const crate::objc_extra::OBJC_CLASS_NSSET) as usize
        || addr == (&raw const OBJC_CLASS_NSMUTABLESET) as usize
    {
        let obj = objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void);
        if !obj.is_null() {
            MUTABLE_SETS
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(obj as usize, Vec::new());
        }
        return obj;
    }
    if addr == (&raw const OBJC_CLASS_NSSTRING) as usize
        || addr == (&raw const OBJC_CLASS_NSMUTABLESTRING) as usize
    {
        return cf::create_cf_string_from_str("");
    }
    let inst = msg_send0(cls as *mut c_void, c"alloc");
    if inst.is_null() {
        return core::ptr::null_mut();
    }
    msg_send0(inst, c"init")
}

pub extern "C" fn objc_enumeration_mutation(_obj: *const c_void) {}

pub extern "C" fn objc_class_add_method(
    cls: *mut c_void,
    sel: *const c_char,
    imp: *const c_void,
    _types: *const c_char,
) -> u8 {
    if !cls.is_null() && !sel.is_null() && !imp.is_null() {
        let sname = sel_str(sel).to_string();
        DYNAMIC_METHODS
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert((cls as usize, sname), imp as usize);
    }
    1
}

pub extern "C" fn objc_class_get_instance_method(
    _cls: *const c_void,
    _sel: *const c_char,
) -> *mut c_void {
    core::ptr::null_mut()
}

pub extern "C" fn objc_method_get_imp(_m: *const c_void) -> *const c_void {
    objc_msg_send as *const c_void
}

pub extern "C" fn objc_method_set_imp(_m: *mut c_void, imp: *const c_void) -> *const c_void {
    imp
}

pub extern "C" fn objc_method_get_type_encoding(_m: *const c_void) -> *const c_char {
    c"v@:".as_ptr()
}

pub extern "C" fn objc_allocate_class_pair(
    superclass: *const ObjcClass,
    name: *const c_char,
    _extra: usize,
) -> *mut c_void {
    let resolved_super = if superclass.is_null() {
        &raw const OBJC_CLASS_NSOBJECT
    } else {
        superclass
    };
    let super_meta = unsafe {
        if is_valid_ptr(resolved_super as usize) && is_valid_ptr((*resolved_super).isa as usize) {
            (*resolved_super).isa
        } else {
            &raw const OBJC_METACLASS_NSOBJECT
        }
    };
    let cls_name = if !name.is_null() {
        let s = unsafe { CStr::from_ptr(name) }.to_string_lossy();
        CString::new(s.as_ref())
            .map(|c| c.into_raw() as *const c_char)
            .unwrap_or_else(|_| c"AnonymousClass".as_ptr())
    } else {
        c"AnonymousClass".as_ptr()
    };
    let meta = Box::into_raw(Box::new(ObjcClass {
        isa: &raw const OBJC_METACLASS_NSOBJECT,
        superclass: super_meta,
        cache: (&raw const OBJC_EMPTY_CACHE) as *const c_void,
        vtable: OBJC_CLASS_MAGIC as *const c_void,
        data: 0,
        name: cls_name,
    }));
    let cls = Box::into_raw(Box::new(ObjcClass {
        isa: meta,
        superclass: resolved_super,
        cache: (&raw const OBJC_EMPTY_CACHE) as *const c_void,
        vtable: OBJC_CLASS_MAGIC as *const c_void,
        data: 0,
        name: cls_name,
    }));
    cls as *mut c_void
}

pub extern "C" fn objc_register_class_pair(cls: *mut c_void) {
    if !is_valid_ptr(cls as usize) {
        return;
    }
    let name_ptr = unsafe { (*(cls as *const ObjcClass)).name };
    if name_ptr.is_null() {
        return;
    }
    if let Ok(name_str) = unsafe { CStr::from_ptr(name_ptr) }.to_str() {
        if !name_str.is_empty() {
            CLASSES
                .lock()
                .unwrap()
                .get_or_insert_with(HashMap::new)
                .insert(name_str.to_string(), cls as usize);
        }
    }
}
pub extern "C" fn block_noop() {}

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

const ZERO_NS_RECT: NsRect = NsRect {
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
    reg!("_OBJC_CLASS_$_NSOpenPanel", &raw const OBJC_CLASS_NSOPENPANEL);
    reg!("_OBJC_CLASS_$_NSPopUpButton", &raw const OBJC_CLASS_NSPOPUPBUTTON);
    reg!("_OBJC_METACLASS_$_NSPopUpButton", &raw const OBJC_META_NSPOPUPBUTTON);
    reg!("_OBJC_CLASS_$_NSPopUpButtonCell", &raw const OBJC_CLASS_NSPOPUPBUTTONCELL);
    reg!("_OBJC_METACLASS_$_NSPopUpButtonCell", &raw const OBJC_META_NSPOPUPBUTTONCELL);
    reg!("_OBJC_CLASS_$_NSSavePanel", &raw const OBJC_CLASS_NSSAVEPANEL);
    reg!("_OBJC_METACLASS_$_NSSavePanel", &raw const OBJC_META_NSSAVEPANEL);
    reg!("_OBJC_CLASS_$_NSStatusBar", &raw const OBJC_CLASS_NSSTATUSBAR);
    reg!("_OBJC_CLASS_$_NSTextField", &raw const OBJC_CLASS_NSTEXTFIELD);
    reg!("_OBJC_METACLASS_$_NSTextField", &raw const OBJC_META_NSTEXTFIELD);
    reg!("_OBJC_CLASS_$_NSTextInputContext", &raw const OBJC_CLASS_NSTEXTINPUTCONTEXT);
    reg!("_OBJC_CLASS_$_NSTextView", &raw const OBJC_CLASS_NSTEXTVIEW);
    reg!("_OBJC_CLASS_$_NSUserNotification", &raw const OBJC_CLASS_NSUSERNOTIFICATION);
    reg!("_OBJC_CLASS_$_NSUserNotificationCenter", &raw const OBJC_CLASS_NSUSERNOTIFICATIONCENTER);
    reg!("_OBJC_CLASS_$_NSBitmapImageRep", &raw const OBJC_CLASS_NSBITMAPIMAGEREP);
    reg!("_OBJC_CLASS_$_NSGraphicsContext", &raw const OBJC_CLASS_NSGRAPHICSCONTEXT);
    reg!("_OBJC_CLASS_$_NSConstantArray", &raw const OBJC_CLASS_NSCONSTANTARRAY);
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
    reg!("_objc_msgSend_stret", objc_msg_send_stret);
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
    reg!("_objc_setProperty_atomic_copy", objc_set_property_simple);
    reg!("_objc_setProperty_nonatomic_copy", objc_set_property_simple);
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
    reg!("_NSRectFill", ns_rect_draw_noop);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn objc_class_and_is_kind_of_class_hierarchy() {
        let win_cls = (&raw const OBJC_CLASS_NSWINDOW) as *mut c_void;
        let obj_cls = (&raw const OBJC_CLASS_NSOBJECT) as *const c_void;
        // +class on a class object returns itself, not its metaclass
        assert_eq!(
            objc_opt_class(win_cls as *const *const ObjcClass) as *const c_void,
            win_cls as *const c_void
        );
        // Allocated instance has isa == NSWindow and isKindOfClass(NSWindow) & isKindOfClass(NSObject)
        let inst = objc_alloc(win_cls);
        assert!(!inst.is_null());
        assert_eq!(
            objc_opt_class(inst as *const *const ObjcClass) as *const c_void,
            win_cls as *const c_void
        );
        assert_eq!(objc_opt_is_kind_of_class(inst, win_cls), 1);
        assert_eq!(objc_opt_is_kind_of_class(inst, obj_cls), 1);
        assert_eq!(
            objc_opt_is_kind_of_class(inst, (&raw const OBJC_CLASS_NSVIEW) as *const c_void),
            0
        );

        let backing_scale: extern "C" fn(*mut c_void, *const c_char) -> f64 =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        assert_eq!(backing_scale(inst, c"backingScaleFactor".as_ptr()), 1.0);

        let convert_size: extern "C" fn(
            *mut c_void,
            *const c_char,
            darwin_gui::coregraphics::CGSize,
        ) -> darwin_gui::coregraphics::CGSize =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let out_sz = convert_size(
            inst,
            c"convertSizeToBacking:".as_ptr(),
            darwin_gui::coregraphics::CGSize {
                width: 1.0,
                height: 1.0,
            },
        );
        assert_eq!(out_sz.width, 1.0);
        assert_eq!(out_sz.height, 1.0);

        let panel_cls = (&raw const OBJC_CLASS_NSPANEL) as *mut c_void;
        let panel = objc_alloc(panel_cls);
        assert_eq!(objc_opt_is_kind_of_class(panel, win_cls), 1);

        // Verify toll-free-bridged NSDictionary + NSNumber round-trip for IOSurface properties
        let dict_cls = (&raw const OBJC_CLASS_NSDICTIONARY) as *mut c_void;
        let num_cls = (&raw const OBJC_CLASS_NSNUMBER) as *mut c_void;
        let num_fn: extern "C" fn(*mut c_void, *const c_char, i32) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let w_num = num_fn(num_cls, c"numberWithInt:".as_ptr(), 1360);
        let h_num = num_fn(num_cls, c"numberWithInt:".as_ptr(), 756);
        let k_w = 0x1111usize as *const c_void;
        let k_h = 0x2222usize as *const c_void;
        let keys = [k_w, k_h];
        let vals = [w_num as *const c_void, h_num as *const c_void];
        let dict_fn: extern "C" fn(
            *mut c_void,
            *const c_char,
            *const *const c_void,
            *const *const c_void,
            usize,
        ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let dict = dict_fn(
            dict_cls,
            c"dictionaryWithObjects:forKeys:count:".as_ptr(),
            vals.as_ptr(),
            keys.as_ptr(),
            2,
        );
        assert!(!dict.is_null());
        let vw = cf::cf_dictionary_get_value(dict, k_w);
        let vh = cf::cf_dictionary_get_value(dict, k_h);
        let mut out_w: i64 = 0;
        let mut out_h: i64 = 0;
        assert_ne!(cf::cf_number_get_value(vw, 4, (&raw mut out_w) as *mut c_void), 0);
        assert_ne!(cf::cf_number_get_value(vh, 4, (&raw mut out_h) as *mut c_void), 0);
        assert_eq!(out_w, 1360);
        assert_eq!(out_h, 756);

        // Verify NSEvent construction, Cocoa bottom-left Y-flip, and xmm0/(xmm0,xmm1) returns
        let mods = map_x11_modifiers((1 << 0) | (1 << 2));
        assert_eq!(mods, (1 << 17) | (1 << 18));
        let (kcode, ktext) = map_x11_keycode_and_chars(36, 0xff0d, "");
        assert_eq!(kcode, 0x24);
        assert_eq!(ktext, "\r");
        let win_h = 756.0f64;
        let x11_y = 100i32;
        let ev_ptr = alloc_ns_event(NsEventObj {
            isa: &raw const OBJC_CLASS_NSEVENT,
            event_type: 1,
            window: inst,
            location_in_window: darwin_gui::coregraphics::CGPoint {
                x: 240.0,
                y: (win_h - x11_y as f64).max(0.0),
            },
            button_number: 0,
            click_count: 1,
            modifier_flags: mods,
            key_code: kcode,
            chars_cf: cf::create_cf_string_from_str(&ktext),
            delta_y: -3.0,
            timestamp: 12.5,
        });
        let loc_fn: extern "C" fn(*mut c_void, *const c_char) -> darwin_gui::coregraphics::CGPoint =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let pt = loc_fn(ev_ptr, c"locationInWindow".as_ptr());
        assert_eq!(pt.x, 240.0);
        assert_eq!(pt.y, 656.0);
        let f64_fn: extern "C" fn(*mut c_void, *const c_char) -> f64 =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        assert_eq!(f64_fn(ev_ptr, c"scrollingDeltaY".as_ptr()), -3.0);
        assert_eq!(f64_fn(ev_ptr, c"timestamp".as_ptr()), 12.5);
        let usize_fn: extern "C" fn(*mut c_void, *const c_char) -> usize =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        assert_eq!(usize_fn(ev_ptr, c"modifierFlags".as_ptr()), mods);
        assert_eq!(usize_fn(ev_ptr, c"window".as_ptr()), inst as usize);
        let ptr_fn: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let ev_chars = ptr_fn(ev_ptr, c"characters".as_ptr());
        assert_eq!(cf::read_cf_string(ev_chars).as_deref(), Some("\r"));

        // Verify NSString UTF-16 stringWithCharacters:length:, isEqualToString:, & NSScreen deviceDescription
        let str_cls = (&raw const OBJC_CLASS_NSSTRING) as *mut c_void;
        let utf16: [u16; 4] = [b'A' as u16, b'T' as u16, b'E' as u16, b'M' as u16];
        let str_fn: extern "C" fn(*mut c_void, *const c_char, *const u16, usize) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let s1 = str_fn(str_cls, c"stringWithCharacters:length:".as_ptr(), utf16.as_ptr(), 4);
        assert_eq!(cf::read_cf_string(s1).as_deref(), Some("ATEM"));
        let s2 = cf::create_cf_string_from_str("ATEM");
        let eq_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> usize =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        assert_eq!(eq_fn(s1, c"isEqualToString:".as_ptr(), s2), 1);

        let scr = (&raw const NSSCREEN_MAIN_SINGLETON) as *mut c_void;
        let desc = ptr_fn(scr, c"deviceDescription".as_ptr());
        let scr_key = cf::create_cf_string_from_str("NSScreenNumber");
        let num_obj = cf::cf_dictionary_get_value(desc, scr_key);
        let mut scr_id: i64 = 0;
        assert_ne!(cf::cf_number_get_value(num_obj, 4, (&raw mut scr_id) as *mut c_void), 0);
        assert_eq!(scr_id, 1);

        let sub_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let sub_num = sub_fn(desc, c"objectForKeyedSubscript:".as_ptr(), scr_key);
        assert_eq!(sub_num, num_obj as *mut c_void);
        assert_eq!(usize_fn(sub_num, c"unsignedIntValue".as_ptr()), 1);
        assert_eq!(ns_bits_per_pixel_from_depth(520), 32);
        assert_eq!(ns_bits_per_sample_from_depth(520), 8);

        // Verify convertRectToScreen:/convertRectFromScreen:, NSEvent mouseLocation, and height_for_view priority
        WINDOW_FRAMES
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(
                inst as usize,
                darwin_gui::coregraphics::CGRect {
                    origin: darwin_gui::coregraphics::CGPoint { x: 100.0, y: 200.0 },
                    size: darwin_gui::coregraphics::CGSize {
                        width: 390.0,
                        height: 340.0,
                    },
                },
            );
        let view = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
        VIEW_TO_WINDOW
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(view as usize, inst as usize);
        // Put stale 1280x800 frame on view; height_for_view must prefer owning NSWindow (340.0)
        WINDOW_FRAMES
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(
                view as usize,
                darwin_gui::coregraphics::CGRect {
                    origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                    size: darwin_gui::coregraphics::CGSize {
                        width: 1280.0,
                        height: 800.0,
                    },
                },
            );
        assert_eq!(height_for_view(view), Some(340.0));

        let mut scr_rect = darwin_gui::coregraphics::CGRect::default();
        let pt_rect = darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 45.0, y: 65.0 },
            size: darwin_gui::coregraphics::CGSize {
                width: 0.0,
                height: 0.0,
            },
        };
        objc_msg_send_stret(
            (&raw mut scr_rect) as *mut c_void,
            inst,
            c"convertRectToScreen:".as_ptr(),
            0,
            0,
            0,
            pt_rect,
        );
        assert_eq!(scr_rect.origin.x, 145.0);
        assert_eq!(scr_rect.origin.y, 265.0);
        assert_eq!(scr_rect.size.width, 0.0);

        let mut back_rect = darwin_gui::coregraphics::CGRect::default();
        objc_msg_send_stret(
            (&raw mut back_rect) as *mut c_void,
            inst,
            c"convertRectFromScreen:".as_ptr(),
            0,
            0,
            0,
            scr_rect,
        );
        assert_eq!(back_rect.origin.x, 45.0);
        assert_eq!(back_rect.origin.y, 65.0);

        *LAST_SCREEN_MOUSE.lock().unwrap() =
            darwin_gui::coregraphics::CGPoint { x: 310.0, y: 275.0 };
        let ev_cls = (&raw const OBJC_CLASS_NSEVENT) as *mut c_void;
        let mloc = loc_fn(ev_cls, c"mouseLocation".as_ptr());
        assert_eq!(mloc.x, 310.0);
        assert_eq!(mloc.y, 275.0);
    }

    #[test]
    fn view_for_window_and_mark_window_dirty_no_deadlock() {
        let nswin = objc_alloc((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void) as usize;
        let view = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void) as usize;
        let layer = objc_alloc((&raw const OBJC_CLASS_CALAYER) as *mut c_void) as usize;
        assert!(nswin != 0 && view != 0 && layer != 0);

        WINDOW_VIEWS
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(nswin, view);
        VIEW_LAYERS
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(view, layer);

        // Mirrors pump_x11_events: temporary MutexGuard must be dropped before mark_window_dirty
        let mut dispatched = false;
        if let Some(found_view) = view_for_window(nswin) {
            assert_eq!(found_view, view);
            mark_window_dirty(nswin);
            dispatched = true;
        }
        assert!(dispatched);
        assert!(DIRTY_LAYERS.lock().unwrap().contains(&layer));

        // Zero-sized rect preservation via objc_msg_send_stret
        WINDOW_FRAMES
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(
                nswin,
                darwin_gui::coregraphics::CGRect {
                    origin: darwin_gui::coregraphics::CGPoint { x: 50.0, y: 80.0 },
                    size: darwin_gui::coregraphics::CGSize {
                        width: 390.0,
                        height: 340.0,
                    },
                },
            );
        let mut out_scr = darwin_gui::coregraphics::CGRect::default();
        objc_msg_send_stret(
            (&raw mut out_scr) as *mut c_void,
            nswin as *mut c_void,
            c"convertRectToScreen:".as_ptr(),
            0,
            0,
            0,
            darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 205.0, y: 82.0 },
                size: darwin_gui::coregraphics::CGSize {
                    width: 0.0,
                    height: 0.0,
                },
            },
        );
        assert_eq!(out_scr.origin.x, 255.0);
        assert_eq!(out_scr.origin.y, 162.0);
        assert_eq!(out_scr.size.width, 0.0);
        assert_eq!(out_scr.size.height, 0.0);
    }

    #[test]
    fn keymap_and_selector_string_work_for_text_input() {
        assert_eq!(map_x11_keycode_and_chars(22, 0xff08, "\x08"), (0x33, "\x7f".to_string()));
        assert_eq!(map_x11_keycode_and_chars(119, 0xffff, ""), (0x75, "\u{f728}".to_string()));
        assert_eq!(map_x11_keycode_and_chars(36, 0xff0d, "\r"), (0x24, "\r".to_string()));
        assert_eq!(map_x11_keycode_and_chars(10, 0x31, "1"), (0x12, "1".to_string()));
        assert_eq!(map_x11_keycode_and_chars(60, 0x2e, "."), (0x2f, ".".to_string()));
        assert_eq!(map_x11_keycode_and_chars(87, 0xffb1, ""), (0x53, "1".to_string()));
        assert_eq!(map_x11_keycode_and_chars(91, 0xffae, ""), (0x41, ".".to_string()));
        assert_eq!(map_x11_keycode_and_chars(113, 0xff51, ""), (0x7b, "\u{f702}".to_string()));

        let s = ns_string_from_selector(c"deleteBackward:".as_ptr());
        assert_eq!(cf::read_cf_string(s).as_deref(), Some("deleteBackward:"));
    }

    #[test]
    fn notification_center_copies_stack_block_and_delivers_notification() {
        #[repr(C)]
        struct TestBlockDesc {
            reserved: usize,
            size: usize,
        }
        #[repr(C)]
        struct TestBlock {
            isa: *const c_void,
            flags: i32,
            reserved: i32,
            invoke: extern "C" fn(*mut c_void, *mut c_void),
            descriptor: *const TestBlockDesc,
            captured_name_slot: *const Mutex<Option<String>>,
            captured_obj_slot: *const AtomicUsize,
        }

        static HIT_NAME: Mutex<Option<String>> = Mutex::new(None);
        static HIT_OBJ: AtomicUsize = AtomicUsize::new(0);
        static DESC: TestBlockDesc = TestBlockDesc {
            reserved: 0,
            size: core::mem::size_of::<TestBlock>(),
        };

        extern "C" fn on_notif(blk: *mut c_void, notif: *mut c_void) {
            let b = unsafe { &*(blk as *const TestBlock) };
            let name_fn: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
                unsafe { core::mem::transmute(objc_msg_send as *const ()) };
            let n = name_fn(notif, c"name".as_ptr());
            let o = name_fn(notif, c"object".as_ptr());
            unsafe {
                *(*b.captured_name_slot).lock().unwrap() = cf::read_cf_string(n);
                (*b.captured_obj_slot).store(o as usize, Ordering::Release);
            }
        }

        let target_win = 0x1234_5678usize as *mut c_void;
        let notif_name = cf::create_cf_string_from_str("NSWindowDidBecomeKeyNotification");
        let token = {
            let mut stack_blk = TestBlock {
                isa: (&raw const NS_CONCRETE_STACK_BLOCK) as *const c_void,
                flags: 0,
                reserved: 0,
                invoke: on_notif,
                descriptor: &raw const DESC,
                captured_name_slot: &raw const HIT_NAME,
                captured_obj_slot: &raw const HIT_OBJ,
            };
            let add_fn: extern "C" fn(
                *mut c_void,
                *const c_char,
                *mut c_void,
                *mut c_void,
                *mut c_void,
                *mut c_void,
            ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
            add_fn(
                (&raw const NSNOTIFICATIONCENTER_SINGLETON) as *mut c_void,
                c"addObserverForName:object:queue:usingBlock:".as_ptr(),
                notif_name,
                target_win,
                core::ptr::null_mut(),
                (&raw mut stack_blk) as *mut c_void,
            )
        };
        assert!(!token.is_null());

        post_ns_notification("NSWindowDidBecomeKeyNotification", target_win);
        assert_eq!(
            HIT_NAME.lock().unwrap().as_deref(),
            Some("NSWindowDidBecomeKeyNotification")
        );
        assert_eq!(HIT_OBJ.load(Ordering::Acquire), target_win as usize);

        let rem_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        rem_fn(
            (&raw const NSNOTIFICATIONCENTER_SINGLETON) as *mut c_void,
            c"removeObserver:".as_ptr(),
            token,
        );
    }

    #[test]
    fn register_objc_categories_attaches_ptr_and_small_methods() {
        #[repr(C)]
        struct PtrMethodEntry {
            name: *const c_char,
            types: *const c_char,
            imp: usize,
        }
        #[repr(C)]
        struct PtrMethodList {
            entsize_and_flags: u32,
            count: u32,
            entries: [PtrMethodEntry; 1],
        }
        #[repr(C)]
        struct SmallMethodEntry {
            name_off: i32,
            types_off: i32,
            imp_off: i32,
        }
        #[repr(C)]
        struct SmallMethodList {
            entsize_and_flags: u32,
            count: u32,
            entries: [SmallMethodEntry; 1],
        }

        #[repr(C)]
        struct SmallTestBlob {
            sel_ref: *const c_char,
            list: SmallMethodList,
        }
        struct SyncBlob(std::cell::UnsafeCell<SmallTestBlob>);
        unsafe impl Sync for SyncBlob {}

        static SMALL_BLOB: SyncBlob = SyncBlob(std::cell::UnsafeCell::new(SmallTestBlob {
            sel_ref: core::ptr::null(),
            list: SmallMethodList {
                entsize_and_flags: 0x8000_000c,
                count: 1,
                entries: [SmallMethodEntry {
                    name_off: 0,
                    types_off: 0,
                    imp_off: 0,
                }],
            },
        }));

        extern "C" fn cat_inst_display_id(_self_obj: *mut c_void, _sel: *const c_char) -> u32 {
            42
        }
        extern "C" fn cat_cls_tag(_self_obj: *mut c_void, _sel: *const c_char) -> u32 {
            99
        }

        let small_list_ptr: *const c_void = unsafe {
            let blob = &mut *SMALL_BLOB.0.get();
            blob.sel_ref = c"macrun_test_small_displayId".as_ptr();
            let entry_addr = (&raw const blob.list.entries[0]) as usize;
            let sel_ref_addr = (&raw const blob.sel_ref) as usize;
            let imp_field_addr = entry_addr + 8;
            let small_imp_addr = cat_inst_display_id as *const () as usize;
            let name_delta = sel_ref_addr as isize - entry_addr as isize;
            let imp_delta = small_imp_addr as isize - imp_field_addr as isize;
            assert!(i32::try_from(name_delta).is_ok() && i32::try_from(imp_delta).is_ok());
            blob.list.entries[0].name_off = name_delta as i32;
            blob.list.entries[0].imp_off = imp_delta as i32;
            (&raw const blob.list) as *const c_void
        };

        let ptr_list = Box::new(PtrMethodList {
            entsize_and_flags: 24,
            count: 1,
            entries: [PtrMethodEntry {
                name: c"macrun_test_class_tag".as_ptr(),
                types: c"I@:".as_ptr(),
                imp: cat_cls_tag as *const () as usize,
            }],
        });

        let cat = Box::new(MachOCategory {
            _name: c"TestCat".as_ptr(),
            cls: (&raw const OBJC_CLASS_NSSCREEN) as *const MachOObjcClass,
            instance_methods: small_list_ptr,
            class_methods: (&*ptr_list as *const PtrMethodList) as *const c_void,
            _protocols: core::ptr::null(),
            _instance_properties: core::ptr::null(),
        });

        register_objc_categories(&[(&*cat as *const MachOCategory) as usize]);

        let call_u32: extern "C" fn(*mut c_void, *const c_char) -> u32 =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        assert_eq!(
            call_u32(
                (&raw const NSSCREEN_MAIN_SINGLETON) as *mut c_void,
                c"macrun_test_small_displayId".as_ptr(),
            ),
            42
        );
        assert_eq!(
            call_u32(
                (&raw const OBJC_CLASS_NSSCREEN) as *mut c_void,
                c"macrun_test_class_tag".as_ptr(),
            ),
            99
        );
    }

    #[test]
    fn popup_focus_and_nsmenu_objc_dispatch() {
        let popup_borderless = objc_alloc((&raw const OBJC_CLASS_NSPANEL) as *mut c_void) as usize;
        let popup_nonactivating = objc_alloc((&raw const OBJC_CLASS_NSPANEL) as *mut c_void) as usize;
        let titled_win = objc_alloc((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void) as usize;
        {
            let mut g = WINDOW_STYLE_MASKS.lock().unwrap();
            let map = g.get_or_insert_with(HashMap::new);
            map.insert(popup_borderless, 0);
            map.insert(popup_nonactivating, menubar::NS_WINDOW_STYLE_MASK_NONACTIVATING_PANEL);
            map.insert(titled_win, 0xf);
        }
        assert!(!window_can_become_key(popup_borderless));
        assert!(!window_can_become_key(popup_nonactivating));
        assert!(window_can_become_key(titled_win));

        // Verify NSMenu + NSMenuItem + NSMutableSet ObjC dispatch
        let set_fn_u: extern "C" fn(*mut c_void, *const c_char, usize) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let set_fn_p: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let init_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let init_item_fn: extern "C" fn(
            *mut c_void,
            *const c_char,
            *mut c_void,
            *const c_char,
            *mut c_void,
        ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let no_arg_fn: extern "C" fn(*mut c_void, *const c_char) -> usize =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };

        let mset = set_fn_u(
            (&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void,
            c"setWithCapacity:".as_ptr(),
            4,
        );
        let obj_a = 0x1001_0001usize as *mut c_void;
        set_fn_p(mset, c"addObject:".as_ptr(), obj_a);
        assert_eq!(
            set_fn_p(mset, c"containsObject:".as_ptr(), obj_a) as usize,
            1
        );

        let menu = init_fn(
            objc_alloc((&raw const OBJC_CLASS_NSMENU) as *mut c_void),
            c"initWithTitle:".as_ptr(),
            cf::create_cf_string_from_str("File"),
        );
        let item = init_item_fn(
            objc_alloc((&raw const OBJC_CLASS_NSMENUITEM) as *mut c_void),
            c"initWithTitle:action:keyEquivalent:".as_ptr(),
            cf::create_cf_string_from_str("Save"),
            c"saveDoc:".as_ptr(),
            cf::create_cf_string_from_str("s"),
        );
        set_fn_p(menu, c"addItem:".as_ptr(), item);
        assert_eq!(no_arg_fn(menu, c"numberOfItems".as_ptr()), 1);
        assert_eq!(
            set_fn_u(menu, c"itemAtIndex:".as_ptr(), 0),
            item
        );

        // Verify frameRectForContentRect: & contentRectForFrameRect: honor stack_rect rather than stale WINDOW_FRAMES
        let test_win = objc_alloc((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void);
        WINDOW_FRAMES
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(
                test_win as usize,
                darwin_gui::coregraphics::CGRect {
                    origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                    size: darwin_gui::coregraphics::CGSize {
                        width: 640.0,
                        height: 480.0,
                    },
                },
            );
        let desired = darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 1450.0, y: 520.0 },
            size: darwin_gui::coregraphics::CGSize {
                width: 640.0,
                height: 480.0,
            },
        };
        let mut out_frame = darwin_gui::coregraphics::CGRect::default();
        objc_msg_send_stret(
            (&raw mut out_frame) as *mut c_void,
            test_win,
            c"frameRectForContentRect:".as_ptr(),
            0,
            0,
            0,
            desired,
        );
        assert_eq!(out_frame.origin.x, 1450.0);
        assert_eq!(out_frame.origin.y, 520.0);
        assert_eq!(out_frame.size.width, 640.0);
        assert_eq!(out_frame.size.height, 480.0);
    }

    #[test]
    fn separator_item_preserves_subclass_isa() {
        let ro = Box::new(MachOClassRo {
            flags: 0,
            instance_start: 8,
            instance_size: 64,
            reserved: 0,
            ivar_layout: core::ptr::null(),
            name: c"QCocoaNSMenuItemTestSub".as_ptr(),
            base_methods: core::ptr::null(),
            base_protocols: core::ptr::null(),
            ivars: core::ptr::null(),
        });
        let sub_cls = Box::new(MachOObjcClass {
            isa: (&raw const OBJC_META_NSMENUITEM) as *const MachOObjcClass,
            superclass: (&raw const OBJC_CLASS_NSMENUITEM) as *const MachOObjcClass,
            cache: core::ptr::null_mut(),
            vtable: core::ptr::null(),
            data: (&*ro as *const MachOClassRo) as usize,
        });
        let msg_noarg: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let sep = msg_noarg(
            (&*sub_cls as *const MachOObjcClass) as *mut c_void,
            c"separatorItem".as_ptr(),
        );
        assert!(!sep.is_null());
        let isa = unsafe { *(sep as *const *const MachOObjcClass) };
        assert_eq!(isa, &*sub_cls as *const MachOObjcClass);
        assert!(menubar::item_is_separator(sep as usize));
        let is_kind = objc_opt_is_kind_of_class(sep, (&*sub_cls as *const MachOObjcClass) as *const c_void);
        assert_eq!(is_kind, 1);
    }

    #[test]
    fn array_with_objects_and_reverse_passing_test() {
        #[repr(C)]
        struct TestBlock {
            isa: *const c_void,
            flags: i32,
            reserved: i32,
            invoke: usize,
            target: *const c_void,
            visited: [usize; 4],
            visited_len: usize,
        }
        extern "C" fn block_match(
            block: *mut TestBlock,
            obj: *const c_void,
            _idx: usize,
            _stop: *mut u8,
        ) -> u8 {
            unsafe {
                let b = &mut *block;
                if b.visited_len < 4 {
                    b.visited[b.visited_len] = obj as usize;
                    b.visited_len += 1;
                }
                if obj == b.target { 1 } else { 0 }
            }
        }

        let arr_fn: extern "C" fn(
            *mut c_void,
            *const c_char,
            *const c_void,
            *const c_void,
            *const c_void,
            *const c_void,
        ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let a = 0x1010_0001usize as *const c_void;
        let b = 0x1010_0002usize as *const c_void;
        let c = 0x1010_0003usize as *const c_void;
        let arr = arr_fn(
            (&raw const OBJC_CLASS_NSARRAY) as *mut c_void,
            c"arrayWithObjects:".as_ptr(),
            a,
            b,
            c,
            core::ptr::null(),
        );
        assert_eq!(cf::cf_array_get_count(arr), 3);

        let mut blk = TestBlock {
            isa: (&raw const NS_CONCRETE_GLOBAL_BLOCK) as *const c_void,
            flags: 0,
            reserved: 0,
            invoke: block_match as *const () as usize,
            target: b,
            visited: [0; 4],
            visited_len: 0,
        };
        let idx_fn: extern "C" fn(*mut c_void, *const c_char, usize, *mut TestBlock) -> usize =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let found = idx_fn(
            arr,
            c"indexOfObjectWithOptions:passingTest:".as_ptr(),
            2,
            &raw mut blk,
        );
        assert_eq!(found, 1);
        assert_eq!(&blk.visited[..blk.visited_len], &[c as usize, b as usize]);

        blk.target = 0x1010_9999usize as *const c_void;
        blk.visited_len = 0;
        let not_found = idx_fn(
            arr,
            c"indexOfObjectWithOptions:passingTest:".as_ptr(),
            2,
            &raw mut blk,
        );
        assert_eq!(not_found, 0x7fff_ffff_ffff_ffff);
        assert_eq!(
            &blk.visited[..blk.visited_len],
            &[c as usize, b as usize, a as usize]
        );
    }

    #[test]
    fn responder_chain_dispatches_nil_target_to_app_delegate() {
        #[repr(C)]
        struct PtrMethodEntry {
            name: *const c_char,
            types: *const c_char,
            imp: usize,
        }
        #[repr(C)]
        struct PtrMethodList {
            entsize_and_flags: u32,
            count: u32,
            entries: [PtrMethodEntry; 1],
        }
        extern "C" fn custom_action_imp(
            _self_obj: *mut c_void,
            _sel: *const c_char,
            _sender: *mut c_void,
        ) {
        }

        let method_list = Box::new(PtrMethodList {
            entsize_and_flags: 24,
            count: 1,
            entries: [PtrMethodEntry {
                name: c"macrun_test_delegate_action:".as_ptr(),
                types: c"v@:@".as_ptr(),
                imp: custom_action_imp as *const () as usize,
            }],
        });
        let ro = Box::new(MachOClassRo {
            flags: 0,
            instance_start: 8,
            instance_size: 64,
            reserved: 0,
            ivar_layout: core::ptr::null(),
            name: c"TestMenuAppDelegate".as_ptr(),
            base_methods: (&*method_list as *const PtrMethodList) as *const c_void,
            base_protocols: core::ptr::null(),
            ivars: core::ptr::null(),
        });
        let del_cls = Box::new(MachOObjcClass {
            isa: (&raw const OBJC_METACLASS_NSOBJECT) as *const MachOObjcClass,
            superclass: (&raw const OBJC_CLASS_NSOBJECT) as *const MachOObjcClass,
            cache: core::ptr::null_mut(),
            vtable: core::ptr::null(),
            data: (&*ro as *const MachOClassRo) as usize,
        });
        let del_obj = objc_alloc((&*del_cls as *const MachOObjcClass) as *mut c_void);

        let set_del_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let prev_del = app_delegate();
        set_del_fn(
            (&raw const NSAPP_SINGLETON) as *mut c_void,
            c"setDelegate:".as_ptr(),
            del_obj,
        );
        let resolved = resolve_action_target(0, c"macrun_test_delegate_action:".as_ptr());
        assert_eq!(resolved, del_obj);
        set_del_fn(
            (&raw const NSAPP_SINGLETON) as *mut c_void,
            c"setDelegate:".as_ptr(),
            prev_del as *mut c_void,
        );

        let show_all_item = 0x9100_0001usize;
        menubar::init_menu_item(
            show_all_item,
            "Show All",
            c"unhideAllApplications:".as_ptr() as usize,
            "",
        );
        let val_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> usize =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        assert_eq!(
            val_fn(
                (&raw const NSAPP_SINGLETON) as *mut c_void,
                c"validateMenuItem:".as_ptr(),
                show_all_item as *mut c_void,
            ),
            0
        );
    }

    #[test]
    fn drag_session_lifecycle_and_dragging_location_abi() {
        static DRAG_TEST_GUARD: Mutex<()> = Mutex::new(());
        let _guard = DRAG_TEST_GUARD.lock().unwrap();

        #[repr(C)]
        struct PtrMethodEntry {
            name: *const c_char,
            types: *const c_char,
            imp: usize,
        }
        #[repr(C)]
        struct PtrMethodList {
            entsize_and_flags: u32,
            count: u32,
            entries: [PtrMethodEntry; 6],
        }

        static CALL_LOG: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
        static LAST_LOC: Mutex<(f64, f64)> = Mutex::new((0.0, 0.0));
        static LAST_END_PT: Mutex<(f64, f64)> = Mutex::new((0.0, 0.0));
        static LAST_END_OP: AtomicUsize = AtomicUsize::new(99);
        static LAST_PERFORM_MASK: AtomicUsize = AtomicUsize::new(0);

        extern "C" fn mock_source_mask(
            _self_obj: *mut c_void,
            _sel: *const c_char,
            _session: *mut c_void,
            _ctx: usize,
        ) -> usize {
            CALL_LOG.lock().unwrap().push("sourceMask");
            1 // NSDragOperationCopy
        }
        extern "C" fn mock_dragging_entered(
            _self_obj: *mut c_void,
            _sel: *const c_char,
            sender: *mut c_void,
        ) -> usize {
            CALL_LOG.lock().unwrap().push("entered");
            let get_pt: extern "C" fn(*mut c_void, *const c_char) -> darwin_gui::coregraphics::CGPoint =
                unsafe { core::mem::transmute(objc_msg_send as *const ()) };
            let pt = get_pt(sender, c"draggingLocation".as_ptr());
            *LAST_LOC.lock().unwrap() = (pt.x, pt.y);
            1
        }
        extern "C" fn mock_dragging_updated(
            _self_obj: *mut c_void,
            _sel: *const c_char,
            _sender: *mut c_void,
        ) -> usize {
            CALL_LOG.lock().unwrap().push("updated");
            1
        }
        extern "C" fn mock_dragging_exited(
            _self_obj: *mut c_void,
            _sel: *const c_char,
            _sender: *mut c_void,
        ) -> usize {
            CALL_LOG.lock().unwrap().push("exited");
            0
        }
        extern "C" fn mock_perform_drag(
            _self_obj: *mut c_void,
            _sel: *const c_char,
            sender: *mut c_void,
        ) -> u8 {
            CALL_LOG.lock().unwrap().push("perform");
            let get_pt: extern "C" fn(*mut c_void, *const c_char) -> darwin_gui::coregraphics::CGPoint =
                unsafe { core::mem::transmute(objc_msg_send as *const ()) };
            let pt = get_pt(sender, c"draggingLocation".as_ptr());
            *LAST_LOC.lock().unwrap() = (pt.x, pt.y);
            let get_u: extern "C" fn(*mut c_void, *const c_char) -> usize =
                unsafe { core::mem::transmute(objc_msg_send as *const ()) };
            LAST_PERFORM_MASK.store(
                get_u(sender, c"draggingSourceOperationMask".as_ptr()),
                Ordering::SeqCst,
            );
            1
        }
        extern "C" fn mock_drag_ended(
            _self_obj: *mut c_void,
            _sel: *const c_char,
            _session: *mut c_void,
            pt: darwin_gui::coregraphics::CGPoint,
            op: usize,
        ) {
            CALL_LOG.lock().unwrap().push("ended");
            *LAST_END_PT.lock().unwrap() = (pt.x, pt.y);
            LAST_END_OP.store(op, Ordering::SeqCst);
        }

        let method_list = Box::new(PtrMethodList {
            entsize_and_flags: 24,
            count: 6,
            entries: [
                PtrMethodEntry {
                    name: c"draggingSession:sourceOperationMaskForDraggingContext:".as_ptr(),
                    types: c"Q@:@q".as_ptr(),
                    imp: mock_source_mask as *const () as usize,
                },
                PtrMethodEntry {
                    name: c"draggingEntered:".as_ptr(),
                    types: c"Q@:@".as_ptr(),
                    imp: mock_dragging_entered as *const () as usize,
                },
                PtrMethodEntry {
                    name: c"draggingUpdated:".as_ptr(),
                    types: c"Q@:@".as_ptr(),
                    imp: mock_dragging_updated as *const () as usize,
                },
                PtrMethodEntry {
                    name: c"draggingExited:".as_ptr(),
                    types: c"v@:@".as_ptr(),
                    imp: mock_dragging_exited as *const () as usize,
                },
                PtrMethodEntry {
                    name: c"performDragOperation:".as_ptr(),
                    types: c"B@:@".as_ptr(),
                    imp: mock_perform_drag as *const () as usize,
                },
                PtrMethodEntry {
                    name: c"draggingSession:endedAtPoint:operation:".as_ptr(),
                    types: c"v@:@{CGPoint=dd}Q".as_ptr(),
                    imp: mock_drag_ended as *const () as usize,
                },
            ],
        });
        let ro = Box::new(MachOClassRo {
            flags: 0,
            instance_start: 8,
            instance_size: 64,
            reserved: 0,
            ivar_layout: core::ptr::null(),
            name: c"TestDragView".as_ptr(),
            base_methods: (&*method_list as *const PtrMethodList) as *const c_void,
            base_protocols: core::ptr::null(),
            ivars: core::ptr::null(),
        });
        let view_cls = Box::new(MachOObjcClass {
            isa: (&raw const OBJC_METACLASS_NSOBJECT) as *const MachOObjcClass,
            superclass: (&raw const OBJC_CLASS_NSVIEW) as *const MachOObjcClass,
            cache: core::ptr::null_mut(),
            vtable: core::ptr::null(),
            data: (&*ro as *const MachOClassRo) as usize,
        });
        let view_obj = objc_alloc((&*view_cls as *const MachOObjcClass) as *mut c_void);
        let win_obj = objc_alloc((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void);

        WINDOW_FRAMES.lock().unwrap().get_or_insert_with(HashMap::new).insert(
            win_obj as usize,
            darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 100.0, y: 200.0 },
                size: darwin_gui::coregraphics::CGSize {
                    width: 800.0,
                    height: 600.0,
                },
            },
        );
        WINDOW_VIEWS
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(win_obj as usize, view_obj as usize);
        VIEW_TO_WINDOW
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(view_obj as usize, win_obj as usize);

        // Also check pasteboardWithName: and NSImage initWithCGImage:size:
        let pb_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let drag_pb = pb_fn(
            (&raw const OBJC_CLASS_NSPASTEBOARD) as *mut c_void,
            c"pasteboardWithName:".as_ptr(),
            cf::create_cf_string_from_str("Apple CFPasteboard drag"),
        );
        assert_eq!(drag_pb as usize, (&raw const NSPASTEBOARD_DRAG_SINGLETON) as usize);

        let img_init: extern "C" fn(
            *mut c_void,
            *const c_char,
            *mut c_void,
        ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let cg_img = darwin_gui::coregraphics::cg_image_create(
            48,
            24,
            8,
            32,
            48 * 4,
            core::ptr::null(),
            0,
            core::ptr::null(),
            core::ptr::null(),
            false,
            0,
        );
        let ns_img = img_init(
            objc_alloc((&raw const OBJC_CLASS_NSIMAGE) as *mut c_void),
            c"initWithCGImage:size:".as_ptr(),
            cg_img,
        );
        let get_sz: extern "C" fn(*mut c_void, *const c_char) -> darwin_gui::coregraphics::CGSize =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let img_sz = get_sz(ns_img, c"size".as_ptr());
        assert_eq!((img_sz.width, img_sz.height), (48.0, 24.0));

        // 1) Normal drag lifecycle: begin -> move -> update -> drop
        CALL_LOG.lock().unwrap().clear();
        let begin_fn: extern "C" fn(
            *mut c_void,
            *const c_char,
            *mut c_void,
            *mut c_void,
            *mut c_void,
        ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let session = begin_fn(
            view_obj,
            c"beginDraggingSessionWithItems:event:source:".as_ptr(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            view_obj,
        );
        assert!(!session.is_null());

        handle_drag_mouse_move(win_obj as usize, 150, 100, 0);
        assert_eq!(*LAST_LOC.lock().unwrap(), (150.0, 500.0));
        handle_drag_mouse_move(win_obj as usize, 320, 250, 0);
        finish_active_drag(Some((win_obj as usize, 320, 250, 0)), false);

        assert!(ACTIVE_DRAG.lock().unwrap().is_none());
        assert_eq!(LAST_PERFORM_MASK.load(Ordering::SeqCst), 1);
        assert_eq!(*LAST_LOC.lock().unwrap(), (320.0, 350.0));
        assert_eq!(*LAST_END_PT.lock().unwrap(), (420.0, 550.0));
        assert_eq!(LAST_END_OP.load(Ordering::SeqCst), 1);
        assert_eq!(
            CALL_LOG.lock().unwrap().as_slice(),
            &["sourceMask", "entered", "updated", "updated", "perform", "ended"]
        );

        // 2) Cancel path: begin -> move -> cancel -> exited + ended with op=0
        CALL_LOG.lock().unwrap().clear();
        LAST_END_OP.store(99, Ordering::SeqCst);
        let _session2 = begin_fn(
            view_obj,
            c"beginDraggingSessionWithItems:event:source:".as_ptr(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            view_obj,
        );
        handle_drag_mouse_move(win_obj as usize, 200, 120, 0);
        finish_active_drag(None, true);
        assert!(ACTIVE_DRAG.lock().unwrap().is_none());
        assert_eq!(LAST_END_OP.load(Ordering::SeqCst), 0);
        assert_eq!(
            CALL_LOG.lock().unwrap().as_slice(),
            &["sourceMask", "entered", "exited", "ended"]
        );
    }

    #[test]
    fn mouse_click_count_tracks_double_and_triple_clicks() {
        static TEST_LOCK: Mutex<()> = Mutex::new(());
        let _guard = TEST_LOCK.lock().unwrap();
        *LAST_CLICK.lock().unwrap() = None;

        assert_eq!(next_click_count(1, 1, 100, 200, 10.0), 1);
        assert_eq!(current_click_count(1, 1), 1);
        assert_eq!(next_click_count(1, 1, 103, 197, 10.2), 2);
        assert_eq!(current_click_count(1, 1), 2);
        assert_eq!(next_click_count(1, 1, 104, 198, 10.4), 3);
        assert_eq!(next_click_count(1, 1, 104, 198, 10.5), 3);
        // Exceeding 0.5s resets to 1
        assert_eq!(next_click_count(1, 1, 104, 198, 11.1), 1);
        // Exceeding 6px distance resets to 1
        assert_eq!(next_click_count(1, 1, 120, 198, 11.2), 1);
        // Changing window or button resets to 1
        assert_eq!(next_click_count(2, 1, 120, 198, 11.3), 1);
        assert_eq!(next_click_count(2, 3, 120, 198, 11.4), 1);
    }

    #[test]
    fn next_event_matching_mask_until_date_idle_and_wake() {
        let _main_rl_guard = cf::MAIN_RL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let app = (&raw const NSAPP_SINGLETON) as *mut c_void;
        let sel = c"nextEventMatchingMask:untilDate:inMode:dequeue:".as_ptr();
        let zero_rect = darwin_gui::coregraphics::CGRect::default();

        // 1. a2 == 0 (untilDate == nil) must return promptly without blocking.
        let t0 = std::time::Instant::now();
        let ev0 = objc_msg_send_builtin(app, sel, usize::MAX as *mut c_void, 0, 0, 1, 0.0, 0.0, 0.0, 0.0, zero_rect);
        assert!(ev0.is_null());
        assert!(t0.elapsed() < std::time::Duration::from_millis(50));

        // 2. Non-zero future NSDate sleeps in wait_main_runloop and wakes promptly on cf_run_loop_wake_up.
        struct WaitState {
            before_waiting: AtomicBool,
            after_waiting: AtomicBool,
            done: AtomicBool,
        }
        let st = Box::into_raw(Box::new(WaitState {
            before_waiting: AtomicBool::new(false),
            after_waiting: AtomicBool::new(false),
            done: AtomicBool::new(false),
        }));
        extern "C" fn on_wait_obs(_obs: *mut c_void, activity: usize, info: *mut c_void) {
            let s = unsafe { &*(info as *const WaitState) };
            if activity == (1 << 5) {
                s.before_waiting.store(true, Ordering::Release);
            } else if activity == (1 << 6) {
                s.after_waiting.store(true, Ordering::Release);
            }
        }
        let obs_ctx = cf::CfRunLoopObserverContext {
            version: 0,
            info: st as *mut c_void,
            retain: core::ptr::null(),
            release: core::ptr::null(),
            copy_description: core::ptr::null(),
        };
        let main_rl = cf::cf_run_loop_get_main();
        let obs = cf::cf_run_loop_observer_create(
            core::ptr::null(),
            (1 << 5) | (1 << 6),
            1,
            0,
            on_wait_obs as *const () as usize,
            &raw const obs_ctx,
        );
        cf::cf_run_loop_add_observer(main_rl, obs, core::ptr::null());

        let st_addr = st as usize;
        let rl_addr = main_rl as usize;
        let waker = std::thread::spawn(move || {
            let s = unsafe { &*(st_addr as *const WaitState) };
            while !s.done.load(Ordering::Acquire) {
                if s.before_waiting.load(Ordering::Acquire) {
                    cf::cf_run_loop_wake_up(rl_addr as *mut c_void);
                }
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        });

        let distant_future = (&raw const NSDATE_DISTANT_FUTURE_SINGLETON) as usize;
        let t1 = std::time::Instant::now();
        for _ in 0..4 {
            let ev = objc_msg_send_builtin(
                app,
                sel,
                usize::MAX as *mut c_void,
                distant_future,
                0,
                1,
                0.0,
                0.0,
                0.0,
                0.0,
                zero_rect,
            );
            assert!(ev.is_null());
            let s = unsafe { &*st };
            if s.before_waiting.load(Ordering::Acquire) && s.after_waiting.load(Ordering::Acquire) {
                break;
            }
        }
        let elapsed = t1.elapsed();
        unsafe { (*st).done.store(true, Ordering::Release) };
        waker.join().unwrap();

        let s = unsafe { &*st };
        assert!(s.before_waiting.load(Ordering::Acquire));
        assert!(s.after_waiting.load(Ordering::Acquire));
        assert!(elapsed < std::time::Duration::from_millis(200));

        cf::cf_run_loop_remove_observer(main_rl, obs, core::ptr::null());
        cf::cf_run_loop_observer_invalidate(obs);
        cf::cf_release(obs);
        unsafe { drop(Box::from_raw(st)) };
    }

    #[test]
    fn runtime_class_pair_inheritance_and_nsfont_work() {
        assert_eq!(
            OBJC_CLASS_NSBUTTON.superclass,
            &raw const crate::objc_extra::OBJC_CLASS_NSCONTROL
        );
        assert_eq!(
            OBJC_CLASS_NSPOPUPBUTTON.superclass,
            &raw const crate::objc_extra::OBJC_CLASS_NSCONTROL
        );
        assert_eq!(
            OBJC_CLASS_NSTEXTFIELD.superclass,
            &raw const crate::objc_extra::OBJC_CLASS_NSCONTROL
        );

        let sub = objc_allocate_class_pair(
            &raw const crate::objc_extra::OBJC_CLASS_NSBOX,
            c"M3TestBoxSubclass".as_ptr(),
            0,
        );
        assert!(!sub.is_null());
        let sub_meta = object_get_class(sub as *const *const ObjcClass);
        assert_ne!(
            sub_meta as *const ObjcClass,
            &raw const OBJC_METACLASS_NSOBJECT
        );
        assert_eq!(
            class_get_superclass(sub_meta),
            &raw const crate::objc_extra::OBJC_META_NSBOX
        );
        objc_register_class_pair(sub);
        assert_eq!(
            objc_look_up_class(c"M3TestBoxSubclass".as_ptr()),
            sub as *const c_void
        );

        let inst = objc_alloc(sub);
        assert_ne!(
            objc_opt_is_kind_of_class(inst, (&raw const OBJC_CLASS_NSVIEW) as *const c_void),
            0
        );

        // Verify lookup_imp_from_class walks through OBJC_CLASS_MAGIC built-in classes
        extern "C" fn dummy_view_imp() {}
        objc_class_add_method(
            (&raw const OBJC_CLASS_NSVIEW) as *mut c_void,
            c"m3TestCategoryMethod".as_ptr(),
            dummy_view_imp as *const c_void,
            c"v@:".as_ptr(),
        );
        assert_eq!(
            lookup_imp_from_class(sub as *const MachOObjcClass, "m3TestCategoryMethod"),
            dummy_view_imp as *const () as usize
        );

        // Verify NSFont systemFontOfSize:weight: and pointSize
        let font = objc_nsfont_system_weight(
            (&raw const OBJC_CLASS_NSFONT) as *mut c_void,
            c"systemFontOfSize:weight:".as_ptr(),
            15.0,
            0.4,
        );
        assert!(!font.is_null());
        assert_eq!(
            objc_opt_is_kind_of_class(font, (&raw const OBJC_CLASS_NSFONT) as *const c_void),
            1
        );
        assert!((objc_nsfont_point_size(font, c"pointSize".as_ptr()) - 15.0).abs() < 1e-6);
    }

    #[test]
    fn info_plist_string_is_strict_about_value_type() {
        let xml = r#"<plist><dict>
            <key>NSMainNibFile</key>
            <string>QLab</string>
            <key>NSAppleScriptEnabled</key><true/>
            <key>NSPrincipalClass</key>  <string>Q&amp;Lab</string>
        </dict></plist>"#;
        assert_eq!(info_plist_string(xml, "NSMainNibFile").as_deref(), Some("QLab"));
        assert_eq!(info_plist_string(xml, "NSPrincipalClass").as_deref(), Some("Q&Lab"));
        // A boolean must not be mistaken for the next <string> in the document.
        assert_eq!(info_plist_string(xml, "NSAppleScriptEnabled"), None);
        assert_eq!(info_plist_string(xml, "Missing"), None);
    }

    #[test]
    fn nib_outlets_wire_guest_setters_and_ivars() {
        #[repr(C)]
        struct PtrMethodEntry {
            name: *const c_char,
            types: *const c_char,
            imp: usize,
        }
        #[repr(C)]
        struct PtrMethodList {
            entsize_and_flags: u32,
            count: u32,
            entries: [PtrMethodEntry; 1],
        }
        #[repr(C)]
        struct IvarEntry {
            offset: *const u32,
            name: *const c_char,
            types: *const c_char,
            alignment: u32,
            size: u32,
        }
        #[repr(C)]
        struct IvarList {
            entsize: u32,
            count: u32,
            entries: [IvarEntry; 2],
        }
        static SETTER_ARG: AtomicUsize = AtomicUsize::new(0);
        extern "C" fn set_helper_imp(_s: *mut c_void, _sel: *const c_char, v: *mut c_void) {
            SETTER_ARG.store(v as usize, Ordering::SeqCst);
        }
        static OFF_WINDOW: u32 = 16;
        static OFF_CTRL: u32 = 24;

        let methods = Box::new(PtrMethodList {
            entsize_and_flags: 24,
            count: 1,
            entries: [PtrMethodEntry {
                name: c"setHelper:".as_ptr(),
                types: c"v@:@".as_ptr(),
                imp: set_helper_imp as *const () as usize,
            }],
        });
        let ivars = Box::new(IvarList {
            entsize: 32,
            count: 2,
            entries: [
                IvarEntry {
                    offset: &raw const OFF_WINDOW,
                    name: c"_eulaWindow".as_ptr(),
                    types: c"@".as_ptr(),
                    alignment: 3,
                    size: 8,
                },
                IvarEntry {
                    offset: &raw const OFF_CTRL,
                    name: c"aboutController".as_ptr(),
                    types: c"@".as_ptr(),
                    alignment: 3,
                    size: 8,
                },
            ],
        });
        let ro = Box::new(MachOClassRo {
            flags: 0,
            instance_start: 8,
            instance_size: 64,
            reserved: 0,
            ivar_layout: core::ptr::null(),
            name: c"MacrunNibOwnerTest".as_ptr(),
            base_methods: (&*methods as *const PtrMethodList) as *const c_void,
            base_protocols: core::ptr::null(),
            ivars: (&*ivars as *const IvarList) as *const c_void,
        });
        let cls = Box::new(MachOObjcClass {
            isa: (&raw const OBJC_META_NSAPPLICATION) as *const MachOObjcClass,
            superclass: (&raw const OBJC_CLASS_NSAPPLICATION) as *const MachOObjcClass,
            cache: core::ptr::null_mut(),
            vtable: core::ptr::null(),
            data: (&*ro as *const MachOClassRo) as usize,
        });
        let cls_ptr = (&*cls as *const MachOObjcClass) as *mut c_void;
        assert!(class_inherits_from(
            cls_ptr,
            (&raw const OBJC_CLASS_NSAPPLICATION) as *const c_void
        ));
        assert!(!class_inherits_from(
            cls_ptr,
            (&raw const OBJC_CLASS_NSWINDOW) as *const c_void
        ));
        assert_eq!(macho_class_name(cls_ptr as usize), Some("MacrunNibOwnerTest"));
        assert_eq!(find_ivar_offset(cls_ptr, &["eulaWindow", "_eulaWindow"]), Some(16));

        let owner = objc_alloc(cls_ptr);
        let dst_a = 0x7100_0010usize as *mut c_void;
        let dst_b = 0x7100_0020usize as *mut c_void;
        let dst_c = 0x7100_0030usize as *mut c_void;
        assert!(connect_nib_outlet(owner, "helper", dst_a));
        assert_eq!(SETTER_ARG.load(Ordering::SeqCst), dst_a as usize);
        assert!(connect_nib_outlet(owner, "eulaWindow", dst_b));
        assert!(connect_nib_outlet(owner, "aboutController", dst_c));
        unsafe {
            assert_eq!(*((owner as usize + 16) as *const usize), dst_b as usize);
            assert_eq!(*((owner as usize + 24) as *const usize), dst_c as usize);
        }
        assert!(!connect_nib_outlet(owner, "noSuchOutlet", dst_a));
    }

    #[test]
    fn tier1_2_3_undo_autolayout_tabview_and_nsimage() {
        // Tier 1: NSImage initWithData: decodes a 1x1 PNG into a valid CGImageRef
        const PNG_1X1: &[u8] = &[
            0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A,
            0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
            0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
            0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
            0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41,
            0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
            0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99,
            0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
            0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
        ];
        let data = cf::cf_data_create(core::ptr::null(), PNG_1X1.as_ptr(), PNG_1X1.len() as isize);
        let img = objc_alloc((&raw const OBJC_CLASS_NSIMAGE) as *mut c_void);
        let _ = msg_send1(img, sel_register_name(c"initWithData:".as_ptr()), data);
        let cg = msg_send0(img, c"CGImageForProposedRect:context:hints:");
        assert!(!cg.is_null(), "NSImage initWithData: should produce CGImageRef");
        assert_eq!(darwin_gui::coregraphics::cg_image_get_width(cg), 1);

        // Tier 2: NSUndoManager registerUndo -> undo -> redo
        let um = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
        assert_eq!(msg_send0(um, c"canUndo") as usize, 0);
        let dummy = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
        let sel_reg = sel_register_name(c"registerUndoWithTarget:selector:object:".as_ptr());
        let f_reg: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *const c_char, *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let _ = f_reg(um, sel_reg, dummy, sel_register_name(c"description".as_ptr()), core::ptr::null_mut());
        assert_eq!(msg_send0(um, c"canUndo") as usize, 1);
        let _ = msg_send0(um, c"undo");
        assert_eq!(msg_send0(um, c"canUndo") as usize, 0);
        assert_eq!(msg_send0(um, c"canRedo") as usize, 1);
        let _ = msg_send0(um, c"redo");
        assert_eq!(msg_send0(um, c"canUndo") as usize, 1);

        // Tier 3: NSTabView switching
        let tv = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
        let t0 = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
        let t1 = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
        let _ = msg_send1(tv, sel_register_name(c"addTabViewItem:".as_ptr()), t0);
        let _ = msg_send1(tv, sel_register_name(c"addTabViewItem:".as_ptr()), t1);
        assert_eq!(msg_send0(tv, c"numberOfTabViewItems") as usize, 2);
        let _ = msg_send1(tv, sel_register_name(c"selectTabViewItemAtIndex:".as_ptr()), 1usize as *mut c_void);
        assert_eq!(msg_send0(tv, c"selectedTabViewItem"), t1);

        // Tier 3: NSLayoutConstraint solver
        let v1 = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
        LAYOUT_CONSTRAINTS.lock().unwrap().get_or_insert_with(HashMap::new).insert(
            0x7999_0001,
            LayoutConstraintSpec {
                first_item: v1 as usize,
                first_attr: 7, // Width
                relation: 0,
                second_item: 0,
                second_attr: 0,
                multiplier: 1.0,
                constant: 240.0,
                active: true,
            },
        );
        apply_active_layout_constraints(&[0x7999_0001]);
        let r = WINDOW_FRAMES.lock().unwrap().as_ref().and_then(|m| m.get(&(v1 as usize)).copied()).unwrap();
        assert!((r.size.width - 240.0).abs() < 1e-6);

        // Next-Wave: Opt-in Metal->Vulkan MTLDevice exposes real GPU name + command queue
        let dev = create_vulkan_mtl_device("AMD Radeon Vulkan");
        let name_cf = msg_send0(dev, c"name");
        assert_eq!(cf::read_cf_string(name_cf).as_deref(), Some("AMD Radeon Vulkan"));
        let cq = msg_send0(dev, c"newCommandQueue");
        assert!(!cq.is_null());

        // Next-Wave: AVPlayer lifecycle
        let dummy_item = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
        let player = msg_send1(
            (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void,
            sel_register_name(c"playerWithPlayerItem:".as_ptr()),
            dummy_item,
        );
        assert_eq!(msg_send0(player, c"currentItem"), dummy_item);
        let _ = msg_send0(player, c"play");
        assert_eq!(crate::avfoundation::is_player_playing(player as usize), Some(true));
        let _ = msg_send0(player, c"pause");
        assert_eq!(crate::avfoundation::is_player_playing(player as usize), Some(false));

        // Xcode 27.2 AppKit NSOutlineView / NSTableView contract tests
        let ov = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
        let item0 = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
        let item1 = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
        OUTLINE_ROW_ITEMS
            .lock()
            .unwrap()
            .get_or_insert_with(HashMap::new)
            .insert(ov as usize, vec![item0 as usize, item1 as usize]);
        assert_eq!(msg_send1(ov, sel_register_name(c"itemAtRow:".as_ptr()), 1usize as *mut c_void), item1);
        assert_eq!(msg_send1(ov, sel_register_name(c"rowForItem:".as_ptr()), item1) as isize, 1);
        assert_eq!(msg_send1(ov, sel_register_name(c"childIndexForItem:".as_ptr()), item0) as isize, 0);
        assert_eq!(msg_send0(ov, c"numberOfSelectedRows") as usize, 0);
        let iset = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
        INDEX_SETS.lock().unwrap().get_or_insert_with(HashMap::new).insert(iset as usize, vec![1]);
        let f_sel: extern "C" fn(*mut c_void, *const c_char, *mut c_void, u8) =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        f_sel(ov, sel_register_name(c"selectRowIndexes:byExtendingSelection:".as_ptr()), iset, 0);
        assert_eq!(msg_send0(ov, c"numberOfSelectedRows") as usize, 1);
        assert_eq!(msg_send1(ov, sel_register_name(c"isRowSelected:".as_ptr()), 1usize as *mut c_void) as usize, 1);
        assert_eq!(msg_send1(ov, sel_register_name(c"isRowSelected:".as_ptr()), 0usize as *mut c_void) as usize, 0);
        let _ = msg_send1(ov, sel_register_name(c"expandItem:".as_ptr()), item0);
        assert_eq!(msg_send1(ov, sel_register_name(c"isItemExpanded:".as_ptr()), item0) as usize, 1);
        let _ = msg_send1(ov, sel_register_name(c"collapseItem:".as_ptr()), item0);
        assert_eq!(msg_send1(ov, sel_register_name(c"isItemExpanded:".as_ptr()), item0) as usize, 0);
        let _ = msg_send1(ov, sel_register_name(c"deselectRow:".as_ptr()), 1usize as *mut c_void);
        assert_eq!(msg_send0(ov, c"numberOfSelectedRows") as usize, 0);
    }

    #[test]
    fn xcode27_nsobject_protocol_class_and_instance_methods() {
        let ns_obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
        assert!(!ns_obj.is_null());
        assert_ne!(msg_send0(ns_obj, c"hash") as usize, 0);
        assert_eq!(msg_send0(ns_obj, c"isProxy") as usize, 0);
        assert_eq!(msg_send0(ns_obj, c"retainCount") as usize, 1);
        assert_eq!(msg_send0(ns_obj, c"allowsWeakReference") as usize, 1);
        assert_eq!(msg_send0(ns_obj, c"retainWeakReference") as usize, 1);
        assert_eq!(msg_send0(ns_obj, c"isNSObject__") as usize, 1);
        assert!(!msg_send0(ns_obj, c"zone").is_null());
        assert!(!msg_send0(ns_obj, c"classForCoder").is_null());

        let s = cf::create_cf_string_from_str("hello");
        assert_eq!(msg_send0(s, c"isNSString__") as usize, 1);
        assert_ne!(msg_send0(s, c"hash") as usize, 0);

        let desc_sel = sel_register_name(c"description".as_ptr());
        let performed = msg_send1(ns_obj, sel_register_name(c"performSelector:".as_ptr()), desc_sel as *mut c_void);
        assert!(!performed.is_null());

        let sig = msg_send1(ns_obj, sel_register_name(c"methodSignatureForSelector:".as_ptr()), desc_sel as *mut c_void);
        assert!(!sig.is_null());

        let cls = (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void;
        assert_eq!(msg_send1(cls, sel_register_name(c"isSubclassOfClass:".as_ptr()), cls) as usize, 1);
        let _ = msg_send1(cls, sel_register_name(c"setVersion:".as_ptr()), 7usize as *mut c_void);
        assert_eq!(msg_send0(cls, c"version") as usize, 7);
    }

    #[test]
    fn nsurl_bookmark_roundtrip_and_nsthread_main_queue() {
        let nsurl_cls = (&raw const OBJC_CLASS_NSURL) as *mut c_void;
        let p = cf::create_cf_string_from_str("/tmp/test_audio.wav");
        let url = msg_send1(nsurl_cls, sel_register_name(c"fileURLWithPath:".as_ptr()), p);
        assert!(!url.is_null());

        let bm_sel = sel_register_name(
            c"bookmarkDataWithOptions:includingResourceValuesForKeys:relativeToURL:error:".as_ptr(),
        );
        let bm_fn: extern "C" fn(*mut c_void, *const c_char, usize, *mut c_void, *mut c_void, *mut *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let mut err: *mut c_void = core::ptr::null_mut();
        let bm = bm_fn(url, bm_sel, 0, core::ptr::null_mut(), core::ptr::null_mut(), &raw mut err);
        assert!(!bm.is_null());
        assert!(err.is_null());
        assert!(msg_send0(bm, c"length") as usize > 10);

        let res_sel = sel_register_name(
            c"URLByResolvingBookmarkData:options:relativeToURL:bookmarkDataIsStale:error:".as_ptr(),
        );
        let res_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void, usize, *mut c_void, *mut u8, *mut *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let mut stale: u8 = 1;
        let resolved = res_fn(nsurl_cls, res_sel, bm, 0, core::ptr::null_mut(), &raw mut stale, &raw mut err);
        assert!(!resolved.is_null());
        assert_eq!(stale, 0);
        let resolved_path = cf::read_cf_string(msg_send0(resolved, c"path")).unwrap_or_default();
        assert_eq!(resolved_path, "/tmp/test_audio.wav");

        // Test background thread queueing onto main thread selector queue
        let target = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
        let desc_sel = sel_register_name(c"description".as_ptr());
        let p_sel = sel_register_name(c"performSelectorOnMainThread:withObject:waitUntilDone:".as_ptr());
        let pf: extern "C" fn(*mut c_void, *const c_char, *const c_char, *mut c_void, u8) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let t_u = target as usize;
        let p_u = p_sel as usize;
        let d_u = desc_sel as usize;
        let h = std::thread::spawn(move || {
            let _ = pf(t_u as *mut c_void, p_u as *const c_char, d_u as *const c_char, core::ptr::null_mut(), 1);
        });
        for _ in 0..40 {
            if drain_main_thread_selectors() > 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        h.join().unwrap();
    }

    #[test]
    fn array0_mutable_copy_cfboolean_and_indexes_passing_test() {
        // 1. NS_ARRAY0_STRUCT mutableCopy produces a real mutable CFArray that survives insert + copy
        let a0 = (&raw const crate::objc_extra::NS_ARRAY0_STRUCT) as *mut c_void;
        let m = msg_send0(a0, c"mutableCopy");
        assert_ne!(m, a0);
        let item = cf::create_cf_string_from_str("Patch 1");
        let ins_sel = sel_register_name(c"insertObject:atIndex:".as_ptr());
        let ins_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void, usize) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        ins_fn(m, ins_sel, item, 0);
        let snap = msg_send0(m, c"copy");
        assert_ne!(snap, m);
        assert_eq!(msg_send0(snap, c"count") as usize, 1);

        // Mutating m further does not mutate snap
        let item2 = cf::create_cf_string_from_str("Patch 2");
        ins_fn(m, ins_sel, item2, 1);
        assert_eq!(msg_send0(m, c"count") as usize, 2);
        assert_eq!(msg_send0(snap, c"count") as usize, 1);

        // 2. CFBoolean direct struct (___kCFBooleanTrue / ___kCFBooleanFalse) boolValue
        let b_true = cf::K_CF_BOOLEAN_TRUE.0 as *mut c_void;
        let b_false = cf::K_CF_BOOLEAN_FALSE.0 as *mut c_void;
        assert_eq!(msg_send0(b_true, c"boolValue") as usize, 1);
        assert_eq!(msg_send0(b_false, c"boolValue") as usize, 0);
        assert_eq!(msg_send0(b_true, c"integerValue") as usize, 1);

        // 3. indexesOfObjectsPassingTest: invokes predicate block
        #[repr(C)]
        struct TestBlock {
            isa: usize,
            flags: i32,
            reserved: i32,
            invoke: usize,
        }
        extern "C" fn match_patch2(_blk: *mut c_void, obj: *mut c_void, _idx: usize, _stop: *mut u8) -> u8 {
            if cf::read_cf_string(obj).as_deref() == Some("Patch 2") { 1 } else { 0 }
        }
        let blk = TestBlock {
            isa: 0,
            flags: 0,
            reserved: 0,
            invoke: match_patch2 as *const () as usize,
        };
        let idx_sel = sel_register_name(c"indexesOfObjectsPassingTest:".as_ptr());
        let idx_set = msg_send1(m, idx_sel, (&raw const blk) as *mut c_void);
        assert_eq!(msg_send0(idx_set, c"count") as usize, 1);
        let contains_sel = sel_register_name(c"containsIndex:".as_ptr());
        assert_eq!(msg_send1(idx_set, contains_sel, 1usize as *mut c_void) as usize, 1);
        assert_eq!(msg_send1(idx_set, contains_sel, 0usize as *mut c_void) as usize, 0);
    }
}
