//! Framework CFString/NSString key constants, CoreLocation accuracy globals,
//! and headless Metal device-enumeration stubs.

use std::collections::HashMap;
use std::ffi::c_void;

use crate::cf::{cf_array_create, leak_cf_string_cell};

static K_CL_LOCATION_ACCURACY_BEST: f64 = -1.0;
static K_CL_LOCATION_ACCURACY_HUNDRED_METERS: f64 = 100.0;

/// Returns an empty `CFArray` indicating zero Metal devices are available.
pub extern "C" fn mtl_copy_all_devices() -> *mut c_void {
    cf_array_create(
        core::ptr::null(),
        core::ptr::null(),
        0,
        core::ptr::null(),
    )
}

/// Clears `observer` (if non-null) and returns an empty `CFArray` of Metal devices.
pub extern "C" fn mtl_copy_all_devices_with_observer(
    observer: *mut *mut c_void,
    _handler: *const c_void,
) -> *mut c_void {
    if !observer.is_null() {
        // SAFETY: Caller supplies a valid out-pointer when non-null per Metal ABI.
        unsafe {
            *observer = core::ptr::null_mut();
        }
    }
    mtl_copy_all_devices()
}

const FRAMEWORK_CF_STRING_KEYS: &[(&str, &str)] = &[
    // AppKit (37)
    ("_NSAccessibilityHelpTagRole", "AXHelpTag"),
    (
        "_NSAppearanceNameAccessibilityHighContrastAqua",
        "NSAppearanceNameAccessibilityHighContrastAqua",
    ),
    (
        "_NSAppearanceNameAccessibilityHighContrastDarkAqua",
        "NSAppearanceNameAccessibilityHighContrastDarkAqua",
    ),
    (
        "_NSApplicationDidChangeScreenParametersNotification",
        "NSApplicationDidChangeScreenParametersNotification",
    ),
    (
        "_NSApplicationDidHideNotification",
        "NSApplicationDidHideNotification",
    ),
    ("_NSBackgroundColorAttributeName", "NSBackgroundColor"),
    (
        "_NSControlTintDidChangeNotification",
        "NSControlTintDidChangeNotification",
    ),
    ("_NSDeviceRGBColorSpace", "NSDeviceRGBColorSpace"),
    ("_NSEventTrackingRunLoopMode", "NSEventTrackingRunLoopMode"),
    ("_NSFontAttributeName", "NSFont"),
    ("_NSFontNameAttribute", "NSFontNameAttribute"),
    ("_NSFontSymbolicTrait", "NSCTFontSymbolicTrait"),
    ("_NSFontTraitsAttribute", "NSCTFontTraitsAttribute"),
    ("_NSForegroundColorAttributeName", "NSColor"),
    ("_NSImageCompressionFactor", "NSImageCompressionFactor"),
    ("_NSParagraphStyleAttributeName", "NSParagraphStyle"),
    ("_NSPasteboardNameFind", "Apple CFPasteboard find"),
    ("_NSPasteboardTypeFileURL", "public.file-url"),
    ("_NSPasteboardTypeHTML", "public.html"),
    ("_NSPasteboardTypeRTF", "public.rtf"),
    ("_NSPasteboardTypeString", "public.utf8-plain-text"),
    ("_NSPasteboardTypeURL", "public.url"),
    (
        "_NSPreferredScrollerStyleDidChangeNotification",
        "NSPreferredScrollerStyleDidChangeNotification",
    ),
    (
        "_NSScreenColorSpaceDidChangeNotification",
        "NSScreenColorSpaceDidChangeNotification",
    ),
    ("_NSSpeechPitchBaseProperty", "NSSpeechPitchBaseProperty"),
    ("_NSSpeechRateProperty", "NSSpeechRateProperty"),
    ("_NSSpeechVolumeProperty", "NSSpeechVolumeProperty"),
    ("_NSStrikethroughStyleAttributeName", "NSStrikethrough"),
    ("_NSStringPboardType", "NSStringPboardType"),
    (
        "_NSSystemColorsDidChangeNotification",
        "NSSystemColorsDidChangeNotification",
    ),
    (
        "_NSTextInputContextKeyboardSelectionDidChangeNotification",
        "NSTextInputContextKeyboardSelectionDidChangeNotification",
    ),
    ("_NSUnderlineStyleAttributeName", "NSUnderline"),
    ("_NSVoiceLocaleIdentifier", "VoiceLocaleIdentifier"),
    ("_NSVoiceName", "VoiceName"),
    (
        "_NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification",
        "NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification",
    ),
    (
        "_NSWorkspaceActiveSpaceDidChangeNotification",
        "NSWorkspaceActiveSpaceDidChangeNotification",
    ),
    ("_NSWritingDirectionAttributeName", "NSWritingDirection"),
    // AVFoundation (14)
    (
        "_AVCaptureDeviceTypeBuiltInWideAngleCamera",
        "AVCaptureDeviceTypeBuiltInWideAngleCamera",
    ),
    (
        "_AVCaptureDeviceTypeExternalUnknown",
        "AVCaptureDeviceTypeExternalUnknown",
    ),
    (
        "_AVCaptureDeviceWasConnectedNotification",
        "AVCaptureDeviceWasConnectedNotification",
    ),
    (
        "_AVCaptureDeviceWasDisconnectedNotification",
        "AVCaptureDeviceWasDisconnectedNotification",
    ),
    ("_AVCaptureSessionErrorKey", "AVCaptureSessionErrorKey"),
    (
        "_AVCaptureSessionRuntimeErrorNotification",
        "AVCaptureSessionRuntimeErrorNotification",
    ),
    ("_AVLayerVideoGravityResize", "AVLayerVideoGravityResize"),
    ("_AVMediaTypeAudio", "soun"),
    ("_AVMediaTypeMuxed", "muxx"),
    ("_AVMediaTypeVideo", "vide"),
    ("_AVVideoCodecKey", "codec"),
    ("_AVVideoCodecTypeJPEG", "jpeg"),
    ("_AVVideoScalingModeKey", "AVVideoScalingModeKey"),
    (
        "_AVVideoScalingModeResizeAspectFill",
        "AVVideoScalingModeResizeAspectFill",
    ),
    // Vision (17)
    ("_VNBarcodeSymbologyAztec", "VNBarcodeSymbologyAztec"),
    ("_VNBarcodeSymbologyCode128", "VNBarcodeSymbologyCode128"),
    ("_VNBarcodeSymbologyCode39", "VNBarcodeSymbologyCode39"),
    (
        "_VNBarcodeSymbologyCode39Checksum",
        "VNBarcodeSymbologyCode39Checksum",
    ),
    (
        "_VNBarcodeSymbologyCode39FullASCII",
        "VNBarcodeSymbologyCode39FullASCII",
    ),
    (
        "_VNBarcodeSymbologyCode39FullASCIIChecksum",
        "VNBarcodeSymbologyCode39FullASCIIChecksum",
    ),
    ("_VNBarcodeSymbologyCode93", "VNBarcodeSymbologyCode93"),
    ("_VNBarcodeSymbologyCode93i", "VNBarcodeSymbologyCode93i"),
    (
        "_VNBarcodeSymbologyDataMatrix",
        "VNBarcodeSymbologyDataMatrix",
    ),
    ("_VNBarcodeSymbologyEAN13", "VNBarcodeSymbologyEAN13"),
    ("_VNBarcodeSymbologyEAN8", "VNBarcodeSymbologyEAN8"),
    ("_VNBarcodeSymbologyI2of5", "VNBarcodeSymbologyI2of5"),
    (
        "_VNBarcodeSymbologyI2of5Checksum",
        "VNBarcodeSymbologyI2of5Checksum",
    ),
    ("_VNBarcodeSymbologyITF14", "VNBarcodeSymbologyITF14"),
    ("_VNBarcodeSymbologyPDF417", "VNBarcodeSymbologyPDF417"),
    ("_VNBarcodeSymbologyQR", "VNBarcodeSymbologyQR"),
    ("_VNBarcodeSymbologyUPCE", "VNBarcodeSymbologyUPCE"),
    // MediaPlayer (8)
    ("_MPMediaItemPropertyAlbumTitle", "albumTitle"),
    ("_MPMediaItemPropertyArtist", "artist"),
    ("_MPMediaItemPropertyArtwork", "artwork"),
    ("_MPMediaItemPropertyPlaybackDuration", "playbackDuration"),
    ("_MPMediaItemPropertyTitle", "title"),
    (
        "_MPNowPlayingInfoPropertyCurrentPlaybackDate",
        "MPNowPlayingInfoPropertyCurrentPlaybackDate",
    ),
    (
        "_MPNowPlayingInfoPropertyElapsedPlaybackTime",
        "MPNowPlayingInfoPropertyElapsedPlaybackTime",
    ),
    (
        "_MPNowPlayingInfoPropertyPlaybackRate",
        "MPNowPlayingInfoPropertyPlaybackRate",
    ),
    // CoreBluetooth (7)
    ("_CBAdvertisementDataLocalNameKey", "kCBAdvDataLocalName"),
    (
        "_CBAdvertisementDataManufacturerDataKey",
        "kCBAdvDataManufacturerData",
    ),
    (
        "_CBAdvertisementDataOverflowServiceUUIDsKey",
        "kCBAdvDataOverflowServiceUUIDs",
    ),
    (
        "_CBAdvertisementDataServiceDataKey",
        "kCBAdvDataServiceData",
    ),
    (
        "_CBAdvertisementDataServiceUUIDsKey",
        "kCBAdvDataServiceUUIDs",
    ),
    (
        "_CBAdvertisementDataTxPowerLevelKey",
        "kCBAdvDataTxPowerLevel",
    ),
    (
        "_CBCentralManagerScanOptionAllowDuplicatesKey",
        "kCBScanOptionAllowDuplicates",
    ),
    // Metal CFString notifications (2)
    (
        "_MTLDeviceRemovalRequestedNotification",
        "MTLDeviceRemovalRequestedNotification",
    ),
    (
        "_MTLDeviceWasRemovedNotification",
        "MTLDeviceWasRemovedNotification",
    ),
    // OpenDirectory (5)
    ("_kODAttributeTypeAllAttributes", "dsAttributesAll"),
    (
        "_kODAttributeTypeAltSecurityIdentities",
        "dsAttrTypeStandard:AltSecurityIdentities",
    ),
    (
        "_kODAttributeTypeMetaRecordName",
        "dsAttrTypeStandard:RecordName",
    ),
    (
        "_kODAttributeTypeRecordName",
        "dsAttrTypeStandard:RecordName",
    ),
    ("_kODRecordTypeUsers", "dsRecTypeStandard:Users"),
    // CoreImage (6)
    ("_CIDetectorAccuracy", "CIDetectorAccuracy"),
    ("_CIDetectorAccuracyHigh", "CIDetectorAccuracyHigh"),
    ("_CIDetectorAccuracyLow", "CIDetectorAccuracyLow"),
    ("_CIDetectorTypeFace", "CIDetectorTypeFace"),
    ("_CIDetectorTypeQRCode", "CIDetectorTypeQRCode"),
    ("_CIDetectorTypeText", "CIDetectorTypeText"),
    // CoreMIDI (4)
    ("_kMIDIPropertyDisplayName", "displayName"),
    ("_kMIDIPropertyDriverVersion", "driverVersion"),
    ("_kMIDIPropertyManufacturer", "manufacturer"),
    ("_kMIDIPropertyUniqueID", "uniqueID"),
    // UniformTypeIdentifiers (2)
    ("_UTTagClassFilenameExtension", "public.filename-extension"),
    ("_UTTagClassMIMEType", "public.mime-type"),
];

/// Registers all 106 AppKit, AVFoundation, Vision, MediaPlayer, CoreBluetooth,
/// Metal, OpenDirectory, CoreImage, CoreMIDI, UniformTypeIdentifiers, and
/// CoreLocation symbols into the dyld symbol table.
pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    for &(sym, val) in FRAMEWORK_CF_STRING_KEYS {
        s.insert(sym, leak_cf_string_cell(val));
    }

    // Metal device enumeration functions (2)
    s.insert(
        "_MTLCopyAllDevices",
        mtl_copy_all_devices as *const () as usize,
    );
    s.insert(
        "_MTLCopyAllDevicesWithObserver",
        mtl_copy_all_devices_with_observer as *const () as usize,
    );

    // CoreLocation accuracy globals (2)
    s.insert(
        "_kCLLocationAccuracyBest",
        (&raw const K_CL_LOCATION_ACCURACY_BEST) as usize,
    );
    s.insert(
        "_kCLLocationAccuracyHundredMeters",
        (&raw const K_CL_LOCATION_ACCURACY_HUNDRED_METERS) as usize,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cf::{cf_array_get_count, cf_release};

    const EXPECTED_SYMBOLS: [&str; 106] = [
        // AppKit (37)
        "_NSAccessibilityHelpTagRole",
        "_NSAppearanceNameAccessibilityHighContrastAqua",
        "_NSAppearanceNameAccessibilityHighContrastDarkAqua",
        "_NSApplicationDidChangeScreenParametersNotification",
        "_NSApplicationDidHideNotification",
        "_NSBackgroundColorAttributeName",
        "_NSControlTintDidChangeNotification",
        "_NSDeviceRGBColorSpace",
        "_NSEventTrackingRunLoopMode",
        "_NSFontAttributeName",
        "_NSFontNameAttribute",
        "_NSFontSymbolicTrait",
        "_NSFontTraitsAttribute",
        "_NSForegroundColorAttributeName",
        "_NSImageCompressionFactor",
        "_NSParagraphStyleAttributeName",
        "_NSPasteboardNameFind",
        "_NSPasteboardTypeFileURL",
        "_NSPasteboardTypeHTML",
        "_NSPasteboardTypeRTF",
        "_NSPasteboardTypeString",
        "_NSPasteboardTypeURL",
        "_NSPreferredScrollerStyleDidChangeNotification",
        "_NSScreenColorSpaceDidChangeNotification",
        "_NSSpeechPitchBaseProperty",
        "_NSSpeechRateProperty",
        "_NSSpeechVolumeProperty",
        "_NSStrikethroughStyleAttributeName",
        "_NSStringPboardType",
        "_NSSystemColorsDidChangeNotification",
        "_NSTextInputContextKeyboardSelectionDidChangeNotification",
        "_NSUnderlineStyleAttributeName",
        "_NSVoiceLocaleIdentifier",
        "_NSVoiceName",
        "_NSWorkspaceAccessibilityDisplayOptionsDidChangeNotification",
        "_NSWorkspaceActiveSpaceDidChangeNotification",
        "_NSWritingDirectionAttributeName",
        // AVFoundation (14)
        "_AVCaptureDeviceTypeBuiltInWideAngleCamera",
        "_AVCaptureDeviceTypeExternalUnknown",
        "_AVCaptureDeviceWasConnectedNotification",
        "_AVCaptureDeviceWasDisconnectedNotification",
        "_AVCaptureSessionErrorKey",
        "_AVCaptureSessionRuntimeErrorNotification",
        "_AVLayerVideoGravityResize",
        "_AVMediaTypeAudio",
        "_AVMediaTypeMuxed",
        "_AVMediaTypeVideo",
        "_AVVideoCodecKey",
        "_AVVideoCodecTypeJPEG",
        "_AVVideoScalingModeKey",
        "_AVVideoScalingModeResizeAspectFill",
        // Vision (17)
        "_VNBarcodeSymbologyAztec",
        "_VNBarcodeSymbologyCode128",
        "_VNBarcodeSymbologyCode39",
        "_VNBarcodeSymbologyCode39Checksum",
        "_VNBarcodeSymbologyCode39FullASCII",
        "_VNBarcodeSymbologyCode39FullASCIIChecksum",
        "_VNBarcodeSymbologyCode93",
        "_VNBarcodeSymbologyCode93i",
        "_VNBarcodeSymbologyDataMatrix",
        "_VNBarcodeSymbologyEAN13",
        "_VNBarcodeSymbologyEAN8",
        "_VNBarcodeSymbologyI2of5",
        "_VNBarcodeSymbologyI2of5Checksum",
        "_VNBarcodeSymbologyITF14",
        "_VNBarcodeSymbologyPDF417",
        "_VNBarcodeSymbologyQR",
        "_VNBarcodeSymbologyUPCE",
        // MediaPlayer (8)
        "_MPMediaItemPropertyAlbumTitle",
        "_MPMediaItemPropertyArtist",
        "_MPMediaItemPropertyArtwork",
        "_MPMediaItemPropertyPlaybackDuration",
        "_MPMediaItemPropertyTitle",
        "_MPNowPlayingInfoPropertyCurrentPlaybackDate",
        "_MPNowPlayingInfoPropertyElapsedPlaybackTime",
        "_MPNowPlayingInfoPropertyPlaybackRate",
        // CoreBluetooth (7)
        "_CBAdvertisementDataLocalNameKey",
        "_CBAdvertisementDataManufacturerDataKey",
        "_CBAdvertisementDataOverflowServiceUUIDsKey",
        "_CBAdvertisementDataServiceDataKey",
        "_CBAdvertisementDataServiceUUIDsKey",
        "_CBAdvertisementDataTxPowerLevelKey",
        "_CBCentralManagerScanOptionAllowDuplicatesKey",
        // Metal (4)
        "_MTLDeviceRemovalRequestedNotification",
        "_MTLDeviceWasRemovedNotification",
        "_MTLCopyAllDevices",
        "_MTLCopyAllDevicesWithObserver",
        // OpenDirectory (5)
        "_kODAttributeTypeAllAttributes",
        "_kODAttributeTypeAltSecurityIdentities",
        "_kODAttributeTypeMetaRecordName",
        "_kODAttributeTypeRecordName",
        "_kODRecordTypeUsers",
        // CoreImage (6)
        "_CIDetectorAccuracy",
        "_CIDetectorAccuracyHigh",
        "_CIDetectorAccuracyLow",
        "_CIDetectorTypeFace",
        "_CIDetectorTypeQRCode",
        "_CIDetectorTypeText",
        // CoreMIDI (4)
        "_kMIDIPropertyDisplayName",
        "_kMIDIPropertyDriverVersion",
        "_kMIDIPropertyManufacturer",
        "_kMIDIPropertyUniqueID",
        // UniformTypeIdentifiers (2)
        "_UTTagClassFilenameExtension",
        "_UTTagClassMIMEType",
        // CoreLocation (2)
        "_kCLLocationAccuracyBest",
        "_kCLLocationAccuracyHundredMeters",
    ];

    #[test]
    fn all_106_symbols_registered_and_nonzero() {
        let mut syms = HashMap::new();
        register_symbols(&mut syms);

        assert_eq!(syms.len(), 106);
        for &sym in &EXPECTED_SYMBOLS {
            let addr = syms
                .get(sym)
                .copied()
                .unwrap_or_else(|| panic!("missing symbol: {sym}"));
            assert_ne!(addr, 0, "symbol {sym} resolved to 0");
        }
    }

    #[test]
    fn mtl_copy_all_devices_and_observer_return_empty_arrays() {
        let arr = mtl_copy_all_devices();
        assert!(!arr.is_null());
        assert_eq!(cf_array_get_count(arr), 0);
        cf_release(arr);

        let mut observer = 0xdead_beefusize as *mut c_void;
        let arr_obs = mtl_copy_all_devices_with_observer(&raw mut observer, core::ptr::null());
        assert!(observer.is_null());
        assert!(!arr_obs.is_null());
        assert_eq!(cf_array_get_count(arr_obs), 0);
        cf_release(arr_obs);

        let arr_null_obs = mtl_copy_all_devices_with_observer(core::ptr::null_mut(), core::ptr::null());
        assert!(!arr_null_obs.is_null());
        assert_eq!(cf_array_get_count(arr_null_obs), 0);
        cf_release(arr_null_obs);
    }

    #[test]
    fn core_location_accuracy_constants_match_expected_values() {
        let mut syms = HashMap::new();
        register_symbols(&mut syms);

        let best_ptr = syms["_kCLLocationAccuracyBest"] as *const f64;
        let hundred_ptr = syms["_kCLLocationAccuracyHundredMeters"] as *const f64;
        // SAFETY: Both pointers point to static `f64` constants registered above.
        unsafe {
            assert_eq!(*best_ptr, -1.0);
            assert_eq!(*hundred_ptr, 100.0);
        }
    }
}
