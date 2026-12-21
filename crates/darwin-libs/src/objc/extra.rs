//! Extended `libobjc.A.dylib`, AppKit, Foundation, and Apple framework ABI shims and class stubs.

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int, c_void};

use crate::cf::{cf_array_create, cf_retain, create_cf_string_from_str, read_cf_string};
use crate::dispatch::block_copy;
use crate::objc::{
    DYNAMIC_METHODS, NsPoint, NsRange, NsRect, NsSize, OBJC_CLASS_MAGIC, OBJC_CLASS_NSARRAY,
    OBJC_CLASS_NSDICTIONARY, OBJC_CLASS_NSOBJECT, OBJC_CLASS_NSVIEW, OBJC_EMPTY_CACHE,
    OBJC_META_CALAYER, OBJC_META_NSCURSOR, OBJC_META_NSTEXTVIEW, OBJC_META_NSTRACKINGAREA,
    OBJC_META_NSVALUE, OBJC_META_NSVIEW, OBJC_METACLASS_NSOBJECT, ObjcClass, objc_autorelease,
    objc_msg_send, objc_msg_send_stret, objc_retain,
};

/// Objective-C exception type descriptor (`_OBJC_EHTYPE_id`).
#[repr(C)]
pub struct ObjcEhType {
    pub vtable: usize,
    pub name: *const c_char,
    pub cls: *const c_void,
}

unsafe impl Sync for ObjcEhType {}
unsafe impl Send for ObjcEhType {}

pub static OBJC_EHTYPE_ID: ObjcEhType = ObjcEhType {
    vtable: 0,
    name: c"id".as_ptr(),
    cls: core::ptr::null(),
};

pub static OBJC_EHTYPE_NSEXCEPTION: ObjcEhType = ObjcEhType {
    vtable: 0,
    name: c"NSException".as_ptr(),
    cls: (&raw const OBJC_CLASS_NSEXCEPTION) as *const c_void,
};

/// Minimal Objective-C singleton object layout with an `isa` pointer.
#[repr(C)]
pub struct ExtraSingleton {
    pub isa: *const ObjcClass,
}

unsafe impl Sync for ExtraSingleton {}
unsafe impl Send for ExtraSingleton {}

/// Pointer cell holding a constant Objective-C singleton reference (e.g., `UTType * const`).
#[repr(transparent)]
pub struct ExtraSingletonPtr(pub *const ExtraSingleton);

unsafe impl Sync for ExtraSingletonPtr {}
unsafe impl Send for ExtraSingletonPtr {}

pub static NS_ARRAY0_STRUCT: ExtraSingleton = ExtraSingleton {
    isa: &raw const OBJC_CLASS_NSARRAY,
};

pub static NS_DICTIONARY0_STRUCT: ExtraSingleton = ExtraSingleton {
    isa: &raw const OBJC_CLASS_NSDICTIONARY,
};

pub static NS_ARRAY0_CELL: ExtraSingletonPtr = ExtraSingletonPtr(&raw const NS_ARRAY0_STRUCT);
pub static NS_DICTIONARY0_CELL: ExtraSingletonPtr =
    ExtraSingletonPtr(&raw const NS_DICTIONARY0_STRUCT);

static UTTYPE_INTERNET_LOCATION_OBJ: ExtraSingleton = ExtraSingleton {
    isa: &raw const OBJC_CLASS_UTTYPE,
};

static UTTYPE_INTERNET_SHORTCUT_OBJ: ExtraSingleton = ExtraSingleton {
    isa: &raw const OBJC_CLASS_UTTYPE,
};

pub static UTTYPE_INTERNET_LOCATION_CELL: ExtraSingletonPtr =
    ExtraSingletonPtr(&raw const UTTYPE_INTERNET_LOCATION_OBJ);

pub static UTTYPE_INTERNET_SHORTCUT_CELL: ExtraSingletonPtr =
    ExtraSingletonPtr(&raw const UTTYPE_INTERNET_SHORTCUT_OBJ);

macro_rules! define_uttype_singletons {
    ($(($obj:ident, $cell:ident)),* $(,)?) => {
        $(
            static $obj: ExtraSingleton = ExtraSingleton {
                isa: &raw const OBJC_CLASS_UTTYPE,
            };
            pub static $cell: ExtraSingletonPtr = ExtraSingletonPtr(&raw const $obj);
        )*
    };
}

define_uttype_singletons! {
    (UTTYPE_APPLICATION_OBJ, UTTYPE_APPLICATION_CELL),
    (UTTYPE_AUDIO_OBJ, UTTYPE_AUDIO_CELL),
    (UTTYPE_AUDIOVISUAL_OBJ, UTTYPE_AUDIOVISUAL_CELL),
    (UTTYPE_BUNDLE_OBJ, UTTYPE_BUNDLE_CELL),
    (UTTYPE_FOLDER_OBJ, UTTYPE_FOLDER_CELL),
    (UTTYPE_GIF_OBJ, UTTYPE_GIF_CELL),
    (UTTYPE_IMAGE_OBJ, UTTYPE_IMAGE_CELL),
    (UTTYPE_JPEG_OBJ, UTTYPE_JPEG_CELL),
    (UTTYPE_JSON_OBJ, UTTYPE_JSON_CELL),
    (UTTYPE_MIDI_OBJ, UTTYPE_MIDI_CELL),
    (UTTYPE_MOVIE_OBJ, UTTYPE_MOVIE_CELL),
    (UTTYPE_PNG_OBJ, UTTYPE_PNG_CELL),
    (UTTYPE_TIFF_OBJ, UTTYPE_TIFF_CELL),
}

macro_rules! define_extra_objc_class {
    ($cls:ident, $meta:ident, $name:literal) => {
        define_extra_objc_class!(
            $cls,
            $meta,
            $name,
            OBJC_CLASS_NSOBJECT,
            OBJC_METACLASS_NSOBJECT
        );
    };
    ($cls:ident, $meta:ident, $name:literal, $super_cls:ident, $super_meta:ident) => {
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

macro_rules! for_each_extra_subclass {
    ($m:ident) => {
        $m! {
            (OBJC_CLASS_NSCONTROL, OBJC_META_NSCONTROL, "NSControl", c"NSControl", "_OBJC_CLASS_$_NSControl", "_OBJC_METACLASS_$_NSControl", OBJC_CLASS_NSVIEW, OBJC_META_NSVIEW),
            (OBJC_CLASS_NSBOX, OBJC_META_NSBOX, "NSBox", c"NSBox", "_OBJC_CLASS_$_NSBox", "_OBJC_METACLASS_$_NSBox", OBJC_CLASS_NSVIEW, OBJC_META_NSVIEW),
            (OBJC_CLASS_NSPROGRESSINDICATOR, OBJC_META_NSPROGRESSINDICATOR, "NSProgressIndicator", c"NSProgressIndicator", "_OBJC_CLASS_$_NSProgressIndicator", "_OBJC_METACLASS_$_NSProgressIndicator", OBJC_CLASS_NSVIEW, OBJC_META_NSVIEW),
            (OBJC_CLASS_NSSPLITVIEW, OBJC_META_NSSPLITVIEW, "NSSplitView", c"NSSplitView", "_OBJC_CLASS_$_NSSplitView", "_OBJC_METACLASS_$_NSSplitView", OBJC_CLASS_NSVIEW, OBJC_META_NSVIEW),
            (OBJC_CLASS_NSCOMBOBOX, OBJC_META_NSCOMBOBOX, "NSComboBox", c"NSComboBox", "_OBJC_CLASS_$_NSComboBox", "_OBJC_METACLASS_$_NSComboBox", OBJC_CLASS_NSCONTROL, OBJC_META_NSCONTROL),
            (OBJC_CLASS_NSSLIDER, OBJC_META_NSSLIDER, "NSSlider", c"NSSlider", "_OBJC_CLASS_$_NSSlider", "_OBJC_METACLASS_$_NSSlider", OBJC_CLASS_NSCONTROL, OBJC_META_NSCONTROL),
            (OBJC_CLASS_NSSCROLLER, OBJC_META_NSSCROLLER, "NSScroller", c"NSScroller", "_OBJC_CLASS_$_NSScroller", "_OBJC_METACLASS_$_NSScroller", OBJC_CLASS_NSCONTROL, OBJC_META_NSCONTROL),
            (OBJC_CLASS_NSNEXTSTEPFRAME, OBJC_META_NSNEXTSTEPFRAME, "NSNextStepFrame", c"NSNextStepFrame", "_OBJC_CLASS_$_NSNextStepFrame", "_OBJC_METACLASS_$_NSNextStepFrame", OBJC_CLASS_NSVIEW, OBJC_META_NSVIEW),
            (OBJC_CLASS_NSTHEMEFRAME, OBJC_META_NSTHEMEFRAME, "NSThemeFrame", c"NSThemeFrame", "_OBJC_CLASS_$_NSThemeFrame", "_OBJC_METACLASS_$_NSThemeFrame", OBJC_CLASS_NSVIEW, OBJC_META_NSVIEW),
            (OBJC_CLASS_NSCELL, OBJC_META_NSCELL, "NSCell", c"NSCell", "_OBJC_CLASS_$_NSCell", "_OBJC_METACLASS_$_NSCell", OBJC_CLASS_NSOBJECT, OBJC_METACLASS_NSOBJECT),
            (OBJC_CLASS_NSACTIONCELL, OBJC_META_NSACTIONCELL, "NSActionCell", c"NSActionCell", "_OBJC_CLASS_$_NSActionCell", "_OBJC_METACLASS_$_NSActionCell", OBJC_CLASS_NSCELL, OBJC_META_NSCELL),
            (OBJC_CLASS_NSBUTTONCELL, OBJC_META_NSBUTTONCELL, "NSButtonCell", c"NSButtonCell", "_OBJC_CLASS_$_NSButtonCell", "_OBJC_METACLASS_$_NSButtonCell", OBJC_CLASS_NSACTIONCELL, OBJC_META_NSACTIONCELL),
            (OBJC_CLASS_NSSTEPPERCELL, OBJC_META_NSSTEPPERCELL, "NSStepperCell", c"NSStepperCell", "_OBJC_CLASS_$_NSStepperCell", "_OBJC_METACLASS_$_NSStepperCell", OBJC_CLASS_NSACTIONCELL, OBJC_META_NSACTIONCELL),
            (OBJC_CLASS_NSCONTROLLER, OBJC_META_NSCONTROLLER, "NSController", c"NSController", "_OBJC_CLASS_$_NSController", "_OBJC_METACLASS_$_NSController", OBJC_CLASS_NSOBJECT, OBJC_METACLASS_NSOBJECT),
            (OBJC_CLASS_NSOBJECTCONTROLLER, OBJC_META_NSOBJECTCONTROLLER, "NSObjectController", c"NSObjectController", "_OBJC_CLASS_$_NSObjectController", "_OBJC_METACLASS_$_NSObjectController", OBJC_CLASS_NSCONTROLLER, OBJC_META_NSCONTROLLER),
            (OBJC_CLASS_NSARRAYCONTROLLER, OBJC_META_NSARRAYCONTROLLER, "NSArrayController", c"NSArrayController", "_OBJC_CLASS_$_NSArrayController", "_OBJC_METACLASS_$_NSArrayController", OBJC_CLASS_NSOBJECTCONTROLLER, OBJC_META_NSOBJECTCONTROLLER),
            (OBJC_CLASS_NSTREEECONTROLLER, OBJC_META_NSTREEECONTROLLER, "NSTreeController", c"NSTreeController", "_OBJC_CLASS_$_NSTreeController", "_OBJC_METACLASS_$_NSTreeController", OBJC_CLASS_NSOBJECTCONTROLLER, OBJC_META_NSOBJECTCONTROLLER),
            (OBJC_CLASS_NSDICTIONARYCONTROLLER, OBJC_META_NSDICTIONARYCONTROLLER, "NSDictionaryController", c"NSDictionaryController", "_OBJC_CLASS_$_NSDictionaryController", "_OBJC_METACLASS_$_NSDictionaryController", OBJC_CLASS_NSARRAYCONTROLLER, OBJC_META_NSARRAYCONTROLLER),
            (OBJC_CLASS_NSUSERDEFAULTSCONTROLLER, OBJC_META_NSUSERDEFAULTSCONTROLLER, "NSUserDefaultsController", c"NSUserDefaultsController", "_OBJC_CLASS_$_NSUserDefaultsController", "_OBJC_METACLASS_$_NSUserDefaultsController", OBJC_CLASS_NSCONTROLLER, OBJC_META_NSCONTROLLER),
            (OBJC_CLASS_WKWEBVIEW, OBJC_META_WKWEBVIEW, "WKWebView", c"WKWebView", "_OBJC_CLASS_$_WKWebView", "_OBJC_METACLASS_$_WKWebView", OBJC_CLASS_NSVIEW, OBJC_META_NSVIEW),
        }
    };
}

macro_rules! for_each_extra_class {
    ($m:ident) => {
        $m! {
            // AppKit (15)
            (OBJC_CLASS_NSACCESSIBILITYREMOTEUIELEMENT, OBJC_META_NSACCESSIBILITYREMOTEUIELEMENT, "NSAccessibilityRemoteUIElement", c"NSAccessibilityRemoteUIElement", "_OBJC_CLASS_$_NSAccessibilityRemoteUIElement"),
            (OBJC_CLASS_NSANIMATION, OBJC_META_NSANIMATION, "NSAnimation", c"NSAnimation", "_OBJC_CLASS_$_NSAnimation"),
            (OBJC_CLASS_NSANIMATIONCONTEXT, OBJC_META_NSANIMATIONCONTEXT, "NSAnimationContext", c"NSAnimationContext", "_OBJC_CLASS_$_NSAnimationContext"),
            (OBJC_CLASS_NSFONTDESCRIPTOR, OBJC_META_NSFONTDESCRIPTOR, "NSFontDescriptor", c"NSFontDescriptor", "_OBJC_CLASS_$_NSFontDescriptor"),
            (OBJC_CLASS_NSMUTABLEPARAGRAPHSTYLE, OBJC_META_NSMUTABLEPARAGRAPHSTYLE, "NSMutableParagraphStyle", c"NSMutableParagraphStyle", "_OBJC_CLASS_$_NSMutableParagraphStyle"),
            (OBJC_CLASS_NSPARAGRAPHSTYLE, OBJC_META_NSPARAGRAPHSTYLE, "NSParagraphStyle", c"NSParagraphStyle", "_OBJC_CLASS_$_NSParagraphStyle"),
            (OBJC_CLASS_NSPASTEBOARDITEM, OBJC_META_NSPASTEBOARDITEM, "NSPasteboardItem", c"NSPasteboardItem", "_OBJC_CLASS_$_NSPasteboardItem"),
            (OBJC_CLASS_NSSPEECHSYNTHESIZER, OBJC_META_NSSPEECHSYNTHESIZER, "NSSpeechSynthesizer", c"NSSpeechSynthesizer", "_OBJC_CLASS_$_NSSpeechSynthesizer"),
            (OBJC_CLASS_NSSPELLCHECKER, OBJC_META_NSSPELLCHECKER, "NSSpellChecker", c"NSSpellChecker", "_OBJC_CLASS_$_NSSpellChecker"),
            (OBJC_CLASS_NSTITLEBARACCESSORYVIEWCONTROLLER, OBJC_META_NSTITLEBARACCESSORYVIEWCONTROLLER, "NSTitlebarAccessoryViewController", c"NSTitlebarAccessoryViewController", "_OBJC_CLASS_$_NSTitlebarAccessoryViewController"),
            (OBJC_CLASS_NSTOOLBAR, OBJC_META_NSTOOLBAR, "NSToolbar", c"NSToolbar", "_OBJC_CLASS_$_NSToolbar"),
            (OBJC_CLASS_NSWORKSPACEOPENCONFIGURATION, OBJC_META_NSWORKSPACEOPENCONFIGURATION, "NSWorkspaceOpenConfiguration", c"NSWorkspaceOpenConfiguration", "_OBJC_CLASS_$_NSWorkspaceOpenConfiguration"),
            // CoreFoundation (4)
            (OBJC_CLASS_NSCALENDAR, OBJC_META_NSCALENDAR, "NSCalendar", c"NSCalendar", "_OBJC_CLASS_$_NSCalendar"),
            (OBJC_CLASS_NSCONSTANTDICTIONARY, OBJC_META_NSCONSTANTDICTIONARY, "NSConstantDictionary", c"NSConstantDictionary", "_OBJC_CLASS_$_NSConstantDictionary"),
            (OBJC_CLASS_NSMUTABLEDICTIONARY, OBJC_META_NSMUTABLEDICTIONARY, "NSMutableDictionary", c"NSMutableDictionary", "_OBJC_CLASS_$_NSMutableDictionary"),
            (OBJC_CLASS_NSSET, OBJC_META_NSSET, "NSSet", c"NSSet", "_OBJC_CLASS_$_NSSet"),
            // Foundation (14)
            (OBJC_CLASS_NSAPPLEEVENTDESCRIPTOR, OBJC_META_NSAPPLEEVENTDESCRIPTOR, "NSAppleEventDescriptor", c"NSAppleEventDescriptor", "_OBJC_CLASS_$_NSAppleEventDescriptor"),
            (OBJC_CLASS_NSASSERTIONHANDLER, OBJC_META_NSASSERTIONHANDLER, "NSAssertionHandler", c"NSAssertionHandler", "_OBJC_CLASS_$_NSAssertionHandler"),
            (OBJC_CLASS_NSCHARACTERSET, OBJC_META_NSCHARACTERSET, "NSCharacterSet", c"NSCharacterSet", "_OBJC_CLASS_$_NSCharacterSet"),
            (OBJC_CLASS_NSCONSTANTDOUBLENUMBER, OBJC_META_NSCONSTANTDOUBLENUMBER, "NSConstantDoubleNumber", c"NSConstantDoubleNumber", "_OBJC_CLASS_$_NSConstantDoubleNumber"),
            (OBJC_CLASS_NSDATEFORMATTER, OBJC_META_NSDATEFORMATTER, "NSDateFormatter", c"NSDateFormatter", "_OBJC_CLASS_$_NSDateFormatter"),
            (OBJC_CLASS_NSDISTRIBUTEDNOTIFICATIONCENTER, OBJC_META_NSDISTRIBUTEDNOTIFICATIONCENTER, "NSDistributedNotificationCenter", c"NSDistributedNotificationCenter", "_OBJC_CLASS_$_NSDistributedNotificationCenter"),
            (OBJC_CLASS_NSERROR, OBJC_META_NSERROR, "NSError", c"NSError", "_OBJC_CLASS_$_NSError"),
            (OBJC_CLASS_NSKEYEDARCHIVER, OBJC_META_NSKEYEDARCHIVER, "NSKeyedArchiver", c"NSKeyedArchiver", "_OBJC_CLASS_$_NSKeyedArchiver"),
            (OBJC_CLASS_NSKEYEDUNARCHIVER, OBJC_META_NSKEYEDUNARCHIVER, "NSKeyedUnarchiver", c"NSKeyedUnarchiver", "_OBJC_CLASS_$_NSKeyedUnarchiver"),
            (OBJC_CLASS_NSLAYOUTCONSTRAINT, OBJC_META_NSLAYOUTCONSTRAINT, "NSLayoutConstraint", c"NSLayoutConstraint", "_OBJC_CLASS_$_NSLayoutConstraint"),
            (OBJC_CLASS_NSMUTABLEATTRIBUTEDSTRING, OBJC_META_NSMUTABLEATTRIBUTEDSTRING, "NSMutableAttributedString", c"NSMutableAttributedString", "_OBJC_CLASS_$_NSMutableAttributedString"),
            (OBJC_CLASS_NSNUMBERFORMATTER, OBJC_META_NSNUMBERFORMATTER, "NSNumberFormatter", c"NSNumberFormatter", "_OBJC_CLASS_$_NSNumberFormatter"),
            (OBJC_CLASS_NSOPERATIONQUEUE, OBJC_META_NSOPERATIONQUEUE, "NSOperationQueue", c"NSOperationQueue", "_OBJC_CLASS_$_NSOperationQueue"),
            (OBJC_CLASS_NSPROPERTYLISTSERIALIZATION, OBJC_META_NSPROPERTYLISTSERIALIZATION, "NSPropertyListSerialization", c"NSPropertyListSerialization", "_OBJC_CLASS_$_NSPropertyListSerialization"),
            // AVFoundation (9)
            (OBJC_CLASS_AVCAPTUREDEVICE, OBJC_META_AVCAPTUREDEVICE, "AVCaptureDevice", c"AVCaptureDevice", "_OBJC_CLASS_$_AVCaptureDevice"),
            (OBJC_CLASS_AVCAPTUREDEVICEDISCOVERYSESSION, OBJC_META_AVCAPTUREDEVICEDISCOVERYSESSION, "AVCaptureDeviceDiscoverySession", c"AVCaptureDeviceDiscoverySession", "_OBJC_CLASS_$_AVCaptureDeviceDiscoverySession"),
            (OBJC_CLASS_AVCAPTUREDEVICEINPUT, OBJC_META_AVCAPTUREDEVICEINPUT, "AVCaptureDeviceInput", c"AVCaptureDeviceInput", "_OBJC_CLASS_$_AVCaptureDeviceInput"),
            (OBJC_CLASS_AVCAPTUREPHOTOOUTPUT, OBJC_META_AVCAPTUREPHOTOOUTPUT, "AVCapturePhotoOutput", c"AVCapturePhotoOutput", "_OBJC_CLASS_$_AVCapturePhotoOutput"),
            (OBJC_CLASS_AVCAPTUREPHOTOSETTINGS, OBJC_META_AVCAPTUREPHOTOSETTINGS, "AVCapturePhotoSettings", c"AVCapturePhotoSettings", "_OBJC_CLASS_$_AVCapturePhotoSettings"),
            (OBJC_CLASS_AVCAPTURESESSION, OBJC_META_AVCAPTURESESSION, "AVCaptureSession", c"AVCaptureSession", "_OBJC_CLASS_$_AVCaptureSession"),
            (OBJC_CLASS_AVCAPTURESTILLIMAGEOUTPUT, OBJC_META_AVCAPTURESTILLIMAGEOUTPUT, "AVCaptureStillImageOutput", c"AVCaptureStillImageOutput", "_OBJC_CLASS_$_AVCaptureStillImageOutput"),
            (OBJC_CLASS_AVCAPTUREVIDEODATAOUTPUT, OBJC_META_AVCAPTUREVIDEODATAOUTPUT, "AVCaptureVideoDataOutput", c"AVCaptureVideoDataOutput", "_OBJC_CLASS_$_AVCaptureVideoDataOutput"),
            (OBJC_CLASS_AVSAMPLEBUFFERDISPLAYLAYER, OBJC_META_AVSAMPLEBUFFERDISPLAYLAYER, "AVSampleBufferDisplayLayer", c"AVSampleBufferDisplayLayer", "_OBJC_CLASS_$_AVSampleBufferDisplayLayer"),
            // Vision (3)
            (OBJC_CLASS_VNDETECTBARCODESREQUEST, OBJC_META_VNDETECTBARCODESREQUEST, "VNDetectBarcodesRequest", c"VNDetectBarcodesRequest", "_OBJC_CLASS_$_VNDetectBarcodesRequest"),
            (OBJC_CLASS_VNDETECTFACELANDMARKSREQUEST, OBJC_META_VNDETECTFACELANDMARKSREQUEST, "VNDetectFaceLandmarksRequest", c"VNDetectFaceLandmarksRequest", "_OBJC_CLASS_$_VNDetectFaceLandmarksRequest"),
            (OBJC_CLASS_VNIMAGEREQUESTHANDLER, OBJC_META_VNIMAGEREQUESTHANDLER, "VNImageRequestHandler", c"VNImageRequestHandler", "_OBJC_CLASS_$_VNImageRequestHandler"),
            // MediaPlayer (3)
            (OBJC_CLASS_MPMEDIAITEMARTWORK, OBJC_META_MPMEDIAITEMARTWORK, "MPMediaItemArtwork", c"MPMediaItemArtwork", "_OBJC_CLASS_$_MPMediaItemArtwork"),
            (OBJC_CLASS_MPNOWPLAYINGINFOCENTER, OBJC_META_MPNOWPLAYINGINFOCENTER, "MPNowPlayingInfoCenter", c"MPNowPlayingInfoCenter", "_OBJC_CLASS_$_MPNowPlayingInfoCenter"),
            (OBJC_CLASS_MPREMOTECOMMANDCENTER, OBJC_META_MPREMOTECOMMANDCENTER, "MPRemoteCommandCenter", c"MPRemoteCommandCenter", "_OBJC_CLASS_$_MPRemoteCommandCenter"),
            // CoreBluetooth (3)
            (OBJC_CLASS_CBCENTRALMANAGER, OBJC_META_CBCENTRALMANAGER, "CBCentralManager", c"CBCentralManager", "_OBJC_CLASS_$_CBCentralManager"),
            (OBJC_CLASS_CBPERIPHERALMANAGER, OBJC_META_CBPERIPHERALMANAGER, "CBPeripheralManager", c"CBPeripheralManager", "_OBJC_CLASS_$_CBPeripheralManager"),
            (OBJC_CLASS_CBUUID, OBJC_META_CBUUID, "CBUUID", c"CBUUID", "_OBJC_CLASS_$_CBUUID"),
            // Metal (6)
            (OBJC_CLASS_MTLCOMMANDBUFFERDESCRIPTOR, OBJC_META_MTLCOMMANDBUFFERDESCRIPTOR, "MTLCommandBufferDescriptor", c"MTLCommandBufferDescriptor", "_OBJC_CLASS_$_MTLCommandBufferDescriptor"),
            (OBJC_CLASS_MTLFUNCTIONCONSTANTVALUES, OBJC_META_MTLFUNCTIONCONSTANTVALUES, "MTLFunctionConstantValues", c"MTLFunctionConstantValues", "_OBJC_CLASS_$_MTLFunctionConstantValues"),
            (OBJC_CLASS_MTLRENDERPIPELINECOLORATTACHMENTDESCRIPTOR, OBJC_META_MTLRENDERPIPELINECOLORATTACHMENTDESCRIPTOR, "MTLRenderPipelineColorAttachmentDescriptor", c"MTLRenderPipelineColorAttachmentDescriptor", "_OBJC_CLASS_$_MTLRenderPipelineColorAttachmentDescriptor"),
            (OBJC_CLASS_MTLSHAREDEVENTLISTENER, OBJC_META_MTLSHAREDEVENTLISTENER, "MTLSharedEventListener", c"MTLSharedEventListener", "_OBJC_CLASS_$_MTLSharedEventListener"),
            (OBJC_CLASS_MTLVERTEXATTRIBUTEDESCRIPTOR, OBJC_META_MTLVERTEXATTRIBUTEDESCRIPTOR, "MTLVertexAttributeDescriptor", c"MTLVertexAttributeDescriptor", "_OBJC_CLASS_$_MTLVertexAttributeDescriptor"),
            (OBJC_CLASS_MTLVERTEXBUFFERLAYOUTDESCRIPTOR, OBJC_META_MTLVERTEXBUFFERLAYOUTDESCRIPTOR, "MTLVertexBufferLayoutDescriptor", c"MTLVertexBufferLayoutDescriptor", "_OBJC_CLASS_$_MTLVertexBufferLayoutDescriptor"),
            // OpenDirectory (4)
            (OBJC_CLASS_ODNODE, OBJC_META_ODNODE, "ODNode", c"ODNode", "_OBJC_CLASS_$_ODNode"),
            (OBJC_CLASS_ODQUERY, OBJC_META_ODQUERY, "ODQuery", c"ODQuery", "_OBJC_CLASS_$_ODQuery"),
            (OBJC_CLASS_ODRECORD, OBJC_META_ODRECORD, "ODRecord", c"ODRecord", "_OBJC_CLASS_$_ODRecord"),
            (OBJC_CLASS_ODSESSION, OBJC_META_ODSESSION, "ODSession", c"ODSession", "_OBJC_CLASS_$_ODSession"),
            // CoreImage (2)
            (OBJC_CLASS_CIDETECTOR, OBJC_META_CIDETECTOR, "CIDetector", c"CIDetector", "_OBJC_CLASS_$_CIDetector"),
            (OBJC_CLASS_CIIMAGE, OBJC_META_CIIMAGE, "CIImage", c"CIImage", "_OBJC_CLASS_$_CIImage"),
            // IOBluetooth (7)
            (OBJC_CLASS_IOBLUETOOTHDEVICE, OBJC_META_IOBLUETOOTHDEVICE, "IOBluetoothDevice", c"IOBluetoothDevice", "_OBJC_CLASS_$_IOBluetoothDevice"),
            (OBJC_CLASS_IOBLUETOOTHDEVICEINQUIRY, OBJC_META_IOBLUETOOTHDEVICEINQUIRY, "IOBluetoothDeviceInquiry", c"IOBluetoothDeviceInquiry", "_OBJC_CLASS_$_IOBluetoothDeviceInquiry"),
            (OBJC_CLASS_IOBLUETOOTHHOSTCONTROLLER, OBJC_META_IOBLUETOOTHHOSTCONTROLLER, "IOBluetoothHostController", c"IOBluetoothHostController", "_OBJC_CLASS_$_IOBluetoothHostController"),
            (OBJC_CLASS_IOBLUETOOTHL2CAPCHANNEL, OBJC_META_IOBLUETOOTHL2CAPCHANNEL, "IOBluetoothL2CAPChannel", c"IOBluetoothL2CAPChannel", "_OBJC_CLASS_$_IOBluetoothL2CAPChannel"),
            (OBJC_CLASS_IOBLUETOOTHRFCOMMCHANNEL, OBJC_META_IOBLUETOOTHRFCOMMCHANNEL, "IOBluetoothRFCOMMChannel", c"IOBluetoothRFCOMMChannel", "_OBJC_CLASS_$_IOBluetoothRFCOMMChannel"),
            (OBJC_CLASS_IOBLUETOOTHSDPSERVICERECORD, OBJC_META_IOBLUETOOTHSDPSERVICERECORD, "IOBluetoothSDPServiceRecord", c"IOBluetoothSDPServiceRecord", "_OBJC_CLASS_$_IOBluetoothSDPServiceRecord"),
            (OBJC_CLASS_IOBLUETOOTHSDPUUID, OBJC_META_IOBLUETOOTHSDPUUID, "IOBluetoothSDPUUID", c"IOBluetoothSDPUUID", "_OBJC_CLASS_$_IOBluetoothSDPUUID"),
            // Remaining (6)
            (OBJC_CLASS_UTTYPE, OBJC_META_UTTYPE, "UTType", c"UTType", "_OBJC_CLASS_$_UTType"),
            (OBJC_CLASS_CLLOCATIONMANAGER, OBJC_META_CLLOCATIONMANAGER, "CLLocationManager", c"CLLocationManager", "_OBJC_CLASS_$_CLLocationManager"),
            (OBJC_CLASS_CWWIFICLIENT, OBJC_META_CWWIFICLIENT, "CWWiFiClient", c"CWWiFiClient", "_OBJC_CLASS_$_CWWiFiClient"),
            (OBJC_CLASS_GCCONTROLLER, OBJC_META_GCCONTROLLER, "GCController", c"GCController", "_OBJC_CLASS_$_GCController"),
            (OBJC_CLASS_LACONTEXT, OBJC_META_LACONTEXT, "LAContext", c"LAContext", "_OBJC_CLASS_$_LAContext"),
            (OBJC_CLASS_SFCERTIFICATEPANEL, OBJC_META_SFCERTIFICATEPANEL, "SFCertificatePanel", c"SFCertificatePanel", "_OBJC_CLASS_$_SFCertificatePanel"),
            // Additional AppKit classes
            (OBJC_CLASS_NSACCESSIBILITYELEMENT, OBJC_META_NSACCESSIBILITYELEMENT, "NSAccessibilityElement", c"NSAccessibilityElement", "_OBJC_CLASS_$_NSAccessibilityElement"),
            (OBJC_CLASS_NSBEZIERPATH, OBJC_META_NSBEZIERPATH, "NSBezierPath", c"NSBezierPath", "_OBJC_CLASS_$_NSBezierPath"),
            (OBJC_CLASS_NSCOLLECTIONVIEW, OBJC_META_NSCOLLECTIONVIEW, "NSCollectionView", c"NSCollectionView", "_OBJC_CLASS_$_NSCollectionView"),
            (OBJC_CLASS_NSCOLLECTIONVIEWFLOWLAYOUT, OBJC_META_NSCOLLECTIONVIEWFLOWLAYOUT, "NSCollectionViewFlowLayout", c"NSCollectionViewFlowLayout", "_OBJC_CLASS_$_NSCollectionViewFlowLayout"),
            (OBJC_CLASS_NSCOLLECTIONVIEWITEM, OBJC_META_NSCOLLECTIONVIEWITEM, "NSCollectionViewItem", c"NSCollectionViewItem", "_OBJC_CLASS_$_NSCollectionViewItem"),
            (OBJC_CLASS_NSCOLORWELL, OBJC_META_NSCOLORWELL, "NSColorWell", c"NSColorWell", "_OBJC_CLASS_$_NSColorWell"),
            (OBJC_CLASS_NSDOCUMENT, OBJC_META_NSDOCUMENT, "NSDocument", c"NSDocument", "_OBJC_CLASS_$_NSDocument"),
            (OBJC_CLASS_NSDOCUMENTCONTROLLER, OBJC_META_NSDOCUMENTCONTROLLER, "NSDocumentController", c"NSDocumentController", "_OBJC_CLASS_$_NSDocumentController"),
            (OBJC_CLASS_NSDRAGGINGIMAGECOMPONENT, OBJC_META_NSDRAGGINGIMAGECOMPONENT, "NSDraggingImageComponent", c"NSDraggingImageComponent", "_OBJC_CLASS_$_NSDraggingImageComponent"),
            (OBJC_CLASS_NSFILEPROMISEPROVIDER, OBJC_META_NSFILEPROMISEPROVIDER, "NSFilePromiseProvider", c"NSFilePromiseProvider", "_OBJC_CLASS_$_NSFilePromiseProvider"),
            (OBJC_CLASS_NSFILEPROMISERECEIVER, OBJC_META_NSFILEPROMISERECEIVER, "NSFilePromiseReceiver", c"NSFilePromiseReceiver", "_OBJC_CLASS_$_NSFilePromiseReceiver"),
            (OBJC_CLASS_NSGRADIENT, OBJC_META_NSGRADIENT, "NSGradient", c"NSGradient", "_OBJC_CLASS_$_NSGradient"),
            (OBJC_CLASS_NSGRIDVIEW, OBJC_META_NSGRIDVIEW, "NSGridView", c"NSGridView", "_OBJC_CLASS_$_NSGridView"),
            (OBJC_CLASS_NSIMAGESYMBOLCONFIGURATION, OBJC_META_NSIMAGESYMBOLCONFIGURATION, "NSImageSymbolConfiguration", c"NSImageSymbolConfiguration", "_OBJC_CLASS_$_NSImageSymbolConfiguration"),
            (OBJC_CLASS_NSIMAGEVIEW, OBJC_META_NSIMAGEVIEW, "NSImageView", c"NSImageView", "_OBJC_CLASS_$_NSImageView"),
            (OBJC_CLASS_NSNIB, OBJC_META_NSNIB, "NSNib", c"NSNib", "_OBJC_CLASS_$_NSNib"),
            (OBJC_CLASS_NSOUTLINEVIEW, OBJC_META_NSOUTLINEVIEW, "NSOutlineView", c"NSOutlineView", "_OBJC_CLASS_$_NSOutlineView"),
            (OBJC_CLASS_NSPATHCONTROL, OBJC_META_NSPATHCONTROL, "NSPathControl", c"NSPathControl", "_OBJC_CLASS_$_NSPathControl"),
            (OBJC_CLASS_NSPOPOVER, OBJC_META_NSPOPOVER, "NSPopover", c"NSPopover", "_OBJC_CLASS_$_NSPopover"),
            (OBJC_CLASS_NSRULERVIEW, OBJC_META_NSRULERVIEW, "NSRulerView", c"NSRulerView", "_OBJC_CLASS_$_NSRulerView"),
            (OBJC_CLASS_NSSCROLLVIEW, OBJC_META_NSSCROLLVIEW, "NSScrollView", c"NSScrollView", "_OBJC_CLASS_$_NSScrollView"),
            (OBJC_CLASS_NSSEARCHFIELD, OBJC_META_NSSEARCHFIELD, "NSSearchField", c"NSSearchField", "_OBJC_CLASS_$_NSSearchField"),
            (OBJC_CLASS_NSSHADOW, OBJC_META_NSSHADOW, "NSShadow", c"NSShadow", "_OBJC_CLASS_$_NSShadow"),
            (OBJC_CLASS_NSSLIDERCELL, OBJC_META_NSSLIDERCELL, "NSSliderCell", c"NSSliderCell", "_OBJC_CLASS_$_NSSliderCell"),
            (OBJC_CLASS_NSSTACKVIEW, OBJC_META_NSSTACKVIEW, "NSStackView", c"NSStackView", "_OBJC_CLASS_$_NSStackView"),
            (OBJC_CLASS_NSTABVIEW, OBJC_META_NSTABVIEW, "NSTabView", c"NSTabView", "_OBJC_CLASS_$_NSTabView"),
            (OBJC_CLASS_NSTABLECELLVIEW, OBJC_META_NSTABLECELLVIEW, "NSTableCellView", c"NSTableCellView", "_OBJC_CLASS_$_NSTableCellView"),
            (OBJC_CLASS_NSTABLEHEADERCELL, OBJC_META_NSTABLEHEADERCELL, "NSTableHeaderCell", c"NSTableHeaderCell", "_OBJC_CLASS_$_NSTableHeaderCell"),
            (OBJC_CLASS_NSTABLEHEADERVIEW, OBJC_META_NSTABLEHEADERVIEW, "NSTableHeaderView", c"NSTableHeaderView", "_OBJC_CLASS_$_NSTableHeaderView"),
            (OBJC_CLASS_NSTABLEROWVIEW, OBJC_META_NSTABLEROWVIEW, "NSTableRowView", c"NSTableRowView", "_OBJC_CLASS_$_NSTableRowView"),
            (OBJC_CLASS_NSTABLEVIEW, OBJC_META_NSTABLEVIEW, "NSTableView", c"NSTableView", "_OBJC_CLASS_$_NSTableView"),
            (OBJC_CLASS_NSTEXT, OBJC_META_NSTEXT, "NSText", c"NSText", "_OBJC_CLASS_$_NSText"),
            (OBJC_CLASS_NSTEXTFIELDCELL, OBJC_META_NSTEXTFIELDCELL, "NSTextFieldCell", c"NSTextFieldCell", "_OBJC_CLASS_$_NSTextFieldCell"),
            (OBJC_CLASS_NSTEXTTAB, OBJC_META_NSTEXTTAB, "NSTextTab", c"NSTextTab", "_OBJC_CLASS_$_NSTextTab"),
            (OBJC_CLASS_NSVIEWCONTROLLER, OBJC_META_NSVIEWCONTROLLER, "NSViewController", c"NSViewController", "_OBJC_CLASS_$_NSViewController"),
            (OBJC_CLASS_NSWINDOWCONTROLLER, OBJC_META_NSWINDOWCONTROLLER, "NSWindowController", c"NSWindowController", "_OBJC_CLASS_$_NSWindowController"),
            (OBJC_CLASS_NSVALUETRANSFORMER, OBJC_META_NSVALUETRANSFORMER, "NSValueTransformer", c"NSValueTransformer", "_OBJC_CLASS_$_NSValueTransformer"),
            // Additional Foundation classes
            (OBJC_CLASS_NSAFFINETRANSFORM, OBJC_META_NSAFFINETRANSFORM, "NSAffineTransform", c"NSAffineTransform", "_OBJC_CLASS_$_NSAffineTransform"),
            (OBJC_CLASS_NSAPPLESCRIPT, OBJC_META_NSAPPLESCRIPT, "NSAppleScript", c"NSAppleScript", "_OBJC_CLASS_$_NSAppleScript"),
            (OBJC_CLASS_NSBLOCKOPERATION, OBJC_META_NSBLOCKOPERATION, "NSBlockOperation", c"NSBlockOperation", "_OBJC_CLASS_$_NSBlockOperation"),
            (OBJC_CLASS_NSBYTECOUNTFORMATTER, OBJC_META_NSBYTECOUNTFORMATTER, "NSByteCountFormatter", c"NSByteCountFormatter", "_OBJC_CLASS_$_NSByteCountFormatter"),
            (OBJC_CLASS_NSCODER, OBJC_META_NSCODER, "NSCoder", c"NSCoder", "_OBJC_CLASS_$_NSCoder"),
            (OBJC_CLASS_NSCONSTANTFLOATNUMBER, OBJC_META_NSCONSTANTFLOATNUMBER, "NSConstantFloatNumber", c"NSConstantFloatNumber", "_OBJC_CLASS_$_NSConstantFloatNumber"),
            (OBJC_CLASS_NSDECIMALNUMBER, OBJC_META_NSDECIMALNUMBER, "NSDecimalNumber", c"NSDecimalNumber", "_OBJC_CLASS_$_NSDecimalNumber"),
            (OBJC_CLASS_NSDECIMALNUMBERHANDLER, OBJC_META_NSDECIMALNUMBERHANDLER, "NSDecimalNumberHandler", c"NSDecimalNumberHandler", "_OBJC_CLASS_$_NSDecimalNumberHandler"),
            (OBJC_CLASS_NSDELETECOMMAND, OBJC_META_NSDELETECOMMAND, "NSDeleteCommand", c"NSDeleteCommand", "_OBJC_CLASS_$_NSDeleteCommand"),
            (OBJC_CLASS_NSFILEHANDLE, OBJC_META_NSFILEHANDLE, "NSFileHandle", c"NSFileHandle", "_OBJC_CLASS_$_NSFileHandle"),
            (OBJC_CLASS_NSHTTPCOOKIESTORAGE, OBJC_META_NSHTTPCOOKIESTORAGE, "NSHTTPCookieStorage", c"NSHTTPCookieStorage", "_OBJC_CLASS_$_NSHTTPCookieStorage"),
            (OBJC_CLASS_NSHTTPURLRESPONSE, OBJC_META_NSHTTPURLRESPONSE, "NSHTTPURLResponse", c"NSHTTPURLResponse", "_OBJC_CLASS_$_NSHTTPURLResponse"),
            (OBJC_CLASS_NSHASHTABLE, OBJC_META_NSHASHTABLE, "NSHashTable", c"NSHashTable", "_OBJC_CLASS_$_NSHashTable"),
            (OBJC_CLASS_NSINDEXPATH, OBJC_META_NSINDEXPATH, "NSIndexPath", c"NSIndexPath", "_OBJC_CLASS_$_NSIndexPath"),
            (OBJC_CLASS_NSINDEXSET, OBJC_META_NSINDEXSET, "NSIndexSet", c"NSIndexSet", "_OBJC_CLASS_$_NSIndexSet"),
            (OBJC_CLASS_NSJSONSERIALIZATION, OBJC_META_NSJSONSERIALIZATION, "NSJSONSerialization", c"NSJSONSerialization", "_OBJC_CLASS_$_NSJSONSerialization"),
            (OBJC_CLASS_NSLISTFORMATTER, OBJC_META_NSLISTFORMATTER, "NSListFormatter", c"NSListFormatter", "_OBJC_CLASS_$_NSListFormatter"),
            (OBJC_CLASS_NSLOCK, OBJC_META_NSLOCK, "NSLock", c"NSLock", "_OBJC_CLASS_$_NSLock"),
            (OBJC_CLASS_NSMAPTABLE, OBJC_META_NSMAPTABLE, "NSMapTable", c"NSMapTable", "_OBJC_CLASS_$_NSMapTable"),
            (OBJC_CLASS_NSMOVECOMMAND, OBJC_META_NSMOVECOMMAND, "NSMoveCommand", c"NSMoveCommand", "_OBJC_CLASS_$_NSMoveCommand"),
            (OBJC_CLASS_NSMUTABLECHARACTERSET, OBJC_META_NSMUTABLECHARACTERSET, "NSMutableCharacterSet", c"NSMutableCharacterSet", "_OBJC_CLASS_$_NSMutableCharacterSet"),
            (OBJC_CLASS_NSMUTABLEINDEXSET, OBJC_META_NSMUTABLEINDEXSET, "NSMutableIndexSet", c"NSMutableIndexSet", "_OBJC_CLASS_$_NSMutableIndexSet"),
            (OBJC_CLASS_NSMUTABLEURLREQUEST, OBJC_META_NSMUTABLEURLREQUEST, "NSMutableURLRequest", c"NSMutableURLRequest", "_OBJC_CLASS_$_NSMutableURLRequest"),
            (OBJC_CLASS_NSNETSERVICE, OBJC_META_NSNETSERVICE, "NSNetService", c"NSNetService", "_OBJC_CLASS_$_NSNetService"),
            (OBJC_CLASS_NSNETSERVICEBROWSER, OBJC_META_NSNETSERVICEBROWSER, "NSNetServiceBrowser", c"NSNetServiceBrowser", "_OBJC_CLASS_$_NSNetServiceBrowser"),
            (OBJC_CLASS_NSNOTIFICATIONQUEUE, OBJC_META_NSNOTIFICATIONQUEUE, "NSNotificationQueue", c"NSNotificationQueue", "_OBJC_CLASS_$_NSNotificationQueue"),
            (OBJC_CLASS_NSPIPE, OBJC_META_NSPIPE, "NSPipe", c"NSPipe", "_OBJC_CLASS_$_NSPipe"),
            (OBJC_CLASS_NSPOINTERARRAY, OBJC_META_NSPOINTERARRAY, "NSPointerArray", c"NSPointerArray", "_OBJC_CLASS_$_NSPointerArray"),
            (OBJC_CLASS_NSPREDICATE, OBJC_META_NSPREDICATE, "NSPredicate", c"NSPredicate", "_OBJC_CLASS_$_NSPredicate"),
            (OBJC_CLASS_NSPROPERTYSPECIFIER, OBJC_META_NSPROPERTYSPECIFIER, "NSPropertySpecifier", c"NSPropertySpecifier", "_OBJC_CLASS_$_NSPropertySpecifier"),
            (OBJC_CLASS_NSREGULAREXPRESSION, OBJC_META_NSREGULAREXPRESSION, "NSRegularExpression", c"NSRegularExpression", "_OBJC_CLASS_$_NSRegularExpression"),
            (OBJC_CLASS_NSSCANNER, OBJC_META_NSSCANNER, "NSScanner", c"NSScanner", "_OBJC_CLASS_$_NSScanner"),
            (OBJC_CLASS_NSSCRIPTCLASSDESCRIPTION, OBJC_META_NSSCRIPTCLASSDESCRIPTION, "NSScriptClassDescription", c"NSScriptClassDescription", "_OBJC_CLASS_$_NSScriptClassDescription"),
            (OBJC_CLASS_NSSCRIPTCOMMAND, OBJC_META_NSSCRIPTCOMMAND, "NSScriptCommand", c"NSScriptCommand", "_OBJC_CLASS_$_NSScriptCommand"),
            (OBJC_CLASS_NSSORTDESCRIPTOR, OBJC_META_NSSORTDESCRIPTOR, "NSSortDescriptor", c"NSSortDescriptor", "_OBJC_CLASS_$_NSSortDescriptor"),
            (OBJC_CLASS_NSTASK, OBJC_META_NSTASK, "NSTask", c"NSTask", "_OBJC_CLASS_$_NSTask"),
            (OBJC_CLASS_NSURLSESSION, OBJC_META_NSURLSESSION, "NSURLSession", c"NSURLSession", "_OBJC_CLASS_$_NSURLSession"),
            (OBJC_CLASS_NSURLSESSIONCONFIGURATION, OBJC_META_NSURLSESSIONCONFIGURATION, "NSURLSessionConfiguration", c"NSURLSessionConfiguration", "_OBJC_CLASS_$_NSURLSessionConfiguration"),
            (OBJC_CLASS_NSUNDOMANAGER, OBJC_META_NSUNDOMANAGER, "NSUndoManager", c"NSUndoManager", "_OBJC_CLASS_$_NSUndoManager"),
            (OBJC_CLASS_NSUNIQUEIDSPECIFIER, OBJC_META_NSUNIQUEIDSPECIFIER, "NSUniqueIDSpecifier", c"NSUniqueIDSpecifier", "_OBJC_CLASS_$_NSUniqueIDSpecifier"),
            (OBJC_CLASS_NSXMLDOCUMENT, OBJC_META_NSXMLDOCUMENT, "NSXMLDocument", c"NSXMLDocument", "_OBJC_CLASS_$_NSXMLDocument"),
            (OBJC_CLASS_NSXPCCONNECTION, OBJC_META_NSXPCCONNECTION, "NSXPCConnection", c"NSXPCConnection", "_OBJC_CLASS_$_NSXPCConnection"),
            (OBJC_CLASS_NSXPCINTERFACE, OBJC_META_NSXPCINTERFACE, "NSXPCInterface", c"NSXPCInterface", "_OBJC_CLASS_$_NSXPCInterface"),
            // Additional CoreFoundation classes
            (OBJC_CLASS_NSCACHE, OBJC_META_NSCACHE, "NSCache", c"NSCache", "_OBJC_CLASS_$_NSCache"),
            (OBJC_CLASS_NSEXCEPTION, OBJC_META_NSEXCEPTION, "NSException", c"NSException", "_OBJC_CLASS_$_NSException"),
            (OBJC_CLASS_NSINVOCATION, OBJC_META_NSINVOCATION, "NSInvocation", c"NSInvocation", "_OBJC_CLASS_$_NSInvocation"),
            (OBJC_CLASS_NSMUTABLEDATA, OBJC_META_NSMUTABLEDATA, "NSMutableData", c"NSMutableData", "_OBJC_CLASS_$_NSMutableData"),
            (OBJC_CLASS_NSMUTABLEORDEREDSET, OBJC_META_NSMUTABLEORDEREDSET, "NSMutableOrderedSet", c"NSMutableOrderedSet", "_OBJC_CLASS_$_NSMutableOrderedSet"),
            (OBJC_CLASS_NSORDEREDSET, OBJC_META_NSORDEREDSET, "NSOrderedSet", c"NSOrderedSet", "_OBJC_CLASS_$_NSOrderedSet"),
            (OBJC_CLASS_NSTIMER, OBJC_META_NSTIMER, "NSTimer", c"NSTimer", "_OBJC_CLASS_$_NSTimer"),
            // Additional AVFoundation classes
            (OBJC_CLASS_AVASSETIMAGEGENERATOR, OBJC_META_AVASSETIMAGEGENERATOR, "AVAssetImageGenerator", c"AVAssetImageGenerator", "_OBJC_CLASS_$_AVAssetImageGenerator"),
            (OBJC_CLASS_AVASSETREADER, OBJC_META_AVASSETREADER, "AVAssetReader", c"AVAssetReader", "_OBJC_CLASS_$_AVAssetReader"),
            (OBJC_CLASS_AVASSETREADERAUDIOMIXOUTPUT, OBJC_META_AVASSETREADERAUDIOMIXOUTPUT, "AVAssetReaderAudioMixOutput", c"AVAssetReaderAudioMixOutput", "_OBJC_CLASS_$_AVAssetReaderAudioMixOutput"),
            (OBJC_CLASS_AVASSETREADERTRACKOUTPUT, OBJC_META_AVASSETREADERTRACKOUTPUT, "AVAssetReaderTrackOutput", c"AVAssetReaderTrackOutput", "_OBJC_CLASS_$_AVAssetReaderTrackOutput"),
            (OBJC_CLASS_AVAUDIOCHANNELLAYOUT, OBJC_META_AVAUDIOCHANNELLAYOUT, "AVAudioChannelLayout", c"AVAudioChannelLayout", "_OBJC_CLASS_$_AVAudioChannelLayout"),
            (OBJC_CLASS_AVAUDIOFORMAT, OBJC_META_AVAUDIOFORMAT, "AVAudioFormat", c"AVAudioFormat", "_OBJC_CLASS_$_AVAudioFormat"),
            (OBJC_CLASS_AVAUDIOUNIT, OBJC_META_AVAUDIOUNIT, "AVAudioUnit", c"AVAudioUnit", "_OBJC_CLASS_$_AVAudioUnit"),
            (OBJC_CLASS_AVAUDIOUNITCOMPONENTMANAGER, OBJC_META_AVAUDIOUNITCOMPONENTMANAGER, "AVAudioUnitComponentManager", c"AVAudioUnitComponentManager", "_OBJC_CLASS_$_AVAudioUnitComponentManager"),
            (OBJC_CLASS_AVMETADATAITEM, OBJC_META_AVMETADATAITEM, "AVMetadataItem", c"AVMetadataItem", "_OBJC_CLASS_$_AVMetadataItem"),
            (OBJC_CLASS_AVURLASSET, OBJC_META_AVURLASSET, "AVURLAsset", c"AVURLAsset", "_OBJC_CLASS_$_AVURLAsset"),
            // Additional CoreImage classes
            (OBJC_CLASS_CICOLOR, OBJC_META_CICOLOR, "CIColor", c"CIColor", "_OBJC_CLASS_$_CIColor"),
            (OBJC_CLASS_CICOLORKERNEL, OBJC_META_CICOLORKERNEL, "CIColorKernel", c"CIColorKernel", "_OBJC_CLASS_$_CIColorKernel"),
            (OBJC_CLASS_CICONTEXT, OBJC_META_CICONTEXT, "CIContext", c"CIContext", "_OBJC_CLASS_$_CIContext"),
            (OBJC_CLASS_CIFILTER, OBJC_META_CIFILTER, "CIFilter", c"CIFilter", "_OBJC_CLASS_$_CIFilter"),
            (OBJC_CLASS_CIRENDERDESTINATION, OBJC_META_CIRENDERDESTINATION, "CIRenderDestination", c"CIRenderDestination", "_OBJC_CLASS_$_CIRenderDestination"),
            (OBJC_CLASS_CIVECTOR, OBJC_META_CIVECTOR, "CIVector", c"CIVector", "_OBJC_CLASS_$_CIVector"),
            // QuartzCore classes
            (OBJC_CLASS_CABASICANIMATION, OBJC_META_CABASICANIMATION, "CABasicAnimation", c"CABasicAnimation", "_OBJC_CLASS_$_CABasicAnimation"),
            (OBJC_CLASS_CAGRADIENTLAYER, OBJC_META_CAGRADIENTLAYER, "CAGradientLayer", c"CAGradientLayer", "_OBJC_CLASS_$_CAGradientLayer"),
            (OBJC_CLASS_CAMEDIATIMINGFUNCTION, OBJC_META_CAMEDIATIMINGFUNCTION, "CAMediaTimingFunction", c"CAMediaTimingFunction", "_OBJC_CLASS_$_CAMediaTimingFunction"),
            // WebKit classes
            (OBJC_CLASS_WKUSERCONTENTCONTROLLER, OBJC_META_WKUSERCONTENTCONTROLLER, "WKUserContentController", c"WKUserContentController", "_OBJC_CLASS_$_WKUserContentController"),
            (OBJC_CLASS_WKUSERSCRIPT, OBJC_META_WKUSERSCRIPT, "WKUserScript", c"WKUserScript", "_OBJC_CLASS_$_WKUserScript"),
            (OBJC_CLASS_WKWEBVIEWCONFIGURATION, OBJC_META_WKWEBVIEWCONFIGURATION, "WKWebViewConfiguration", c"WKWebViewConfiguration", "_OBJC_CLASS_$_WKWebViewConfiguration"),
            (OBJC_CLASS_WKWEBSITEDATASTORE, OBJC_META_WKWEBSITEDATASTORE, "WKWebsiteDataStore", c"WKWebsiteDataStore", "_OBJC_CLASS_$_WKWebsiteDataStore"),
            (OBJC_CLASS_WKPREFERENCES, OBJC_META_WKPREFERENCES, "WKPreferences", c"WKPreferences", "_OBJC_CLASS_$_WKPreferences"),
            (OBJC_CLASS_WKWEBPAGEPREFERENCES, OBJC_META_WKWEBPAGEPREFERENCES, "WKWebpagePreferences", c"WKWebpagePreferences", "_OBJC_CLASS_$_WKWebpagePreferences"),
            (OBJC_CLASS_WKURLSCHEMETASK, OBJC_META_WKURLSCHEMETASK, "WKURLSchemeTask", c"WKURLSchemeTask", "_OBJC_CLASS_$_WKURLSchemeTask"),
            (OBJC_CLASS_WKSCRIPTMESSAGE, OBJC_META_WKSCRIPTMESSAGE, "WKScriptMessage", c"WKScriptMessage", "_OBJC_CLASS_$_WKScriptMessage"),
            (OBJC_CLASS_WKNAVIGATIONACTION, OBJC_META_WKNAVIGATIONACTION, "WKNavigationAction", c"WKNavigationAction", "_OBJC_CLASS_$_WKNavigationAction"),
            (OBJC_CLASS_WKNAVIGATIONRESPONSE, OBJC_META_WKNAVIGATIONRESPONSE, "WKNavigationResponse", c"WKNavigationResponse", "_OBJC_CLASS_$_WKNavigationResponse"),
            (OBJC_CLASS_WKFRAMEINFO, OBJC_META_WKFRAMEINFO, "WKFrameInfo", c"WKFrameInfo", "_OBJC_CLASS_$_WKFrameInfo"),
            (OBJC_CLASS_WKNAVIGATION, OBJC_META_WKNAVIGATION, "WKNavigation", c"WKNavigation", "_OBJC_CLASS_$_WKNavigation"),
            (OBJC_CLASS_WKSECURITYORIGIN, OBJC_META_WKSECURITYORIGIN, "WKSecurityOrigin", c"WKSecurityOrigin", "_OBJC_CLASS_$_WKSecurityOrigin"),
            (OBJC_CLASS_WKHTTPCOOKIESTORE, OBJC_META_WKHTTPCOOKIESTORE, "WKHTTPCookieStore", c"WKHTTPCookieStore", "_OBJC_CLASS_$_WKHTTPCookieStore"),
            (OBJC_CLASS_WEBPREFERENCES, OBJC_META_WEBPREFERENCES, "WebPreferences", c"WebPreferences", "_OBJC_CLASS_$_WebPreferences"),
            (OBJC_CLASS_WEBVIEW, OBJC_META_WEBVIEW, "WebView", c"WebView", "_OBJC_CLASS_$_WebView"),
            // MetalKit, OSLog, CoreAudioKit classes
            (OBJC_CLASS_MTKTEXTURELOADER, OBJC_META_MTKTEXTURELOADER, "MTKTextureLoader", c"MTKTextureLoader", "_OBJC_CLASS_$_MTKTextureLoader"),
            (OBJC_CLASS_OSLOGENTRYLOG, OBJC_META_OSLOGENTRYLOG, "OSLogEntryLog", c"OSLogEntryLog", "_OBJC_CLASS_$_OSLogEntryLog"),
            (OBJC_CLASS_OSLOGSTORE, OBJC_META_OSLOGSTORE, "OSLogStore", c"OSLogStore", "_OBJC_CLASS_$_OSLogStore"),
            (OBJC_CLASS_AUGENERICVIEW, OBJC_META_AUGENERICVIEW, "AUGenericView", c"AUGenericView", "_OBJC_CLASS_$_AUGenericView"),
            // Golden Gate & Modern macOS Framework classes (UserNotifications, CoreWLAN, PDFKit, StoreKit, AuthenticationServices, ScreenCaptureKit, CoreML, CoreLocation)
            (OBJC_CLASS_UNUSERNOTIFICATIONCENTER, OBJC_META_UNUSERNOTIFICATIONCENTER, "UNUserNotificationCenter", c"UNUserNotificationCenter", "_OBJC_CLASS_$_UNUserNotificationCenter"),
            (OBJC_CLASS_UNMUTABLENOTIFICATIONCONTENT, OBJC_META_UNMUTABLENOTIFICATIONCONTENT, "UNMutableNotificationContent", c"UNMutableNotificationContent", "_OBJC_CLASS_$_UNMutableNotificationContent"),
            (OBJC_CLASS_UNNOTIFICATIONREQUEST, OBJC_META_UNNOTIFICATIONREQUEST, "UNNotificationRequest", c"UNNotificationRequest", "_OBJC_CLASS_$_UNNotificationRequest"),
            (OBJC_CLASS_UNTIMEINTERVALNOTIFICATIONTRIGGER, OBJC_META_UNTIMEINTERVALNOTIFICATIONTRIGGER, "UNTimeIntervalNotificationTrigger", c"UNTimeIntervalNotificationTrigger", "_OBJC_CLASS_$_UNTimeIntervalNotificationTrigger"),
            (OBJC_CLASS_CWINTERFACE, OBJC_META_CWINTERFACE, "CWInterface", c"CWInterface", "_OBJC_CLASS_$_CWInterface"),
            (OBJC_CLASS_PDFDOCUMENT, OBJC_META_PDFDOCUMENT, "PDFDocument", c"PDFDocument", "_OBJC_CLASS_$_PDFDocument"),
            (OBJC_CLASS_PDFPAGE, OBJC_META_PDFPAGE, "PDFPage", c"PDFPage", "_OBJC_CLASS_$_PDFPage"),
            (OBJC_CLASS_PDFVIEW, OBJC_META_PDFVIEW, "PDFView", c"PDFView", "_OBJC_CLASS_$_PDFView"),
            (OBJC_CLASS_SKPAYMENTQUEUE, OBJC_META_SKPAYMENTQUEUE, "SKPaymentQueue", c"SKPaymentQueue", "_OBJC_CLASS_$_SKPaymentQueue"),
            (OBJC_CLASS_SKPRODUCTSREQUEST, OBJC_META_SKPRODUCTSREQUEST, "SKProductsRequest", c"SKProductsRequest", "_OBJC_CLASS_$_SKProductsRequest"),
            (OBJC_CLASS_SKPRODUCT, OBJC_META_SKPRODUCT, "SKProduct", c"SKProduct", "_OBJC_CLASS_$_SKProduct"),
            (OBJC_CLASS_SKRECEIPTREFRESHREQUEST, OBJC_META_SKRECEIPTREFRESHREQUEST, "SKReceiptRefreshRequest", c"SKReceiptRefreshRequest", "_OBJC_CLASS_$_SKReceiptRefreshRequest"),
            (OBJC_CLASS_ASWEBAUTHENTICATIONSESSION, OBJC_META_ASWEBAUTHENTICATIONSESSION, "ASWebAuthenticationSession", c"ASWebAuthenticationSession", "_OBJC_CLASS_$_ASWebAuthenticationSession"),
            (OBJC_CLASS_ASAUTHORIZATIONCONTROLLER, OBJC_META_ASAUTHORIZATIONCONTROLLER, "ASAuthorizationController", c"ASAuthorizationController", "_OBJC_CLASS_$_ASAuthorizationController"),
            (OBJC_CLASS_SCSHAREABLECONTENT, OBJC_META_SCSHAREABLECONTENT, "SCShareableContent", c"SCShareableContent", "_OBJC_CLASS_$_SCShareableContent"),
            (OBJC_CLASS_SCSTREAM, OBJC_META_SCSTREAM, "SCStream", c"SCStream", "_OBJC_CLASS_$_SCStream"),
            (OBJC_CLASS_SCSTREAMCONFIGURATION, OBJC_META_SCSTREAMCONFIGURATION, "SCStreamConfiguration", c"SCStreamConfiguration", "_OBJC_CLASS_$_SCStreamConfiguration"),
            (OBJC_CLASS_SCCONTENTFILTER, OBJC_META_SCCONTENTFILTER, "SCContentFilter", c"SCContentFilter", "_OBJC_CLASS_$_SCContentFilter"),
            (OBJC_CLASS_MLMODEL, OBJC_META_MLMODEL, "MLModel", c"MLModel", "_OBJC_CLASS_$_MLModel"),
            (OBJC_CLASS_CLLOCATION, OBJC_META_CLLOCATION, "CLLocation", c"CLLocation", "_OBJC_CLASS_$_CLLocation"),
            // SwiftUI & Combine base classes
            (OBJC_CLASS_NSHOSTINGVIEW, OBJC_META_NSHOSTINGVIEW, "NSHostingView", c"NSHostingView", "_OBJC_CLASS_$_NSHostingView"),
            (OBJC_CLASS_NSHOSTINGCONTROLLER, OBJC_META_NSHOSTINGCONTROLLER, "NSHostingController", c"NSHostingController", "_OBJC_CLASS_$_NSHostingController"),
            (OBJC_CLASS_ANYCANCELLABLE, OBJC_META_ANYCANCELLABLE, "AnyCancellable", c"AnyCancellable", "_OBJC_CLASS_$_AnyCancellable"),
            (OBJC_CLASS_PASSTHROUGHSUBJECT, OBJC_META_PASSTHROUGHSUBJECT, "PassthroughSubject", c"PassthroughSubject", "_OBJC_CLASS_$_PassthroughSubject"),
            (OBJC_CLASS_CURRENTVALUESUBJECT, OBJC_META_CURRENTVALUESUBJECT, "CurrentValueSubject", c"CurrentValueSubject", "_OBJC_CLASS_$_CurrentValueSubject")
        }
    };
}

macro_rules! define_all_extra_classes {
    ($(($cls:ident, $meta:ident, $name_str:literal, $name_cstr:literal, $sym:literal)),* $(,)?) => {
        $(define_extra_objc_class!($cls, $meta, $name_cstr);)*
    };
}

macro_rules! define_all_extra_subclasses {
    ($(($cls:ident, $meta:ident, $name_str:literal, $name_cstr:literal, $sym:literal, $msym:literal, $super_cls:ident, $super_meta:ident)),* $(,)?) => {
        $(define_extra_objc_class!($cls, $meta, $name_cstr, $super_cls, $super_meta);)*
    };
}

for_each_extra_class!(define_all_extra_classes);
for_each_extra_subclass!(define_all_extra_subclasses);

/// Look up an extra built-in Objective-C class by name for `objc_lookUpClass` / `NSClassFromString`.
pub(crate) fn lookup_extra_class(name: &str) -> Option<*const c_void> {
    macro_rules! match_extra_subclass {
        ($(($cls:ident, $meta:ident, $name_str:literal, $name_cstr:literal, $sym:literal, $msym:literal, $super_cls:ident, $super_meta:ident)),* $(,)?) => {
            match name {
                $($name_str => Some((&raw const $cls) as *const c_void),)*
                _ => None,
            }
        };
    }
    if let Some(p) = for_each_extra_subclass!(match_extra_subclass) {
        return Some(p);
    }
    macro_rules! match_extra_class {
        ($(($cls:ident, $meta:ident, $name_str:literal, $name_cstr:literal, $sym:literal)),* $(,)?) => {
            match name {
                $($name_str => Some((&raw const $cls) as *const c_void),)*
                _ => None,
            }
        };
    }
    for_each_extra_class!(match_extra_class)
}

// --- libobjc.A.dylib runtime functions ---

/// Objective-C personality routine; returns `_URC_CONTINUE_UNWIND` (8).
pub extern "C" fn objc_personality_v0(
    _version: c_int,
    _actions: c_int,
    _exception_class: u64,
    _exception_object: *mut c_void,
    _context: *mut c_void,
) -> c_int {
    8
}

/// Begin an Objective-C `@catch` block and return the caught exception object.
pub extern "C" fn objc_begin_catch(exc: *mut c_void) -> *mut c_void {
    exc
}

/// End an Objective-C `@catch` block (no-op).
pub extern "C" fn objc_end_catch() {}

/// Return the C string name of a selector, or `"<null selector>"` if null.
pub extern "C" fn sel_get_name(sel: *const c_char) -> *const c_char {
    if sel.is_null() {
        c"<null selector>".as_ptr()
    } else {
        sel
    }
}

/// Return the class name C string with pointer bounds and magic validation.
pub extern "C" fn class_get_name(cls: *const ObjcClass) -> *const c_char {
    let addr = cls as usize;
    if addr < 0x10000 || addr >= 0x0000_7fff_ffff_ffff || (addr & 7) != 0 {
        return c"nil".as_ptr();
    }
    unsafe {
        if (*cls).vtable as usize != OBJC_CLASS_MAGIC {
            return c"MachOClass".as_ptr();
        }
        if (*cls).name.is_null() {
            c"NSObject".as_ptr()
        } else {
            (*cls).name
        }
    }
}

/// Return the instance size for a class, including dynamic ivars.
pub extern "C" fn class_get_instance_size(cls: *const c_void) -> usize {
    if cls.is_null() {
        0
    } else {
        crate::objc::macho_instance_size(cls)
    }
}

/// Look up a method implementation registered in `DYNAMIC_METHODS`, falling back to `objc_msgSend`.
pub extern "C" fn class_get_method_implementation(
    cls: *const c_void,
    sel: *const c_char,
) -> *const c_void {
    if !sel.is_null() {
        let sname = unsafe { CStr::from_ptr(sel) }.to_string_lossy();
        { let guard = DYNAMIC_METHODS.lock();
            { let map = &*guard;
                if let Some(&imp) = map.get(&(cls as usize, sname.into_owned())) {
                    return imp as *const c_void;
                }
            }
        }
    }
    objc_msg_send as *const () as *const c_void
}

/// Look up an Objective-C property descriptor (returns null).
pub extern "C" fn class_get_property(_cls: *const c_void, _name: *const c_char) -> *const c_void {
    core::ptr::null()
}

/// Exchange two Objective-C method implementations (`method_exchangeImplementations`).
pub extern "C" fn method_exchange_implementations(m1: *mut c_void, m2: *mut c_void) {
    if m1.is_null() || m2.is_null() {
        return;
    }
    let imp1 = crate::objc::objc_method_get_imp(m1);
    let imp2 = crate::objc::objc_method_get_imp(m2);
    crate::objc::objc_method_set_imp(m1, imp2);
    crate::objc::objc_method_set_imp(m2, imp1);
}

/// Retain and autorelease an Objective-C object.
pub extern "C" fn objc_retain_autorelease(obj: *mut c_void) -> *mut c_void {
    objc_autorelease(objc_retain(obj))
}

/// Copy/retain an Objective-C block onto the heap.
pub extern "C" fn objc_retain_block(blk: *mut c_void) -> *mut c_void {
    block_copy(blk)
}

/// Claim an autoreleased return value without retaining.
pub extern "C" fn objc_unsafe_claim_autoreleased_return_value(obj: *mut c_void) -> *mut c_void {
    obj
}

static WEAK_REFS: std::sync::LazyLock<
    std::sync::Mutex<HashMap<usize, Vec<usize>>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

/// Zero all `__weak` slots currently pointing to `obj_addr` (called on `dealloc`).
pub(crate) fn zero_weak_refs_for(obj_addr: usize) {
    if obj_addr == 0 {
        return;
    }
    let slots = WEAK_REFS.lock().unwrap().remove(&obj_addr);
    if let Some(slots) = slots {
        for slot in slots {
            if slot != 0 {
                let loc = slot as *mut *mut c_void;
                unsafe {
                    if (*loc) as usize == obj_addr {
                        *loc = core::ptr::null_mut();
                    }
                }
            }
        }
    }
}

/// Store a zeroing weak reference at `loc` and return `obj`.
pub extern "C" fn objc_store_weak(loc: *mut *mut c_void, obj: *mut c_void) -> *mut c_void {
    if !loc.is_null() {
        let prev = unsafe { *loc } as usize;
        let loc_addr = loc as usize;
        let mut map = WEAK_REFS.lock().unwrap();
        if prev != 0 {
            if let Some(v) = map.get_mut(&prev) {
                v.retain(|&s| s != loc_addr);
            }
        }
        unsafe { *loc = obj };
        if !obj.is_null() {
            let entry = map.entry(obj as usize).or_default();
            if !entry.contains(&loc_addr) {
                entry.push(loc_addr);
            }
        }
    }
    obj
}

/// Load and retain a weak reference from `loc`.
pub extern "C" fn objc_load_weak_retained(loc: *const *mut c_void) -> *mut c_void {
    if loc.is_null() {
        core::ptr::null_mut()
    } else {
        let obj = unsafe { *loc };
        if obj.is_null() {
            core::ptr::null_mut()
        } else {
            objc_retain(obj)
        }
    }
}

/// Clear a weak reference slot at `loc` and unregister it from the weak table.
pub extern "C" fn objc_destroy_weak(loc: *mut *mut c_void) {
    if !loc.is_null() {
        let prev = unsafe { *loc } as usize;
        let loc_addr = loc as usize;
        if prev != 0 {
            if let Some(v) = WEAK_REFS.lock().unwrap().get_mut(&prev) {
                v.retain(|&s| s != loc_addr);
            }
        }
        unsafe { *loc = core::ptr::null_mut() };
    }
}

/// Run C++ / ARC instance destruction (returns `obj`).
pub extern "C" fn objc_destruct_instance(obj: *mut c_void) -> *mut c_void {
    obj
}

/// Dispose of an Objective-C object instance (returns null).
pub extern "C" fn object_dispose(_obj: *mut c_void) -> *mut c_void {
    core::ptr::null_mut()
}

/// Copy a weak reference from `src` to `dst`.
pub extern "C" fn objc_copy_weak(dst: *mut *mut c_void, src: *const *mut c_void) {
    if !dst.is_null() {
        let val = if src.is_null() {
            core::ptr::null_mut()
        } else {
            unsafe { *src }
        };
        unsafe { *dst = val };
    }
}

/// Copy a struct property value (`objc_copyStruct`).
pub extern "C" fn objc_copy_struct(
    dest: *mut c_void,
    src: *const c_void,
    size: isize,
    _atomic: u8,
    _has_strong: u8,
) {
    if !dest.is_null() && !src.is_null() && size > 0 {
        unsafe {
            core::ptr::copy_nonoverlapping(src as *const u8, dest as *mut u8, size as usize);
        }
    }
}

/// `@synchronized` enter/exit (no-op returning `OBJC_SYNC_SUCCESS = 0`).
pub extern "C" fn objc_sync_noop(_obj: *mut c_void) -> c_int {
    0
}

/// Throw an Objective-C exception (logs diagnostic and aborts cleanly).
pub extern "C" fn objc_exception_throw(exc: *mut c_void) {
    eprintln!("[macrun-objc] uncaught Objective-C exception (0x{:x})", exc as usize);
    std::process::abort();
}

/// Rethrow current Objective-C exception.
pub extern "C" fn objc_exception_rethrow() {
    eprintln!("[macrun-objc] objc_exception_rethrow called");
    std::process::abort();
}

/// Objective-C runtime termination handler.
pub extern "C" fn objc_terminate() {
    eprintln!("[macrun-objc] objc_terminate called");
    std::process::abort();
}

/// Realize a Swift-defined ObjC class (`_objc_realizeClassFromSwift`).
pub extern "C" fn objc_realize_class_from_swift(
    cls: *mut c_void,
    _prev: *mut c_void,
) -> *mut c_void {
    cls
}

/// Root autorelease helper (`_objc_rootAutorelease`).
pub extern "C" fn objc_root_autorelease(obj: *mut c_void) -> *mut c_void {
    obj
}

/// Hook setters used by `libswiftCore.dylib` (`objc_setHook_*`).
pub extern "C" fn objc_set_hook_noop(_new_fn: *const c_void, out_old: *mut *const c_void) {
    if !out_old.is_null() {
        unsafe { *out_old = core::ptr::null() };
    }
}

/// Register a callback invoked with every loaded Mach-O image header (`objc_addLoadImageFunc`).
pub extern "C" fn objc_add_load_image_func(func: Option<extern "C" fn(*const c_void)>) {
    let Some(f) = func else {
        return;
    };
    let count = darwin_dyld::runtime::rt_dyld_image_count();
    for i in 0..count {
        let hdr = darwin_dyld::runtime::rt_dyld_get_image_header(i);
        if !hdr.is_null() {
            f(hdr);
        }
    }
}

/// Initialize an Objective-C object in caller-supplied memory (`objc_constructInstance`).
pub extern "C" fn objc_construct_instance(cls: *const c_void, bytes: *mut c_void) -> *mut c_void {
    if cls.is_null() || bytes.is_null() {
        return core::ptr::null_mut();
    }
    unsafe { *(bytes as *mut *const c_void) = cls };
    bytes
}

/// Move a weak reference from `src` to `dst` (`objc_moveWeak`).
pub extern "C" fn objc_move_weak(dst: *mut *mut c_void, src: *mut *mut c_void) {
    if !dst.is_null() {
        let val = if src.is_null() {
            core::ptr::null_mut()
        } else {
            let v = unsafe { *src };
            unsafe { *src = core::ptr::null_mut() };
            v
        };
        unsafe { *dst = val };
    }
}

/// Read a class pair (`objc_readClassPair`).
pub extern "C" fn objc_read_class_pair(cls: *mut c_void, _info: *const c_void) -> *mut c_void {
    cls
}

/// Look up an Objective-C protocol by name (`objc_getProtocol`).
pub extern "C" fn objc_get_protocol(name: *const c_char) -> *const c_void {
    crate::objc_runtime_ext::lookup_protocol(name)
}

/// Check class protocol conformance (`class_conformsToProtocol`).
pub extern "C" fn class_conforms_to_protocol(cls: *const c_void, proto: *const c_void) -> u8 {
    crate::objc_runtime_ext::class_conforms_to_protocol(cls, proto)
}

/// Check protocol conformance (`protocol_conformsToProtocol`).
pub extern "C" fn objc_conforms_to_protocol(p1: *const c_void, p2: *const c_void) -> u8 {
    crate::objc_runtime_ext::protocol_conforms_to_protocol(p1, p2)
}

/// Return protocol name (`protocol_getName`).
pub extern "C" fn protocol_get_name(proto: *const c_void) -> *const c_char {
    crate::objc_runtime_ext::get_protocol_name(proto)
}

/// Copy ivar list (`class_copyIvarList`).
pub extern "C" fn class_copy_ivar_list(
    _cls: *const c_void,
    out_count: *mut u32,
) -> *mut *const c_void {
    if !out_count.is_null() {
        unsafe { *out_count = 0 };
    }
    core::ptr::null_mut()
}

/// Allocate an instance of `cls` (`class_createInstance`).
pub extern "C" fn class_create_instance(cls: *mut c_void, extra_bytes: usize) -> *mut c_void {
    crate::objc::objc_alloc_extra(cls, extra_bytes)
}

/// Check if `cls` is a metaclass (`class_isMetaClass`).
pub extern "C" fn class_is_meta_class(_cls: *const c_void) -> u8 {
    0
}

/// Check if instances of `cls` respond to `sel` (`class_respondsToSelector`).
pub extern "C" fn class_responds_to_selector(cls: *const c_void, sel: *const c_void) -> u8 {
    if cls.is_null() || sel.is_null() {
        return 0;
    }
    u8::from(crate::objc::objc_opt_responds_to_selector(cls, sel) != 0)
}

/// Set a class's superclass (`class_setSuperclass`).
pub extern "C" fn class_set_superclass(
    cls: *mut c_void,
    new_super: *const c_void,
) -> *const c_void {
    if cls.is_null() {
        return core::ptr::null();
    }
    let super_slot = (cls as usize + core::mem::size_of::<usize>()) as *mut *const c_void;
    let prev = unsafe { *super_slot };
    unsafe { *super_slot = new_super };
    prev
}

/// Return the byte offset of an Objective-C ivar (`ivar_getOffset`).
pub extern "C" fn ivar_get_offset(ivar: *const c_void) -> isize {
    if ivar.is_null() {
        return 0;
    }
    let off_ptr = unsafe { *(ivar as *const *const i32) };
    if off_ptr.is_null() {
        0
    } else {
        unsafe { *off_ptr as isize }
    }
}

/// Set an object's `isa` class pointer (`object_setClass`).
pub extern "C" fn object_set_class(obj: *mut c_void, cls: *const c_void) -> *const c_void {
    if obj.is_null() {
        return core::ptr::null();
    }
    let isa_slot = obj as *mut *const c_void;
    let prev = unsafe { *isa_slot };
    unsafe { *isa_slot = cls };
    prev
}

// --- AppKit helper functions ---

/// System alert beep stub.
pub extern "C" fn ns_beep() {}

/// Fill a rectangle in the current graphics context.
pub extern "C" fn ns_rect_fill(rect: darwin_gui::coregraphics::CGRect) {
    let ctx = crate::objc::current_cg_context();
    if !ctx.is_null() {
        darwin_gui::coregraphics::cg_context_fill_rect(ctx, rect);
    }
}

/// Initialize the AppKit text kill ring (no-op).
pub extern "C" fn ns_initialize_kill_ring() {}

/// Append a string to the AppKit kill ring (no-op).
pub extern "C" fn ns_append_to_kill_ring(_s: *const c_void) {}

/// Prepend a string to the AppKit kill ring (no-op).
pub extern "C" fn ns_prepend_to_kill_ring(_s: *const c_void) {}

/// Start a new AppKit kill ring sequence (no-op).
pub extern "C" fn ns_new_kill_ring_sequence() {}

/// Mark the AppKit kill ring as yanked (no-op).
pub extern "C" fn ns_set_kill_ring_to_yanked_state() {}

/// Yank the top string from the AppKit kill ring (returns empty `NSString`).
pub extern "C" fn ns_yank_from_kill_ring() -> *mut c_void {
    create_cf_string_from_str("")
}

pub extern "C" fn ns_accessibility_post_notification(
    _element: *const c_void,
    _notification: *const c_void,
) {
}

pub extern "C" fn ns_accessibility_role_description(
    role: *const c_void,
    _subrole: *const c_void,
) -> *mut c_void {
    let role_str = read_cf_string(role).unwrap_or_default();
    let desc = match role_str.as_str() {
        "AXApplication" => "application",
        "AXButton" => "button",
        "AXCheckBox" => "check box",
        "AXColorWell" => "color well",
        "AXColumn" => "column",
        "AXComboBox" => "combo box",
        "AXGroup" => "group",
        "AXGrowArea" => "grow area",
        "AXImage" => "image",
        "AXIncrementor" => "stepper",
        "AXLink" => "link",
        "AXList" => "list",
        "AXMenu" => "menu",
        "AXMenuBar" => "menu bar",
        "AXMenuButton" => "menu button",
        "AXMenuItem" => "menu item",
        "AXOutline" => "outline",
        "AXPopUpButton" => "pop up button",
        "AXProgressIndicator" => "progress indicator",
        "AXRadioButton" => "radio button",
        "AXRow" => "row",
        "AXScrollBar" => "scroll bar",
        "AXSlider" => "slider",
        "AXSplitGroup" => "split group",
        "AXSplitter" => "splitter",
        "AXStaticText" => "text",
        "AXTable" => "table",
        "AXTextArea" => "text area",
        "AXTextField" => "text field",
        "AXToolbar" => "toolbar",
        "AXValueIndicator" => "value indicator",
        "AXWindow" => "window",
        other if !other.is_empty() => other.strip_prefix("AX").unwrap_or(other),
        _ => "element",
    };
    create_cf_string_from_str(desc)
}

pub extern "C" fn ns_accessibility_unignored_ancestor(
    element: *const c_void,
) -> *const c_void {
    element
}

pub extern "C" fn ns_accessibility_unignored_children(
    original_children: *const c_void,
) -> *mut c_void {
    if original_children.is_null() {
        return cf_array_create(
            core::ptr::null(),
            core::ptr::null(),
            0,
            core::ptr::null(),
        );
    }
    cf_retain(original_children as *mut c_void)
}

pub extern "C" fn ns_accessibility_unignored_children_for_only_child(
    original_child: *const c_void,
) -> *mut c_void {
    if original_child.is_null() {
        return cf_array_create(
            core::ptr::null(),
            core::ptr::null(),
            0,
            core::ptr::null(),
        );
    }
    let items = [original_child];
    cf_array_create(core::ptr::null(), items.as_ptr(), 1, core::ptr::null())
}

pub extern "C" fn ns_file_type_for_hfs_type_code(hfs_file_type_code: u32) -> *mut c_void {
    let bytes = hfs_file_type_code.to_be_bytes();
    if bytes.iter().all(|&b| (0x20..=0x7e).contains(&b)) {
        let s = format!(
            "'{}{}{}{}'",
            bytes[0] as char, bytes[1] as char, bytes[2] as char, bytes[3] as char
        );
        create_cf_string_from_str(&s)
    } else {
        create_cf_string_from_str("")
    }
}

pub extern "C" fn ns_intersection_range(range1: NsRange, range2: NsRange) -> NsRange {
    let end1 = range1.location.saturating_add(range1.length);
    let end2 = range2.location.saturating_add(range2.length);
    let start = range1.location.max(range2.location);
    let end = end1.min(end2);
    if end <= start {
        NsRange {
            location: 0,
            length: 0,
        }
    } else {
        NsRange {
            location: start,
            length: end - start,
        }
    }
}

pub extern "C" fn ns_union_range(range1: NsRange, range2: NsRange) -> NsRange {
    let start = range1.location.min(range2.location);
    let end = range1
        .location
        .saturating_add(range1.length)
        .max(range2.location.saturating_add(range2.length));
    NsRange {
        location: start,
        length: end.saturating_sub(start),
    }
}

fn parse_two_f64s(s: &str) -> (f64, f64) {
    let trimmed = s.trim().trim_matches(|c| c == '{' || c == '}' || c == ' ');
    let mut parts = trimmed.split(',');
    let a = parts.next().and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0);
    let b = parts.next().and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(0.0);
    (a, b)
}

pub extern "C" fn ns_point_from_string(s: *const c_void) -> NsPoint {
    let (x, y) = read_cf_string(s).map(|v| parse_two_f64s(&v)).unwrap_or((0.0, 0.0));
    NsPoint { x, y }
}

pub extern "C" fn ns_size_from_string(s: *const c_void) -> NsSize {
    let (width, height) = read_cf_string(s).map(|v| parse_two_f64s(&v)).unwrap_or((0.0, 0.0));
    NsSize { width, height }
}

pub extern "C" fn ns_rect_from_string(s: *const c_void) -> NsRect {
    let Some(raw) = read_cf_string(s) else {
        return NsRect {
            origin: NsPoint { x: 0.0, y: 0.0 },
            size: NsSize { width: 0.0, height: 0.0 },
        };
    };
    let nums: Vec<f64> = raw
        .split(|c: char| !c.is_ascii_digit() && c != '.' && c != '-' && c != '+' && c != 'e' && c != 'E')
        .filter(|tok| !tok.is_empty())
        .filter_map(|tok| tok.parse::<f64>().ok())
        .collect();
    if nums.len() >= 4 {
        NsRect {
            origin: NsPoint { x: nums[0], y: nums[1] },
            size: NsSize { width: nums[2], height: nums[3] },
        }
    } else {
        NsRect {
            origin: NsPoint { x: 0.0, y: 0.0 },
            size: NsSize { width: 0.0, height: 0.0 },
        }
    }
}

pub extern "C" fn ns_accessibility_post_notification_with_user_info(
    _element: *const c_void,
    _notification: *const c_void,
    _user_info: *const c_void,
) {
}

pub extern "C" fn ns_draw_three_part_image_noop() {}
pub extern "C" fn ns_set_focus_ring_style_noop(_placement: usize) {}

pub extern "C" fn objc_get_class_list(buffer: *mut *const c_void, buffer_count: c_int) -> c_int {
    let classes = crate::objc::all_registered_classes();
    if !buffer.is_null() && buffer_count > 0 {
        let n = classes.len().min(buffer_count as usize);
        for (i, &cls) in classes.iter().take(n).enumerate() {
            unsafe { *buffer.add(i) = cls };
        }
    }
    classes.len() as c_int
}

#[repr(C)]
pub struct ObjcSuper {
    receiver: *mut c_void,
    super_class: *const c_void,
}

pub extern "C" fn objc_msg_send_super2_stret(
    sret: *mut c_void,
    super_ptr: *const ObjcSuper,
    sel: *const c_char,
    a1: usize,
    a2: usize,
    a3: usize,
    stack_rect: darwin_gui::coregraphics::CGRect,
) -> *mut c_void {
    if super_ptr.is_null() {
        return sret;
    }
    let receiver = unsafe { (*super_ptr).receiver };
    objc_msg_send_stret(sret, receiver, sel, a1, a2, a3, stack_rect)
}

/// Register all 113 extra `libobjc.A.dylib`, AppKit, singleton, and class/metaclass symbols.
pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }

    // 1. libobjc.A.dylib
    reg!("_OBJC_EHTYPE_id", &raw const OBJC_EHTYPE_ID);
    reg!("_OBJC_EHTYPE_$_NSException", &raw const OBJC_EHTYPE_NSEXCEPTION);
    reg!("_objc_getClassList", objc_get_class_list);
    reg!("_objc_msgSendSuper2_stret", objc_msg_send_super2_stret);
    reg!("___objc_personality_v0", objc_personality_v0);
    reg!("_objc_begin_catch", objc_begin_catch);
    reg!("_objc_end_catch", objc_end_catch);
    reg!("_sel_getName", sel_get_name);
    reg!("_class_getName", class_get_name);
    reg!("_class_getInstanceSize", class_get_instance_size);
    reg!("_class_getMethodImplementation", class_get_method_implementation);
    reg!("_class_getProperty", class_get_property);
    reg!("_method_exchangeImplementations", method_exchange_implementations);
    reg!("_objc_retainAutorelease", objc_retain_autorelease);
    reg!("_objc_retainAutoreleaseReturnValue", objc_retain_autorelease);
    reg!("_objc_retainBlock", objc_retain_block);
    reg!("_objc_unsafeClaimAutoreleasedReturnValue", objc_unsafe_claim_autoreleased_return_value);
    reg!("_objc_allocWithZone", crate::objc::objc_alloc);
    reg!("_objc_opt_self", crate::objc::objc_opt_self);
    reg!("_objc_initWeak", objc_store_weak);
    reg!("_objc_storeWeak", objc_store_weak);
    reg!("_objc_loadWeak", objc_load_weak_retained);
    reg!("_objc_loadWeakRetained", objc_load_weak_retained);
    reg!("_objc_copyWeak", objc_copy_weak);
    reg!("_objc_destroyWeak", objc_destroy_weak);
    reg!("_objc_copyStruct", objc_copy_struct);
    reg!("_objc_sync_enter", objc_sync_noop);
    reg!("_objc_sync_exit", objc_sync_noop);
    reg!("_objc_exception_throw", objc_exception_throw);
    reg!("_objc_exception_rethrow", objc_exception_rethrow);
    reg!("_objc_terminate", objc_terminate);
    reg!("__objc_realizeClassFromSwift", objc_realize_class_from_swift);
    reg!("__objc_rootAutorelease", objc_root_autorelease);
    reg!("_objc_setHook_getClass", objc_set_hook_noop);
    reg!("_objc_setHook_getImageName", objc_set_hook_noop);
    reg!("_objc_setHook_lazyClassNamer", objc_set_hook_noop);
    reg!("_objc_addLoadImageFunc", objc_add_load_image_func);
    reg!("_objc_constructInstance", objc_construct_instance);
    reg!("_objc_moveWeak", objc_move_weak);
    reg!("_objc_readClassPair", objc_read_class_pair);
    reg!("_objc_getProtocol", objc_get_protocol);
    reg!("_class_conformsToProtocol", class_conforms_to_protocol);
    reg!("_protocol_conformsToProtocol", objc_conforms_to_protocol);
    reg!("_protocol_getName", protocol_get_name);
    reg!("_class_copyIvarList", class_copy_ivar_list);
    reg!("_class_createInstance", class_create_instance);
    reg!("_class_isMetaClass", class_is_meta_class);
    reg!("_class_respondsToSelector", class_responds_to_selector);
    reg!("_class_setSuperclass", class_set_superclass);
    reg!("_ivar_getOffset", ivar_get_offset);
    reg!("_object_setClass", object_set_class);
    reg!("_objc_destructInstance", objc_destruct_instance);
    reg!("_object_dispose", object_dispose);

    // 2. AppKit functions (8)
    reg!("_NSBeep", ns_beep);
    reg!("_NSRectFill", ns_rect_fill);
    reg!("__NSInitializeKillRing", ns_initialize_kill_ring);
    reg!("__NSAppendToKillRing", ns_append_to_kill_ring);
    reg!("__NSPrependToKillRing", ns_prepend_to_kill_ring);
    reg!("__NSNewKillRingSequence", ns_new_kill_ring_sequence);
    reg!("__NSSetKillRingToYankedState", ns_set_kill_ring_to_yanked_state);
    reg!("__NSYankFromKillRing", ns_yank_from_kill_ring);
    reg!("_NSAccessibilityPostNotification", ns_accessibility_post_notification);
    reg!("_NSAccessibilityRoleDescription", ns_accessibility_role_description);
    reg!("_NSAccessibilityUnignoredAncestor", ns_accessibility_unignored_ancestor);
    reg!("_NSAccessibilityUnignoredChildren", ns_accessibility_unignored_children);
    reg!(
        "_NSAccessibilityUnignoredChildrenForOnlyChild",
        ns_accessibility_unignored_children_for_only_child
    );
    reg!("_NSFileTypeForHFSTypeCode", ns_file_type_for_hfs_type_code);
    reg!("_NSIntersectionRange", ns_intersection_range);
    reg!("_NSUnionRange", ns_union_range);
    reg!("_NSPointFromString", ns_point_from_string);
    reg!("_NSSizeFromString", ns_size_from_string);
    reg!("_NSRectFromString", ns_rect_from_string);
    reg!("_NSAccessibilityPostNotificationWithUserInfo", ns_accessibility_post_notification_with_user_info);
    reg!("_NSDrawThreePartImage", ns_draw_three_part_image_noop);
    reg!("_NSFrameRectWithWidthUsingOperation", ns_draw_three_part_image_noop);
    reg!("_NSSetFocusRingStyle", ns_set_focus_ring_style_noop);

    // 3. Singletons
    reg!("___NSArray0__struct", &raw const NS_ARRAY0_STRUCT);
    reg!("___NSDictionary0__struct", &raw const NS_DICTIONARY0_STRUCT);
    reg!("___NSArray0__", &raw const NS_ARRAY0_CELL);
    reg!("___NSDictionary0__", &raw const NS_DICTIONARY0_CELL);
    reg!("_UTTypeInternetLocation", &raw const UTTYPE_INTERNET_LOCATION_CELL);
    reg!("_UTTypeInternetShortcut", &raw const UTTYPE_INTERNET_SHORTCUT_CELL);
    reg!("_UTTypeApplication", &raw const UTTYPE_APPLICATION_CELL);
    reg!("_UTTypeAudio", &raw const UTTYPE_AUDIO_CELL);
    reg!("_UTTypeAudiovisualContent", &raw const UTTYPE_AUDIOVISUAL_CELL);
    reg!("_UTTypeBundle", &raw const UTTYPE_BUNDLE_CELL);
    reg!("_UTTypeFolder", &raw const UTTYPE_FOLDER_CELL);
    reg!("_UTTypeGIF", &raw const UTTYPE_GIF_CELL);
    reg!("_UTTypeImage", &raw const UTTYPE_IMAGE_CELL);
    reg!("_UTTypeJPEG", &raw const UTTYPE_JPEG_CELL);
    reg!("_UTTypeJSON", &raw const UTTYPE_JSON_CELL);
    reg!("_UTTypeMIDI", &raw const UTTYPE_MIDI_CELL);
    reg!("_UTTypeMovie", &raw const UTTYPE_MOVIE_CELL);
    reg!("_UTTypePNG", &raw const UTTYPE_PNG_CELL);
    reg!("_UTTypeTIFF", &raw const UTTYPE_TIFF_CELL);

    // 4. AppKit/Foundation/QuartzCore metaclasses for classes defined in objc.rs
    reg!("_OBJC_METACLASS_$_NSAnimation", &raw const OBJC_META_NSANIMATION);
    reg!("_OBJC_METACLASS_$_NSCursor", &raw const OBJC_META_NSCURSOR);
    reg!("_OBJC_METACLASS_$_NSSpeechSynthesizer", &raw const OBJC_META_NSSPEECHSYNTHESIZER);
    reg!(
        "_OBJC_METACLASS_$_NSTitlebarAccessoryViewController",
        &raw const OBJC_META_NSTITLEBARACCESSORYVIEWCONTROLLER
    );
    reg!("_OBJC_METACLASS_$_NSTrackingArea", &raw const OBJC_META_NSTRACKINGAREA);
    reg!("_OBJC_METACLASS_$_NSTextView", &raw const OBJC_META_NSTEXTVIEW);
    reg!("_OBJC_METACLASS_$_NSValue", &raw const OBJC_META_NSVALUE);
    reg!("_OBJC_METACLASS_$_CALayer", &raw const OBJC_META_CALAYER);

    // 5. All _OBJC_CLASS_$_* and _OBJC_METACLASS_$_*
    macro_rules! register_extra_classes {
        ($(($cls:ident, $meta:ident, $name_str:literal, $name_cstr:literal, $sym:literal)),* $(,)?) => {
            $(
                reg!($sym, &raw const $cls);
                reg!(concat!("_OBJC_METACLASS_$_", $name_str), &raw const $meta);
            )*
        };
    }
    for_each_extra_class!(register_extra_classes);

    macro_rules! register_extra_subclasses {
        ($(($cls:ident, $meta:ident, $name_str:literal, $name_cstr:literal, $sym:literal, $msym:literal, $super_cls:ident, $super_meta:ident)),* $(,)?) => {
            $(
                reg!($sym, &raw const $cls);
                reg!($msym, &raw const $meta);
            )*
        };
    }
    for_each_extra_subclass!(register_extra_subclasses);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn register_symbols_inserts_all_symbols() {
        let mut map = HashMap::new();
        register_symbols(&mut map);
        assert!(map.len() >= 173);
        for (&sym, &addr) in &map {
            assert_ne!(addr, 0, "symbol {sym} resolved to 0");
        }
        assert!(map.contains_key("_OBJC_EHTYPE_id"));
        assert!(map.contains_key("_objc_retainAutoreleaseReturnValue"));
        assert!(map.contains_key("___objc_personality_v0"));
        assert!(map.contains_key("_NSBeep"));
        assert!(map.contains_key("__NSYankFromKillRing"));
        assert!(map.contains_key("___NSArray0__struct"));
        assert!(map.contains_key("___NSDictionary0__struct"));
        assert!(map.contains_key("_UTTypeInternetLocation"));
        assert!(map.contains_key("_UTTypeInternetShortcut"));
        assert!(map.contains_key("_OBJC_METACLASS_$_NSCursor"));
        assert!(map.contains_key("_OBJC_METACLASS_$_NSTrackingArea"));
        assert!(map.contains_key("_OBJC_CLASS_$_NSAnimation"));
        assert!(map.contains_key("_OBJC_CLASS_$_SFCertificatePanel"));
    }

    #[test]
    fn lookup_extra_class_resolves_representative_classes() {
        let cases = [
            ("NSAnimation", &raw const OBJC_CLASS_NSANIMATION),
            ("NSCalendar", &raw const OBJC_CLASS_NSCALENDAR),
            ("NSError", &raw const OBJC_CLASS_NSERROR),
            ("AVCaptureDevice", &raw const OBJC_CLASS_AVCAPTUREDEVICE),
            ("VNImageRequestHandler", &raw const OBJC_CLASS_VNIMAGEREQUESTHANDLER),
            ("MPNowPlayingInfoCenter", &raw const OBJC_CLASS_MPNOWPLAYINGINFOCENTER),
            ("CBCentralManager", &raw const OBJC_CLASS_CBCENTRALMANAGER),
            ("MTLCommandBufferDescriptor", &raw const OBJC_CLASS_MTLCOMMANDBUFFERDESCRIPTOR),
            ("ODSession", &raw const OBJC_CLASS_ODSESSION),
            ("CIImage", &raw const OBJC_CLASS_CIIMAGE),
            ("IOBluetoothDevice", &raw const OBJC_CLASS_IOBLUETOOTHDEVICE),
            ("UTType", &raw const OBJC_CLASS_UTTYPE),
            ("CLLocationManager", &raw const OBJC_CLASS_CLLOCATIONMANAGER),
            ("SFCertificatePanel", &raw const OBJC_CLASS_SFCERTIFICATEPANEL),
        ];
        for (name, expected) in cases {
            assert_eq!(lookup_extra_class(name), Some(expected as *const c_void));
        }
        assert_eq!(lookup_extra_class("DefinitelyNotAClass"), None);
    }

    #[test]
    fn class_get_name_validates_bounds_magic_and_name() {
        unsafe {
            assert_eq!(
                CStr::from_ptr(class_get_name(core::ptr::null())).to_str().unwrap(),
                "nil"
            );
            assert_eq!(
                CStr::from_ptr(class_get_name(0x1000 as *const ObjcClass)).to_str().unwrap(),
                "nil"
            );
            assert_eq!(
                CStr::from_ptr(class_get_name(0x0000_8000_0000_0000 as *const ObjcClass))
                    .to_str()
                    .unwrap(),
                "nil"
            );
            let unaligned = ((&raw const OBJC_CLASS_UTTYPE) as usize + 1) as *const ObjcClass;
            assert_eq!(CStr::from_ptr(class_get_name(unaligned)).to_str().unwrap(), "nil");

            assert_eq!(
                CStr::from_ptr(class_get_name(&raw const OBJC_CLASS_UTTYPE))
                    .to_str()
                    .unwrap(),
                "UTType"
            );

            let unnamed_magic = ObjcClass {
                isa: &raw const OBJC_METACLASS_NSOBJECT,
                superclass: &raw const OBJC_CLASS_NSOBJECT,
                cache: (&raw const OBJC_EMPTY_CACHE) as *const c_void,
                vtable: OBJC_CLASS_MAGIC as *const c_void,
                data: 0,
                name: core::ptr::null(),
            };
            assert_eq!(
                CStr::from_ptr(class_get_name(&raw const unnamed_magic))
                    .to_str()
                    .unwrap(),
                "NSObject"
            );

            let non_magic = ObjcClass {
                isa: core::ptr::null(),
                superclass: core::ptr::null(),
                cache: core::ptr::null(),
                vtable: core::ptr::null(),
                data: 0,
                name: c"Ignored".as_ptr(),
            };
            assert_eq!(
                CStr::from_ptr(class_get_name(&raw const non_magic))
                    .to_str()
                    .unwrap(),
                "MachOClass"
            );
        }
    }

    #[test]
    fn sel_get_name_handles_null_and_valid_selector() {
        unsafe {
            assert_eq!(
                CStr::from_ptr(sel_get_name(core::ptr::null())).to_str().unwrap(),
                "<null selector>"
            );
            let sel = c"viewDidLoad".as_ptr();
            assert_eq!(sel_get_name(sel), sel);
            assert_eq!(CStr::from_ptr(sel_get_name(sel)).to_str().unwrap(), "viewDidLoad");
        }
    }

    #[test]
    fn weak_reference_helpers_round_trip_and_handle_null() {
        let mut slot: *mut c_void = core::ptr::null_mut();
        let dummy = 0x1234_5678usize as *mut c_void;

        assert_eq!(objc_store_weak(&raw mut slot, dummy), dummy);
        assert_eq!(slot, dummy);
        assert_eq!(objc_load_weak_retained(&raw const slot), dummy);

        objc_destroy_weak(&raw mut slot);
        assert!(slot.is_null());
        assert!(objc_load_weak_retained(&raw const slot).is_null());

        assert_eq!(objc_store_weak(core::ptr::null_mut(), dummy), dummy);
        assert!(objc_load_weak_retained(core::ptr::null()).is_null());
        objc_destroy_weak(core::ptr::null_mut());
    }

    #[test]
    fn property_accessors_balance_arc_refcounts_and_weak_refs() {
        use crate::objc::{objc_alloc, objc_get_property, objc_release, objc_set_property_simple};
        let mut owner = [0usize; 2];
        let mut weak_slot: *mut c_void = core::ptr::null_mut();
        let val = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
        assert!(!val.is_null());
        objc_store_weak(&raw mut weak_slot, val);

        // Setter retains (+1 -> rc=2), caller releases (-1 -> rc=1): weak ref stays alive.
        objc_set_property_simple(owner.as_mut_ptr() as *mut c_void, core::ptr::null(), val, 8);
        objc_release(val);
        assert_eq!(weak_slot, val);

        // Getter retains (+1 -> rc=2), caller releases (-1 -> rc=1): weak ref stays alive.
        let got = objc_get_property(owner.as_ptr() as *const c_void, core::ptr::null(), 8, 0);
        assert_eq!(got, val);
        objc_release(got);
        assert_eq!(weak_slot, val);

        // Clearing property releases old (-1 -> rc=0): weak ref is zeroed.
        objc_set_property_simple(
            owner.as_mut_ptr() as *mut c_void,
            core::ptr::null(),
            core::ptr::null_mut(),
            8,
        );
        assert!(weak_slot.is_null());
    }

    #[test]
    fn uttype_singletons_dereference_to_uttype_isa() {
        let mut map = HashMap::new();
        register_symbols(&mut map);

        for sym in ["_UTTypeInternetLocation", "_UTTypeInternetShortcut"] {
            let cell_addr = map[sym];
            unsafe {
                let obj_ptr = *(cell_addr as *const *const ExtraSingleton);
                assert!(!obj_ptr.is_null());
                assert_eq!((*obj_ptr).isa, &raw const OBJC_CLASS_UTTYPE);
                assert_eq!(
                    CStr::from_ptr(class_get_name((*obj_ptr).isa)).to_str().unwrap(),
                    "UTType"
                );
            }
        }

        let arr0 = map["___NSArray0__struct"] as *const ExtraSingleton;
        let dict0 = map["___NSDictionary0__struct"] as *const ExtraSingleton;
        unsafe {
            assert_eq!((*arr0).isa, &raw const OBJC_CLASS_NSARRAY);
            assert_eq!((*dict0).isa, &raw const OBJC_CLASS_NSDICTIONARY);
        }
    }

    #[test]
    fn runtime_and_kill_ring_stubs_behave_safely() {
        assert_eq!(objc_personality_v0(1, 1, 0, core::ptr::null_mut(), core::ptr::null_mut()), 8);
        let ptr = 0x2000_0000usize as *mut c_void;
        assert_eq!(objc_begin_catch(ptr), ptr);
        objc_end_catch();
        assert_eq!(class_get_instance_size(core::ptr::null()), 0);
        assert!(class_get_property(core::ptr::null(), core::ptr::null()).is_null());
        assert_eq!(
            class_get_method_implementation(core::ptr::null(), core::ptr::null()),
            objc_msg_send as *const () as *const c_void
        );
        assert_eq!(objc_retain_autorelease(ptr), ptr);
        assert_eq!(objc_unsafe_claim_autoreleased_return_value(ptr), ptr);
        assert_eq!(objc_destruct_instance(ptr), ptr);
        assert!(object_dispose(ptr).is_null());
        assert!(!ns_yank_from_kill_ring().is_null());
    }

    #[test]
    fn appkit_view_control_hierarchies_and_accessibility_helpers_work() {
        let mut map = HashMap::new();
        register_symbols(&mut map);

        for sym in [
            "_OBJC_CLASS_$_NSBox",
            "_OBJC_METACLASS_$_NSBox",
            "_OBJC_CLASS_$_NSControl",
            "_OBJC_METACLASS_$_NSControl",
            "_OBJC_CLASS_$_NSComboBox",
            "_OBJC_METACLASS_$_NSComboBox",
            "_OBJC_CLASS_$_NSProgressIndicator",
            "_OBJC_METACLASS_$_NSProgressIndicator",
            "_OBJC_CLASS_$_NSSlider",
            "_OBJC_METACLASS_$_NSSlider",
            "_OBJC_CLASS_$_NSSplitView",
            "_OBJC_METACLASS_$_NSSplitView",
            "_OBJC_CLASS_$_NSButtonCell",
            "_OBJC_METACLASS_$_NSButtonCell",
            "_OBJC_CLASS_$_NSStepperCell",
            "_OBJC_METACLASS_$_NSStepperCell",
            "_NSAccessibilityPostNotification",
            "_NSAccessibilityRoleDescription",
            "_NSAccessibilityUnignoredAncestor",
            "_NSAccessibilityUnignoredChildren",
            "_NSAccessibilityUnignoredChildrenForOnlyChild",
            "_NSFileTypeForHFSTypeCode",
            "_NSIntersectionRange",
        ] {
            assert_ne!(map.get(sym).copied().unwrap_or(0), 0, "missing {sym}");
        }

        assert_eq!(OBJC_CLASS_NSCONTROL.superclass, &raw const OBJC_CLASS_NSVIEW);
        assert_eq!(OBJC_META_NSCONTROL.superclass, &raw const OBJC_META_NSVIEW);
        assert_eq!(OBJC_CLASS_NSBOX.superclass, &raw const OBJC_CLASS_NSVIEW);
        assert_eq!(OBJC_CLASS_NSPROGRESSINDICATOR.superclass, &raw const OBJC_CLASS_NSVIEW);
        assert_eq!(OBJC_CLASS_NSSPLITVIEW.superclass, &raw const OBJC_CLASS_NSVIEW);
        assert_eq!(OBJC_CLASS_NSCOMBOBOX.superclass, &raw const OBJC_CLASS_NSCONTROL);
        assert_eq!(OBJC_CLASS_NSSLIDER.superclass, &raw const OBJC_CLASS_NSCONTROL);

        ns_accessibility_post_notification(core::ptr::null(), core::ptr::null());
        let ax_btn = create_cf_string_from_str("AXButton");
        let desc = ns_accessibility_role_description(ax_btn, core::ptr::null());
        assert_eq!(read_cf_string(desc).as_deref(), Some("button"));
        assert_eq!(ns_accessibility_unignored_ancestor(ax_btn), ax_btn);
        let only = ns_accessibility_unignored_children_for_only_child(ax_btn);
        assert_eq!(crate::cf::cf_array_get_count(only), 1);
        let empty = ns_accessibility_unignored_children(core::ptr::null());
        assert_eq!(crate::cf::cf_array_get_count(empty), 0);

        let hfs = ns_file_type_for_hfs_type_code(0x5445_5854); // 'TEXT'
        assert_eq!(read_cf_string(hfs).as_deref(), Some("'TEXT'"));

        let inter = ns_intersection_range(
            NsRange { location: 2, length: 6 },
            NsRange { location: 5, length: 10 },
        );
        assert_eq!((inter.location, inter.length), (5, 3));
        let disjoint = ns_intersection_range(
            NsRange { location: 0, length: 2 },
            NsRange { location: 5, length: 2 },
        );
        assert_eq!((disjoint.location, disjoint.length), (0, 0));
    }
}
