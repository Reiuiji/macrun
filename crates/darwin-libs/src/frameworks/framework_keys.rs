//! Framework CFString/NSString key constants, CoreLocation accuracy globals,
//! and headless Metal device-enumeration stubs.

use std::collections::HashMap;
use std::ffi::c_void;

use crate::cf::{cf_array_create, leak_cf_string_cell};

static K_CL_LOCATION_ACCURACY_BEST: f64 = -1.0;
static K_CL_LOCATION_ACCURACY_HUNDRED_METERS: f64 = 100.0;
static NS_VIEW_NO_INTRINSIC_METRIC: f64 = -1.0;
static NS_EDGE_INSETS_ZERO: [f64; 4] = [0.0, 0.0, 0.0, 0.0];
static K_CI_FORMAT_BGRA8: i32 = 266;

/// No-op stub for Carbon Process Manager `TransformProcessType`.
pub extern "C" fn transform_process_type(_psn: *const c_void, _state: u32) -> i32 {
    0
}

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
    // AppKit Accessibility (57)
    ("_NSAccessibilityApplicationRole", "AXApplication"),
    ("_NSAccessibilityAttributedStringForRangeParameterizedAttribute", "AXAttributedStringForRange"),
    ("_NSAccessibilityBoundsForRangeParameterizedAttribute", "AXBoundsForRange"),
    ("_NSAccessibilityButtonRole", "AXButton"),
    ("_NSAccessibilityCellRole", "AXCell"),
    ("_NSAccessibilityCheckBoxRole", "AXCheckBox"),
    ("_NSAccessibilityChildrenAttribute", "AXChildren"),
    ("_NSAccessibilityColorWellRole", "AXColorWell"),
    ("_NSAccessibilityColumnRole", "AXColumn"),
    ("_NSAccessibilityComboBoxRole", "AXComboBox"),
    ("_NSAccessibilityDecrementAction", "AXDecrement"),
    ("_NSAccessibilityFocusedAttribute", "AXFocused"),
    ("_NSAccessibilityFocusedUIElementChangedNotification", "AXFocusedUIElementChanged"),
    ("_NSAccessibilityGroupRole", "AXGroup"),
    ("_NSAccessibilityGrowAreaRole", "AXGrowArea"),
    ("_NSAccessibilityImageRole", "AXImage"),
    ("_NSAccessibilityIncrementAction", "AXIncrement"),
    ("_NSAccessibilityIncrementorRole", "AXIncrementor"),
    ("_NSAccessibilityLineForIndexParameterizedAttribute", "AXLineForIndex"),
    ("_NSAccessibilityLinkRole", "AXLink"),
    ("_NSAccessibilityListRole", "AXList"),
    ("_NSAccessibilityMenuBarRole", "AXMenuBar"),
    ("_NSAccessibilityMenuButtonRole", "AXMenuButton"),
    ("_NSAccessibilityMenuItemRole", "AXMenuItem"),
    ("_NSAccessibilityMenuRole", "AXMenu"),
    ("_NSAccessibilityOutlineRole", "AXOutline"),
    ("_NSAccessibilityPopUpButtonRole", "AXPopUpButton"),
    ("_NSAccessibilityPressAction", "AXPress"),
    ("_NSAccessibilityProgressIndicatorRole", "AXProgressIndicator"),
    ("_NSAccessibilityRadioButtonRole", "AXRadioButton"),
    ("_NSAccessibilityRaiseAction", "AXRaise"),
    ("_NSAccessibilityRangeForLineParameterizedAttribute", "AXRangeForLine"),
    ("_NSAccessibilityRangeForPositionParameterizedAttribute", "AXRangeForPosition"),
    ("_NSAccessibilityRowRole", "AXRow"),
    ("_NSAccessibilityScrollBarRole", "AXScrollBar"),
    ("_NSAccessibilitySearchFieldSubrole", "AXSearchField"),
    ("_NSAccessibilitySecureTextFieldSubrole", "AXSecureTextField"),
    ("_NSAccessibilitySelectedTextChangedNotification", "AXSelectedTextChanged"),
    ("_NSAccessibilitySelectedTextRangeAttribute", "AXSelectedTextRange"),
    ("_NSAccessibilityShowMenuAction", "AXShowMenu"),
    ("_NSAccessibilitySliderRole", "AXSlider"),
    ("_NSAccessibilitySplitGroupRole", "AXSplitGroup"),
    ("_NSAccessibilitySplitterRole", "AXSplitter"),
    ("_NSAccessibilityStaticTextRole", "AXStaticText"),
    ("_NSAccessibilityStringForRangeParameterizedAttribute", "AXStringForRange"),
    ("_NSAccessibilityStyleRangeForIndexParameterizedAttribute", "AXStyleRangeForIndex"),
    ("_NSAccessibilityTableRole", "AXTable"),
    ("_NSAccessibilityTextAreaRole", "AXTextArea"),
    ("_NSAccessibilityTextFieldRole", "AXTextField"),
    ("_NSAccessibilityTitleChangedNotification", "AXTitleChanged"),
    ("_NSAccessibilityToolbarRole", "AXToolbar"),
    ("_NSAccessibilityUIElementDestroyedNotification", "AXUIElementDestroyed"),
    ("_NSAccessibilityUnknownRole", "AXUnknown"),
    ("_NSAccessibilityValueAttribute", "AXValue"),
    ("_NSAccessibilityValueChangedNotification", "AXValueChanged"),
    ("_NSAccessibilityValueIndicatorRole", "AXValueIndicator"),
    ("_NSAccessibilityWindowRole", "AXWindow"),
    // AppKit Pasteboard / Text / Image / Notification / RunLoop (16)
    ("_NSImageNameApplicationIcon", "NSApplicationIcon"),
    ("_NSPasteboardTypeColor", "com.apple.cocoa.pasteboard.color"),
    ("_NSPasteboardTypeFont", "com.apple.cocoa.pasteboard.font"),
    ("_NSPasteboardTypeMultipleTextSelection", "com.apple.cocoa.pasteboard.multiple-text-selection"),
    ("_NSPasteboardTypePDF", "com.adobe.pdf"),
    ("_NSPasteboardTypeRTFD", "com.apple.flat-rtfd"),
    ("_NSPasteboardTypeRuler", "com.apple.cocoa.pasteboard.paragraph-formatting"),
    ("_NSPasteboardTypeTIFF", "public.tiff"),
    ("_NSPasteboardTypeTabularText", "public.utf8-tab-separated-values-text"),
    ("_NSFileContentsPboardType", "NSFileContentsPboardType"),
    ("_NSObliquenessAttributeName", "NSObliqueness"),
    ("_NSUnderlineColorAttributeName", "NSUnderlineColor"),
    ("_NSColorPanelColorDidChangeNotification", "NSColorPanelColorDidChangeNotification"),
    ("_NSMenuDidBeginTrackingNotification", "NSMenuDidBeginTrackingNotification"),
    ("_NSModalPanelRunLoopMode", "NSModalPanelRunLoopMode"),
    ("_NSWindowDidEnterFullScreenNotification", "NSWindowDidEnterFullScreenNotification"),
    ("_NSWindowDidExitFullScreenNotification", "NSWindowDidExitFullScreenNotification"),
    ("_NSWindowWillExitFullScreenNotification", "NSWindowWillExitFullScreenNotification"),
    ("_NSWorkspaceDidActivateApplicationNotification", "NSWorkspaceDidActivateApplicationNotification"),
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
    // Additional AppKit keys & notifications
    ("_NSAccessibilityAnnouncementKey", "AXAnnouncement"),
    ("_NSAccessibilityAnnouncementRequestedNotification", "AXAnnouncementRequested"),
    ("_NSAccessibilityGridRole", "AXGrid"),
    ("_NSAccessibilityLayoutChangedNotification", "AXLayoutChanged"),
    ("_NSAccessibilityOutlineRowSubrole", "AXOutlineRow"),
    ("_NSAccessibilityPriorityKey", "AXPriority"),
    ("_NSAccessibilityRowCollapsedNotification", "AXRowCollapsed"),
    ("_NSAccessibilityRowExpandedNotification", "AXRowExpanded"),
    ("_NSAccessibilitySelectedRowsChangedNotification", "AXSelectedRowsChanged"),
    ("_NSAppearanceNameVibrantDark", "NSAppearanceNameVibrantDark"),
    ("_NSApplicationWillTerminateNotification", "NSApplicationWillTerminateNotification"),
    ("_NSCalibratedRGBColorSpace", "NSCalibratedRGBColorSpace"),
    ("_NSCollectionElementKindSectionHeader", "UICollectionElementKindSectionHeader"),
    ("_NSControlTextDidChangeNotification", "NSControlTextDidChangeNotification"),
    ("_NSDraggingImageComponentIconKey", "icon"),
    ("_NSFontFaceAttribute", "NSFontFaceAttribute"),
    ("_NSFontFamilyAttribute", "NSFontFamilyAttribute"),
    ("_NSFontSizeAttribute", "NSFontSizeAttribute"),
    ("_NSImageNameComputer", "NSComputer"),
    ("_NSPasteboardURLReadingContentsConformToTypesKey", "NSPasteboardURLReadingContentsConformToTypesKey"),
    ("_NSPasteboardURLReadingFileURLsOnlyKey", "NSPasteboardURLReadingFileURLsOnlyKey"),
    ("_NSPopUpButtonCellWillPopUpNotification", "NSPopUpButtonCellWillPopUpNotification"),
    ("_NSScrollViewDidEndLiveScrollNotification", "NSScrollViewDidEndLiveScrollNotification"),
    ("_NSScrollViewDidLiveScrollNotification", "NSScrollViewDidLiveScrollNotification"),
    ("_NSShadowAttributeName", "NSShadow"),
    ("_NSStrikethroughColorAttributeName", "NSStrikethroughColor"),
    ("_NSTableViewSelectionDidChangeNotification", "NSTableViewSelectionDidChangeNotification"),
    ("_NSTextDidChangeNotification", "NSTextDidChangeNotification"),
    ("_NSTextMovementUserInfoKey", "NSTextMovement"),
    ("_NSToolTipAttributeName", "NSToolTip"),
    ("_NSViewBoundsDidChangeNotification", "NSViewBoundsDidChangeNotification"),
    ("_NSWorkspaceDesktopImageFillColorKey", "NSWorkspaceDesktopImageFillColorKey"),
    ("_NSWorkspaceDesktopImageScalingKey", "NSWorkspaceDesktopImageScalingKey"),
    ("_NSWorkspaceDidMountNotification", "NSWorkspaceDidMountNotification"),
    ("_NSWorkspaceDidUnmountNotification", "NSWorkspaceDidUnmountNotification"),
    // Additional Foundation keys, domains & notifications
    ("_NSAppleScriptErrorMessage", "NSAppleScriptErrorMessage"),
    ("_NSAppleScriptErrorNumber", "NSAppleScriptErrorNumber"),
    ("_NSAppleScriptErrorRange", "NSAppleScriptErrorRange"),
    ("_NSDebugDescriptionErrorKey", "NSDebugDescription"),
    ("_NSFileCreationDate", "NSFileCreationDate"),
    ("_NSFileGroupOwnerAccountID", "NSFileGroupOwnerAccountID"),
    ("_NSFileGroupOwnerAccountName", "NSFileGroupOwnerAccountName"),
    ("_NSFileHandleNotificationDataItem", "NSFileHandleNotificationDataItem"),
    ("_NSFileHandleReadToEndOfFileCompletionNotification", "NSFileHandleReadToEndOfFileCompletionNotification"),
    ("_NSFileModificationDate", "NSFileModificationDate"),
    ("_NSFileOwnerAccountID", "NSFileOwnerAccountID"),
    ("_NSFileOwnerAccountName", "NSFileOwnerAccountName"),
    ("_NSFilePathErrorKey", "NSFilePath"),
    ("_NSFilePosixPermissions", "NSFilePosixPermissions"),
    ("_NSFileSize", "NSFileSize"),
    ("_NSFileType", "NSFileType"),
    ("_NSFileTypeDirectory", "NSFileTypeDirectory"),
    ("_NSFileTypeRegular", "NSFileTypeRegular"),
    ("_NSKeyValueChangeKindKey", "kind"),
    ("_NSKeyValueChangeNotificationIsPriorKey", "notificationIsPrior"),
    ("_NSKeyValueChangeOldKey", "old"),
    ("_NSKeyedArchiveRootObjectKey", "root"),
    ("_NSLocalizedFailureReasonErrorKey", "NSLocalizedFailureReason"),
    ("_NSLocalizedRecoveryOptionsErrorKey", "NSLocalizedRecoveryOptions"),
    ("_NSLocalizedRecoverySuggestionErrorKey", "NSLocalizedRecoverySuggestion"),
    ("_NSPOSIXErrorDomain", "NSPOSIXErrorDomain"),
    ("_NSProgressFileOperationKindCopying", "NSProgressFileOperationKindCopying"),
    ("_NSProgressKindFile", "NSProgressKindFile"),
    ("_NSTaskDidTerminateNotification", "NSTaskDidTerminateNotification"),
    ("_NSURLErrorDomain", "NSURLErrorDomain"),
    ("_NSURLErrorFailingURLErrorKey", "NSErrorFailingURLKey"),
    ("_NSUnderlyingErrorKey", "NSUnderlyingError"),
    ("_NSUndoManagerDidRedoChangeNotification", "NSUndoManagerDidRedoChangeNotification"),
    ("_NSUndoManagerDidUndoChangeNotification", "NSUndoManagerDidUndoChangeNotification"),
    ("_NSUndoManagerWillCloseUndoGroupNotification", "NSUndoManagerWillCloseUndoGroupNotification"),
    // CoreFoundation exceptions, runloop modes & NSURL resource keys
    ("_NSGenericException", "NSGenericException"),
    ("_NSInternalInconsistencyException", "NSInternalInconsistencyException"),
    ("_NSRangeException", "NSRangeException"),
    ("_NSRunLoopCommonModes", "kCFRunLoopCommonModes"),
    ("_NSURLContentModificationDateKey", "NSURLContentModificationDateKey"),
    ("_NSURLEffectiveIconKey", "NSURLEffectiveIconKey"),
    ("_NSURLIsAliasFileKey", "NSURLIsAliasFileKey"),
    ("_NSURLIsDirectoryKey", "NSURLIsDirectoryKey"),
    ("_NSURLIsRegularFileKey", "NSURLIsRegularFileKey"),
    ("_NSURLTotalFileSizeKey", "NSURLTotalFileSizeKey"),
    ("_NSURLVolumeIdentifierKey", "NSURLVolumeIdentifierKey"),
    // AVFoundation keys
    ("_AVCaptureSessionPresetHigh", "AVCaptureSessionPresetHigh"),
    ("_AVFormatIDKey", "AVFormatIDKey"),
    ("_AVLinearPCMBitDepthKey", "AVLinearPCMBitDepthKey"),
    ("_AVLinearPCMIsBigEndianKey", "AVLinearPCMIsBigEndianKey"),
    ("_AVLinearPCMIsFloatKey", "AVLinearPCMIsFloatKey"),
    ("_AVLinearPCMIsNonInterleaved", "AVLinearPCMIsNonInterleaved"),
    ("_AVMetadataCommonKeyAlbumName", "albumName"),
    ("_AVMetadataCommonKeyArtist", "artist"),
    ("_AVMetadataCommonKeyCopyrights", "copyrights"),
    ("_AVMetadataCommonKeyPublisher", "publisher"),
    ("_AVMetadataCommonKeyTitle", "title"),
    ("_AVNumberOfChannelsKey", "AVNumberOfChannelsKey"),
    ("_AVSampleRateKey", "AVSampleRateKey"),
    ("_AVURLAssetPreferPreciseDurationAndTimingKey", "AVURLAssetPreferPreciseDurationAndTimingKey"),
    // CoreMIDI keys
    ("_kMIDIPropertyAdvanceScheduleTimeMuSec", "advanceScheduleTimeMuSec"),
    ("_kMIDIPropertyDriverOwner", "driverOwner"),
    ("_kMIDIPropertyImage", "image"),
    ("_kMIDIPropertyMaxSysExSpeed", "maxSysExSpeed"),
    ("_kMIDIPropertyModel", "model"),
    ("_kMIDIPropertyOffline", "offline"),
    ("_kMIDIPropertyPrivate", "private"),
    ("_kMIDIPropertySingleRealtimeEntity", "singleRealtimeEntity"),
    // CoreMedia keys
    ("_kCMFormatDescriptionExtension_ContainsAlphaChannel", "ContainsAlphaChannel"),
    ("_kCMSampleAttachmentKey_DependsOnOthers", "DependsOnOthers"),
    // CoreImage keys
    ("_kCIAttributeFilterDisplayName", "CIAttributeFilterDisplayName"),
    ("_kCIContextWorkingColorSpace", "working_color_space"),
    ("_kCIImageApplyOrientationProperty", "kCIImageApplyOrientationProperty"),
    ("_kCIImageColorSpace", "kCIImageColorSpace"),
    ("_kCIInputBackgroundImageKey", "inputBackgroundImage"),
    ("_kCIInputBrightnessKey", "inputBrightness"),
    ("_kCIInputContrastKey", "inputContrast"),
    ("_kCIInputImageKey", "inputImage"),
    // DiskArbitration keys
    ("_kDADiskDescriptionDeviceModelKey", "DADeviceModel"),
    ("_kDADiskDescriptionDevicePathKey", "DADevicePath"),
    ("_kDADiskDescriptionDeviceVendorKey", "DADeviceVendor"),
    ("_kDADiskDescriptionMatchVolumeMountable", "DAVolumeMountable"),
    ("_kDADiskDescriptionMediaWritableKey", "DAMediaWritable"),
    // QuartzCore keys
    ("_kCACornerCurveCircular", "circular"),
    ("_kCAGravityCenter", "center"),
    ("_kCAGravityResize", "resize"),
    ("_kCAMediaTimingFunctionDefault", "default"),
    ("_kCAMediaTimingFunctionEaseIn", "easeIn"),
    ("_kCAMediaTimingFunctionEaseInEaseOut", "easeInEaseOut"),
    // CoreVideo keys
    ("_kCVImageBufferPixelAspectRatioHorizontalSpacingKey", "HorizontalSpacing"),
    ("_kCVImageBufferPixelAspectRatioKey", "CVPixelAspectRatio"),
    ("_kCVImageBufferPixelAspectRatioVerticalSpacingKey", "VerticalSpacing"),
    ("_kCVPixelBufferCGBitmapContextCompatibilityKey", "CGBitmapContextCompatibility"),
    ("_kCVPixelBufferMetalCompatibilityKey", "MetalCompatibility"),
    ("_kCVPixelBufferOpenGLCompatibilityKey", "OpenGLCompatibility"),
    // CFNetwork SSL keys
    ("_kCFStreamSSLAllowsAnyRoot", "kCFStreamSSLAllowsAnyRoot"),
    ("_kCFStreamSSLAllowsExpiredCertificates", "kCFStreamSSLAllowsExpiredCertificates"),
    ("_kCFStreamSSLAllowsExpiredRoots", "kCFStreamSSLAllowsExpiredRoots"),
    ("_kCFStreamSSLCertificates", "kCFStreamSSLCertificates"),
    ("_kCFStreamSSLIsServer", "kCFStreamSSLIsServer"),
    ("_kCFStreamSSLLevel", "kCFStreamSSLLevel"),
    ("_kCFStreamSSLPeerName", "kCFStreamSSLPeerName"),
    ("_kCFStreamSSLValidatesCertificateChain", "kCFStreamSSLValidatesCertificateChain"),
    // ImageIO, CoreServices, ServiceManagement, MetalKit, Metal, IOSurface, Security keys
    ("_kCGImagePropertyOrientation", "Orientation"),
    ("_kUTTypeApplication", "com.apple.application"),
    ("_kUTTypePNG", "public.png"),
    ("_kSMDomainSystemLaunchd", "kSMDomainSystemLaunchd"),
    ("_kSMDomainUserLaunchd", "kSMDomainUserLaunchd"),
    ("_MTKTextureLoaderOptionGenerateMipmaps", "MTKTextureLoaderOptionGenerateMipmaps"),
    ("_MTKTextureLoaderOptionSRGB", "MTKTextureLoaderOptionSRGB"),
    ("_MTLDeviceWasAddedNotification", "MTLDeviceWasAddedNotification"),
    ("_kIOSurfaceIsGlobal", "IOSurfaceIsGlobal"),
    ("_kSecKeyAlgorithmRSAEncryptionRaw", "algid:encrypt:RSA:raw"),
    // OSAKit keys
    ("_OSAScriptErrorMessageKey", "OSAScriptErrorMessage"),
    ("_OSAScriptErrorRangeKey", "OSAScriptErrorRange"),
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
    s.insert(
        "_NSViewNoIntrinsicMetric",
        (&raw const NS_VIEW_NO_INTRINSIC_METRIC) as usize,
    );
    s.insert(
        "_NSEdgeInsetsZero",
        (&raw const NS_EDGE_INSETS_ZERO) as usize,
    );
    s.insert(
        "_kCIFormatBGRA8",
        (&raw const K_CI_FORMAT_BGRA8) as usize,
    );
    s.insert(
        "_TransformProcessType",
        transform_process_type as *const () as usize,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cf::{cf_array_get_count, cf_release};

    const EXPECTED_SYMBOLS: [&str; 182] = [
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
        // AppKit Accessibility (57)
        "_NSAccessibilityApplicationRole",
        "_NSAccessibilityAttributedStringForRangeParameterizedAttribute",
        "_NSAccessibilityBoundsForRangeParameterizedAttribute",
        "_NSAccessibilityButtonRole",
        "_NSAccessibilityCellRole",
        "_NSAccessibilityCheckBoxRole",
        "_NSAccessibilityChildrenAttribute",
        "_NSAccessibilityColorWellRole",
        "_NSAccessibilityColumnRole",
        "_NSAccessibilityComboBoxRole",
        "_NSAccessibilityDecrementAction",
        "_NSAccessibilityFocusedAttribute",
        "_NSAccessibilityFocusedUIElementChangedNotification",
        "_NSAccessibilityGroupRole",
        "_NSAccessibilityGrowAreaRole",
        "_NSAccessibilityImageRole",
        "_NSAccessibilityIncrementAction",
        "_NSAccessibilityIncrementorRole",
        "_NSAccessibilityLineForIndexParameterizedAttribute",
        "_NSAccessibilityLinkRole",
        "_NSAccessibilityListRole",
        "_NSAccessibilityMenuBarRole",
        "_NSAccessibilityMenuButtonRole",
        "_NSAccessibilityMenuItemRole",
        "_NSAccessibilityMenuRole",
        "_NSAccessibilityOutlineRole",
        "_NSAccessibilityPopUpButtonRole",
        "_NSAccessibilityPressAction",
        "_NSAccessibilityProgressIndicatorRole",
        "_NSAccessibilityRadioButtonRole",
        "_NSAccessibilityRaiseAction",
        "_NSAccessibilityRangeForLineParameterizedAttribute",
        "_NSAccessibilityRangeForPositionParameterizedAttribute",
        "_NSAccessibilityRowRole",
        "_NSAccessibilityScrollBarRole",
        "_NSAccessibilitySearchFieldSubrole",
        "_NSAccessibilitySecureTextFieldSubrole",
        "_NSAccessibilitySelectedTextChangedNotification",
        "_NSAccessibilitySelectedTextRangeAttribute",
        "_NSAccessibilityShowMenuAction",
        "_NSAccessibilitySliderRole",
        "_NSAccessibilitySplitGroupRole",
        "_NSAccessibilitySplitterRole",
        "_NSAccessibilityStaticTextRole",
        "_NSAccessibilityStringForRangeParameterizedAttribute",
        "_NSAccessibilityStyleRangeForIndexParameterizedAttribute",
        "_NSAccessibilityTableRole",
        "_NSAccessibilityTextAreaRole",
        "_NSAccessibilityTextFieldRole",
        "_NSAccessibilityTitleChangedNotification",
        "_NSAccessibilityToolbarRole",
        "_NSAccessibilityUIElementDestroyedNotification",
        "_NSAccessibilityUnknownRole",
        "_NSAccessibilityValueAttribute",
        "_NSAccessibilityValueChangedNotification",
        "_NSAccessibilityValueIndicatorRole",
        "_NSAccessibilityWindowRole",
        // AppKit Pasteboard / Text / Image / Notification / RunLoop (19)
        "_NSImageNameApplicationIcon",
        "_NSPasteboardTypeColor",
        "_NSPasteboardTypeFont",
        "_NSPasteboardTypeMultipleTextSelection",
        "_NSPasteboardTypePDF",
        "_NSPasteboardTypeRTFD",
        "_NSPasteboardTypeRuler",
        "_NSPasteboardTypeTIFF",
        "_NSPasteboardTypeTabularText",
        "_NSFileContentsPboardType",
        "_NSObliquenessAttributeName",
        "_NSUnderlineColorAttributeName",
        "_NSColorPanelColorDidChangeNotification",
        "_NSMenuDidBeginTrackingNotification",
        "_NSModalPanelRunLoopMode",
        "_NSWindowDidEnterFullScreenNotification",
        "_NSWindowDidExitFullScreenNotification",
        "_NSWindowWillExitFullScreenNotification",
        "_NSWorkspaceDidActivateApplicationNotification",
    ];

    #[test]
    fn all_182_symbols_registered_and_nonzero() {
        let mut syms = HashMap::new();
        register_symbols(&mut syms);

        assert!(syms.len() >= EXPECTED_SYMBOLS.len());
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
