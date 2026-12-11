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
            name: $name.as_ptr(),
        };
        pub static $cls: ObjcClass = ObjcClass {
            isa: &raw const $meta,
            superclass: &raw const $super_cls,
            cache: (&raw const OBJC_EMPTY_CACHE) as *const c_void,
            vtable: OBJC_CLASS_MAGIC as *const c_void,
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
    name: c"NSObject".as_ptr(),
};

#[unsafe(no_mangle)]
pub static OBJC_CLASS_NSOBJECT: ObjcClass = ObjcClass {
    isa: &raw const OBJC_METACLASS_NSOBJECT,
    superclass: core::ptr::null(),
    cache: (&raw const OBJC_EMPTY_CACHE) as *const c_void,
    vtable: OBJC_CLASS_MAGIC as *const c_void,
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
    name: c"NSPanel".as_ptr(),
};
pub static OBJC_CLASS_NSPANEL: ObjcClass = ObjcClass {
    isa: &raw const OBJC_META_NSPANEL,
    superclass: &raw const OBJC_CLASS_NSWINDOW,
    cache: (&raw const OBJC_EMPTY_CACHE) as *const c_void,
    vtable: OBJC_CLASS_MAGIC as *const c_void,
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
    name: c"NSConstantArray".as_ptr(),
};
pub static OBJC_CLASS_NSCONSTANTARRAY: ObjcClass = ObjcClass {
    isa: &raw const OBJC_META_NSCONSTANTARRAY,
    superclass: &raw const OBJC_CLASS_NSARRAY,
    cache: (&raw const OBJC_EMPTY_CACHE) as *const c_void,
    vtable: OBJC_CLASS_MAGIC as *const c_void,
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
    let app_ptr = (&raw const NSAPP_SINGLETON) as *mut c_void;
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
            };
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                unsafe { core::mem::transmute(imp) };
            f(d as *mut c_void, sel, (&raw const notif) as *mut c_void);
        }
    }
    post_ns_notification("NSApplicationDidBecomeActiveNotification", app_ptr);
}

fn set_key_window(nswin: usize) {
    if nswin != 0 {
        activate_app_if_needed();
    }
    let prev = KEY_WINDOW.swap(nswin, Ordering::AcqRel);
    if prev != nswin {
        if prev != 0 {
            post_ns_notification("NSWindowDidResignKeyNotification", prev as *mut c_void);
        }
        if nswin != 0 {
            post_ns_notification("NSWindowDidBecomeKeyNotification", nswin as *mut c_void);
            post_ns_notification("NSWindowDidBecomeMainNotification", nswin as *mut c_void);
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

fn macho_instance_size(cls: *const c_void) -> usize {
    let addr = cls as usize;
    if !is_valid_ptr(addr) {
        return 64;
    }
    let mc = unsafe { &*(cls as *const MachOObjcClass) };
    if mc.vtable as usize == OBJC_CLASS_MAGIC {
        return 64;
    }
    let ro_addr = mc.data & !7usize;
    if !is_valid_ptr(ro_addr) {
        return 64;
    }
    let ro = unsafe { &*(ro_addr as *const MachOClassRo) };
    let sz = ro.instance_size as usize;
    sz.clamp(64, 65536)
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
    {
        let mut guard = WINDOW_FRAMES.lock().unwrap();
        let map = guard.get_or_insert_with(HashMap::new);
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

#[inline]
fn builtin_float_imp(sname: &str) -> usize {
    match sname {
        "backingScaleFactor" | "contentsScale" | "userSpaceScaleFactor" | "alphaValue" => {
            objc_return_one_f64 as *const () as usize
        }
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
    if cls.is_null() {
        return core::ptr::null_mut();
    }
    let sz = macho_instance_size(cls);
    let mem = unsafe { calloc(1, sz) };
    if !mem.is_null() {
        unsafe { *(mem as *mut *const ObjcClass) = cls as *const ObjcClass };
    }
    mem
}

pub extern "C" fn objc_alloc_init(cls: *mut c_void) -> *mut c_void {
    let inst = objc_alloc(cls);
    if inst.is_null() {
        return core::ptr::null_mut();
    }
    let init_imp = resolve_macho_imp(inst, c"init".as_ptr());
    if init_imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
            unsafe { core::mem::transmute(init_imp) };
        return f(inst, c"init".as_ptr());
    }
    inst
}

fn is_objc_class(obj: *const c_void) -> bool {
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

fn mark_window_dirty(win: usize) {
    if !is_valid_ptr(win) {
        return;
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
        .and_then(|m| m.get(&((&raw const NSAPP_SINGLETON) as usize)).copied())
        .unwrap_or(0)
}

/// Resolve an Objective-C menu/control target using AppKit's responder chain when `target == 0`.
pub fn resolve_action_target(target: usize, action: *const c_char) -> *mut c_void {
    if target != 0 {
        return target as *mut c_void;
    }
    if action.is_null() {
        return (&raw const NSAPP_SINGLETON) as *mut c_void;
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
    let app_ptr = (&raw const NSAPP_SINGLETON) as usize;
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
    let app_ptr = (&raw const NSAPP_SINGLETON) as usize;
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
    for (nswin, wid) in win_list {
        let mask = window_style_mask(nswin);
        let is_panel =
            objc_opt_is_kind_of_class(nswin as *const c_void, (&raw const OBJC_CLASS_NSPANEL) as *const c_void)
                != 0;
        if menubar::window_eligible_for_menubar(mask, is_panel) {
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

/// Drain X11 events, synthesize Cocoa `NSEvent` objects, and forward them into AppKit/Qt views.
pub fn pump_x11_events() -> usize {
    let events = darwin_gui::x11_backend::pump_events();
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
                    {
                        let mut guard = WINDOW_FRAMES.lock().unwrap();
                        let map = guard.get_or_insert_with(HashMap::new);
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
                    }
                    if let Some(v) = view {
                        sync_view_subtree_gl_rects(v);
                        invoke_window_delegate_sel(nswin, c"windowDidResize:");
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
                if let Some(view) = view_for_window(nswin) {
                    if std::env::var("MACRUN_TRACE_GUI").is_ok() {
                        eprintln!(
                            "[macrun-gui] mouseDown(win_id={win_id}, btn={button}, x11=({x},{y}), cocoa_y={cocoa_y:.1}, view=0x{view:x})"
                        );
                    }
                    dispatch_view_event(view, sel, ev_ptr);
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
                if let Some(view) = view_for_window(nswin) {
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
                if let Some(view) = view_for_window(nswin) {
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
                if let Some(view) = view_for_window(nswin) {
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

pub extern "C" fn objc_msg_send_builtin(
    self_obj: *mut c_void,
    sel: *const c_char,
    a1: *mut c_void,
    a2: usize,
    a3: usize,
    a4: usize,
    stack_rect: darwin_gui::coregraphics::CGRect,
) -> *mut c_void {
    if self_obj.is_null() || sel.is_null() {
        return core::ptr::null_mut();
    }
    let sname = sel_str(sel);
    if std::env::var("MACRUN_TRACE_OBJC").is_ok() {
        let cname = unsafe { CStr::from_ptr(object_get_class_name(self_obj as *const *const ObjcClass)) }
            .to_str()
            .unwrap_or("?");
        eprintln!("[macrun-objc] [{cname} {sname}] (self=0x{:x})", self_obj as usize);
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
        "length" => cf::cf_string_get_length(self_obj) as usize as *mut c_void,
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
                .and_then(|m| m.get(&(self_obj as usize)).cloned());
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
            set_len.unwrap_or_else(|| cf::cf_array_get_count(self_obj).max(0) as usize)
                as *mut c_void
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
        "addObject:" => {
            let mut g = MUTABLE_SETS.lock().unwrap();
            let map = g.get_or_insert_with(HashMap::new);
            if let Some(items) = map.get_mut(&(self_obj as usize)) {
                let item = a1 as usize;
                if item != 0 && !items.contains(&item) {
                    items.push(item);
                }
            }
            core::ptr::null_mut()
        }
        "removeObject:" => {
            if let Some(items) = MUTABLE_SETS
                .lock()
                .unwrap()
                .as_mut()
                .and_then(|m| m.get_mut(&(self_obj as usize)))
            {
                items.retain(|&x| x != a1 as usize);
            }
            core::ptr::null_mut()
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
        "stringWithUTF8String:" => {
            cf::cf_string_create_with_cstring(core::ptr::null(), a1 as *const c_char, 0x0800_0100)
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
        "compare:" => {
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
        "arrayWithObjects:count:" => cf::cf_array_create(
            core::ptr::null(),
            a1 as *const *const c_void,
            a2 as isize,
            core::ptr::null(),
        ),
        "numberWithInt:" => {
            let v = (a1 as usize as u32 as i32) as i64;
            cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
        }
        "numberWithUnsignedInt:" => {
            let v = (a1 as usize as u32) as i64;
            cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
        }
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
                out as usize as *mut c_void
            } else {
                core::ptr::null_mut()
            }
        }
        "description" => cf::create_cf_string_from_str("<ObjCObject>"),
        "beginActivityWithOptions:reason:" => (&raw const NSPROCESSINFO_SINGLETON) as *mut c_void,
        "sharedApplication" => {
            let app = (&raw const NSAPP_SINGLETON) as *mut c_void;
            unsafe { DARWIN_NSAPP = app; }
            app
        }
        "mainScreen" | "screen" => (&raw const NSSCREEN_MAIN_SINGLETON) as *mut c_void,
        "screens" => {
            let scr = (&raw const NSSCREEN_MAIN_SINGLETON) as *const c_void;
            let arr = [scr];
            cf::cf_array_create(core::ptr::null(), arr.as_ptr(), 1, core::ptr::null())
        }
        "deviceDescription" => {
            static SCREEN_DESC_DICT: AtomicUsize = AtomicUsize::new(0);
            let cached = SCREEN_DESC_DICT.load(Ordering::Acquire);
            if cached != 0 {
                return cached as *mut c_void;
            }
            let k = cf::create_cf_string_from_str("NSScreenNumber") as *const c_void;
            let v_num: i64 = 1;
            let v = cf::cf_number_create(core::ptr::null(), 4, (&raw const v_num) as *const c_void)
                as *const c_void;
            let dict = cf::cf_dictionary_create(
                core::ptr::null(),
                &k,
                &v,
                1,
                core::ptr::null(),
                core::ptr::null(),
            );
            SCREEN_DESC_DICT.store(dict as usize, Ordering::Release);
            dict
        }
        "depth" => 520usize as *mut c_void, // NSWindowDepth 32-bit ARGB (24-bit color)
        "colorSpace" => (&raw const OBJC_CLASS_NSCOLORSPACE) as *mut c_void,
        "alloc" | "allocWithZone:" => objc_alloc(self_obj),
        "new" => objc_alloc_init(self_obj),
        "init" => {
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
        "isSeparatorItem" => (if menubar::item_is_separator(self_obj as usize) {
            1usize
        } else {
            0usize
        }) as *mut c_void,
        "addItem:" => {
            menubar::menu_insert_item(self_obj as usize, a1 as usize, None);
            if menubar::main_menu() == self_obj as usize {
                attach_menubar_to_eligible_windows();
            }
            core::ptr::null_mut()
        }
        "insertItem:atIndex:" => {
            menubar::menu_insert_item(self_obj as usize, a1 as usize, Some(a2));
            if menubar::main_menu() == self_obj as usize {
                attach_menubar_to_eligible_windows();
            }
            core::ptr::null_mut()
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
        "itemWithTag:" => menubar::menu_item_with_tag(self_obj as usize, a1 as isize) as *mut c_void,
        "indexOfItem:" => {
            (menubar::menu_index_of_item(self_obj as usize, a1 as usize) as usize) as *mut c_void
        }
        "indexOfItemWithTag:" => {
            (menubar::menu_index_of_item_with_tag(self_obj as usize, a1 as isize) as usize)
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
            } else {
                menubar::item_parent_menu(self_obj as usize) as *mut c_void
            }
        }
        "setTarget:" => {
            menubar::set_item_target(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "target" => menubar::item_target(self_obj as usize) as *mut c_void,
        "setAction:" => {
            menubar::set_item_action(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "action" => menubar::item_action(self_obj as usize) as *mut c_void,
        "setTag:" => {
            menubar::set_item_tag(self_obj as usize, a1 as isize);
            core::ptr::null_mut()
        }
        "tag" => (menubar::item_tag(self_obj as usize) as usize) as *mut c_void,
        "setEnabled:" => {
            if is_ns_menu_item(self_obj) {
                menubar::set_item_enabled(self_obj as usize, (a1 as usize & 0xff) != 0);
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
                1usize as *mut c_void
            }
        }
        "setState:" => {
            menubar::set_item_state(self_obj as usize, a1 as isize);
            core::ptr::null_mut()
        }
        "state" => (menubar::item_state(self_obj as usize) as usize) as *mut c_void,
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
            if sname == "setMainMenu:" || self_obj == (&raw const NSAPP_SINGLETON) as *mut c_void
            {
                menubar::set_main_menu(a1 as usize);
                attach_menubar_to_eligible_windows();
            }
            core::ptr::null_mut()
        }
        "mainMenu" => menubar::main_menu() as *mut c_void,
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
            let is_panel = objc_opt_is_kind_of_class(
                self_obj as *const c_void,
                (&raw const OBJC_CLASS_NSPANEL) as *const c_void,
            ) != 0;
            let use_menubar = menubar::main_menu() != 0
                && menubar::window_eligible_for_menubar(style_mask, is_panel);
            let top_inset = if use_menubar {
                menubar::MENU_BAR_HEIGHT
            } else {
                0
            };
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
                if use_menubar {
                    menubar::mark_window_has_menubar(win_id);
                }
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
                WINDOW_FRAMES
                    .lock()
                    .unwrap()
                    .get_or_insert_with(HashMap::new)
                    .insert(self_obj as usize, r);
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
        "window" => {
            if is_ns_event(self_obj) {
                unsafe { (*(self_obj as *const NsEventObj)).window }
            } else {
                VIEW_TO_WINDOW
                    .lock()
                    .unwrap()
                    .as_ref()
                    .and_then(|m| m.get(&(self_obj as usize)).copied())
                    .map(|p| p as *mut c_void)
                    .unwrap_or(core::ptr::null_mut())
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
            let vis = WINDOW_VISIBLE
                .lock()
                .unwrap()
                .as_ref()
                .and_then(|m| m.get(&(self_obj as usize)).copied())
                .unwrap_or(false);
            (if vis { 1usize } else { 0usize }) as *mut c_void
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
        "makeFirstResponder:" => {
            if WINDOW_IDS
                .lock()
                .unwrap()
                .as_ref()
                .is_some_and(|m| m.contains_key(&(self_obj as usize)))
            {
                set_key_window(self_obj as usize);
            }
            1usize as *mut c_void
        }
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
        "name" => {
            if is_ns_notification(self_obj) {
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
        "terminate:" => {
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
        "isEqual:" => {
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
            core::ptr::null_mut()
        }
        "view" => OPENGL_CONTEXTS
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(self_obj as usize)).map(|st| st.view_obj))
            .unwrap_or(0) as *mut c_void,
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
                return core::ptr::null_mut();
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
        "addSubview:" => {
            add_subview_impl(self_obj as usize, a1 as usize, None);
            core::ptr::null_mut()
        }
        "addSubview:positioned:relativeTo:" => {
            add_subview_impl(self_obj as usize, a1 as usize, Some((a2 as isize, a3)));
            core::ptr::null_mut()
        }
        "removeFromSuperview" => {
            remove_from_superview_impl(self_obj as usize);
            core::ptr::null_mut()
        }
        "superview" => VIEW_TO_SUPER
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|m| m.get(&(self_obj as usize)).copied())
            .unwrap_or(0) as *mut c_void,
        "subviews" => {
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
        "self" | "autorelease" | "copy" => self_obj,
        _ => core::ptr::null_mut(),
    }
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
    if std::env::var("MACRUN_TRACE_OBJC").is_ok() {
        eprintln!("[macrun-objc-stret] {sname}");
    }
    if !sret.is_null() {
        match sname {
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
            "frame" | "visibleFrame" | "bounds" => {
                if sname == "frame" {
                    sync_window_origin_from_x11(self_obj as usize);
                }
                let stored = {
                    let guard = WINDOW_FRAMES.lock().unwrap();
                    let map = guard.as_ref();
                    let self_frame = map.and_then(|m| m.get(&(self_obj as usize)).copied());
                    self_frame.or_else(|| {
                        if sname == "bounds" {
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
                    if sname == "bounds" {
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
    let guard = CLASSES.lock().unwrap();
    guard
        .as_ref()
        .and_then(|m| m.get(s.as_ref()).copied())
        .map(|p| p as *const c_void)
        .unwrap_or(core::ptr::null())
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

pub extern "C" fn objc_opt_new(_cls: *const c_void) -> *mut c_void {
    core::ptr::null_mut()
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
        name: cls_name,
    }));
    let cls = Box::into_raw(Box::new(ObjcClass {
        isa: meta,
        superclass: resolved_super,
        cache: (&raw const OBJC_EMPTY_CACHE) as *const c_void,
        vtable: OBJC_CLASS_MAGIC as *const c_void,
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
    reg!("__Block_object_assign", block_noop);
    reg!("__Block_object_dispose", block_noop);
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
    reg!("_NSClassFromString", ns_class_from_string);
    reg!("_NSSelectorFromString", ns_selector_from_string);
    reg!("_NSHomeDirectory", ns_home_directory);
    reg!("_NSUserName", ns_user_name);
    reg!("_NSLog", ns_log);
    reg!("_NSPointInRect", ns_point_in_rect);
    reg!("_NSMouseInRect", ns_mouse_in_rect);
    reg!("_NSInsetRect", ns_inset_rect);
    reg!("_NSOffsetRect", ns_offset_rect);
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
        let ev0 = objc_msg_send_builtin(app, sel, usize::MAX as *mut c_void, 0, 0, 1, zero_rect);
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
}
