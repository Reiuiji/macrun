use super::*;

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
    OBJC_CLASS_NSOPENGLVIEW,
    OBJC_META_NSOPENGLVIEW,
    c"NSOpenGLView",
    OBJC_CLASS_NSVIEW,
    OBJC_META_NSVIEW
);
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
define_objc_class!(OBJC_CLASS_NSSTATUSITEM, OBJC_META_NSSTATUSITEM, c"NSStatusItem");
define_objc_class!(
    OBJC_CLASS_NSSTATUSBARBUTTON,
    OBJC_META_NSSTATUSBARBUTTON,
    c"NSStatusBarButton",
    OBJC_CLASS_NSBUTTON,
    OBJC_META_NSBUTTON
);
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


pub(super) static NSAPP_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSAPPLICATION,
};
pub(super) static NSSCREEN_MAIN_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSSCREEN,
};
pub(super) static NSCURSOR_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSCURSOR,
};
pub(super) static NSFONTMANAGER_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSFONTMANAGER,
};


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
#[unsafe(no_mangle)]
pub static NS_CONCRETE_MALLOC_BLOCK: [usize; 8] = [0; 8];

#[inline]
pub(crate) fn is_objc_block(obj: *const c_void) -> bool {
    let addr = obj as usize;
    if !is_valid_ptr(addr) {
        return false;
    }
    let isa = unsafe { *(obj as *const usize) };
    isa == (&raw const NS_CONCRETE_STACK_BLOCK) as usize
        || isa == (&raw const NS_CONCRETE_GLOBAL_BLOCK) as usize
        || isa == (&raw const NS_CONCRETE_MALLOC_BLOCK) as usize
}

#[repr(C)]
pub(super) struct SingletonInstance {
    pub(super) isa: *const ObjcClass,
}
unsafe impl Sync for SingletonInstance {}

pub(super) static NSPROCESSINFO_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSPROCESSINFO,
};
pub(super) static NSBUNDLE_MAIN_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSBUNDLE,
};
pub(super) static NSNOTIFICATIONCENTER_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSNOTIFICATIONCENTER,
};
pub(super) static NSUSERDEFAULTS_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSUSERDEFAULTS,
};
pub(super) static NSFILEMANAGER_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSFILEMANAGER,
};
pub(super) static NSTHREAD_MAIN_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSTHREAD,
};
pub(super) static NSWORKSPACE_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSWORKSPACE,
};
pub(super) static NSRUNNINGAPP_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSRUNNINGAPPLICATION,
};
pub(super) static NSSTATUSBAR_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSSTATUSBAR,
};
pub(super) static NSPASTEBOARD_DRAG_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSPASTEBOARD,
};
pub(super) static NSPASTEBOARD_GENERAL_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSPASTEBOARD,
};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct NsOperatingSystemVersion {
    pub major: i64,
    pub minor: i64,
    pub patch: i64,
}
