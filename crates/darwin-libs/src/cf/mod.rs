//! Minimal `CoreFoundation.framework` object runtime (CFString, CFData, CFArray, CFDictionary, CFNumber, CFUUID, CFAbsoluteTime).

use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int, c_ulong, c_void};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::ThreadId;
use std::time::{Duration, Instant};


mod bundle_url;
mod collections;
mod containers_stream;
mod core_types;
mod coreservices_security;
pub mod ext;
pub mod fsevents;
mod plist_prefs;
mod runloop;

#[cfg(test)]
mod tests;

pub use bundle_url::*;
pub use collections::*;
pub use core_types::*;
pub use coreservices_security::*;
pub use plist_prefs::*;
pub use runloop::*;

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }
    reg!("___CFConstantStringClassReference", &raw const CF_CONSTANT_STRING_CLASS_REF);
    reg!("_kCFAllocatorDefault", &raw const K_CF_ALLOCATOR_DEFAULT);
    reg!("_kCFAllocatorSystemDefault", &raw const K_CF_ALLOCATOR_SYSTEM_DEFAULT);
    reg!("_kCFAllocatorNull", &raw const K_CF_ALLOCATOR_NULL);
    reg!("_kCFAllocatorMalloc", &raw const K_CF_ALLOCATOR_MALLOC);
    reg!("_kCFAllocatorMallocZone", &raw const K_CF_ALLOCATOR_MALLOC_ZONE);
    reg!("_CFAllocatorCreate", cf_return_null);
    reg!("__CFIsObjC", cf_return_zero_isize);
    reg!("__CFCopySystemVersionDictionary", cf_copy_system_version_dictionary);
    reg!("__CFCopyServerVersionDictionary", cf_copy_system_version_dictionary);
    reg!("_kCFRunLoopCommonModes", &raw const K_CF_RUN_LOOP_COMMON_MODES);
    reg!("_kCFRunLoopDefaultMode", &raw const K_CF_RUN_LOOP_DEFAULT_MODE);
    reg!("_kCFBundleNameKey", &raw const K_CF_BUNDLE_NAME_KEY);
    reg!("_kCFBundleIdentifierKey", &raw const K_CF_BUNDLE_IDENTIFIER_KEY);
    reg!("_kCFBundleExecutableKey", &raw const K_CF_BUNDLE_EXECUTABLE_KEY);
    reg!("_kCFBundleVersionKey", &raw const K_CF_BUNDLE_VERSION_KEY);
    reg!("_kCFBooleanTrue", &raw const K_CF_BOOLEAN_TRUE);
    reg!("_kCFBooleanFalse", &raw const K_CF_BOOLEAN_FALSE);
    reg!("___kCFBooleanTrue", &raw const CF_BOOLEAN_TRUE_OBJ);
    reg!("___kCFBooleanFalse", &raw const CF_BOOLEAN_FALSE_OBJ);

    reg!("_CFRetain", cf_retain);
    reg!("_CFRelease", cf_release);
    reg!("_CFGetRetainCount", cf_get_retain_count);
    reg!("_CFEqual", cf_equal);
    reg!("_CFGetTypeID", cf_get_type_id);
    reg!("_CFStringGetTypeID", cf_string_get_type_id);
    reg!("_CFDataGetTypeID", cf_data_get_type_id);
    reg!("_CFArrayGetTypeID", cf_array_get_type_id);
    reg!("_CFDictionaryGetTypeID", cf_dictionary_get_type_id);
    reg!("_CFBooleanGetTypeID", cf_boolean_get_type_id);
    reg!("_CFBooleanGetValue", cf_boolean_get_value);
    reg!("_CFNumberGetTypeID", cf_number_get_type_id);
    reg!("_CFUUIDGetTypeID", cf_uuid_get_type_id);
    reg!("_CFURLGetTypeID", cf_url_get_type_id);
    reg!("_CFUUIDGetConstantUUIDWithBytes", cf_uuid_get_constant_uuid_with_bytes);
    reg!("_CFUUIDCreateFromUUIDBytes", cf_uuid_create_from_uuid_bytes);
    reg!("_CFRunLoopGetCurrent", cf_run_loop_get_current);
    reg!("_CFRunLoopGetMain", cf_run_loop_get_main);
    reg!("_CFRunLoopAddCommonMode", cf_run_loop_noop);
    reg!("_CFRunLoopAddObserver", cf_run_loop_add_observer);
    reg!("_CFRunLoopAddSource", cf_run_loop_add_source);
    reg!("_CFRunLoopAddTimer", cf_run_loop_add_timer);
    reg!("_CFRunLoopRemoveTimer", cf_run_loop_remove_timer);
    reg!("_CFRunLoopContainsObserver", cf_run_loop_contains_observer);
    reg!("_CFRunLoopObserverCreate", cf_run_loop_observer_create);
    reg!("_CFRunLoopObserverCreateWithHandler", cf_run_loop_observer_create_with_handler);
    reg!("_CFRunLoopObserverInvalidate", cf_run_loop_observer_invalidate);
    reg!("_CFRunLoopObserverIsValid", cf_run_loop_observer_is_valid);
    reg!("_CFRunLoopObserverGetActivities", cf_run_loop_observer_get_activities);
    reg!("_CFRunLoopObserverGetOrder", cf_run_loop_observer_get_order);
    reg!("_CFRunLoopObserverDoesRepeat", cf_run_loop_observer_does_repeat);
    reg!("_CFRunLoopPerformBlock", cf_run_loop_perform_block);
    reg!("_CFRunLoopRemoveSource", cf_run_loop_remove_source);
    reg!("_CFRunLoopRun", cf_run_loop_run);
    reg!("_CFRunLoopRunInMode", cf_run_loop_run_in_mode_abi);
    reg!("_CFRunLoopSourceCreate", cf_run_loop_source_create);
    reg!("_CFRunLoopSourceInvalidate", cf_run_loop_source_invalidate);
    reg!("_CFRunLoopSourceSignal", cf_run_loop_source_signal);
    reg!("_CFRunLoopStop", cf_run_loop_stop);
    reg!("_CFRunLoopTimerCreate", cf_run_loop_timer_create);
    reg!("_CFRunLoopTimerCreateWithHandler", cf_run_loop_timer_create_with_handler);
    reg!("_CFRunLoopTimerGetInterval", cf_run_loop_timer_get_interval);
    reg!("_CFRunLoopTimerInvalidate", cf_run_loop_timer_invalidate);
    reg!("_CFRunLoopTimerSetNextFireDate", cf_run_loop_timer_set_next_fire_date);
    reg!("_CFRunLoopWakeUp", cf_run_loop_wake_up);
    reg!("_CFSocketCreateRunLoopSource", cf_socket_create_run_loop_source);
    reg!("_CFSocketCreateWithNative", cf_socket_create_with_native);
    reg!("_CFSocketDisableCallBacks", cf_socket_disable_callbacks);
    reg!("_CFSocketEnableCallBacks", cf_socket_enable_callbacks);
    reg!("_CFSocketGetNative", cf_socket_get_native);
    reg!("_CFSocketGetSocketFlags", cf_socket_get_socket_flags);
    reg!("_CFSocketInvalidate", cf_socket_invalidate);
    reg!("_CFSocketIsValid", cf_socket_is_valid);
    reg!("_CFSocketSetSocketFlags", cf_socket_set_socket_flags);
    reg!("_CFURLCreateWithFileSystemPath", cf_url_create_with_file_system_path);
    reg!("_CFPreferencesCopyAppValue", cf_preferences_copy_app_value);
    reg!("_CFPreferencesSetAppValue", cf_preferences_set_app_value);
    reg!("_CFPreferencesAppSynchronize", cf_preferences_app_synchronize);
    reg!("_CFPreferencesGetAppIntegerValue", cf_preferences_get_app_integer_value);
    reg!("_CFPreferencesGetAppBooleanValue", cf_preferences_get_app_boolean_value);
    reg!("_CFPreferencesCopyValue", cf_preferences_copy_value);
    reg!("_CFPreferencesCopyKeyList", cf_preferences_copy_key_list);
    reg!("_CFPreferencesSetValue", cf_preferences_set_value);
    reg!("_CFPreferencesSetMultiple", cf_preferences_set_multiple);
    reg!("_CFPreferencesSynchronize", cf_preferences_synchronize);
    reg!("_CFLocaleCopyDisplayNameForPropertyValue", cf_return_null);
    reg!("_CFArrayCreateMutable", cf_array_create_mutable);
    reg!("_CFAbsoluteTimeGetCurrent", cf_absolute_time_get_current);
    reg!("_CFStringCreateWithCString", cf_string_create_with_cstring);
    reg!("_CFStringCreateWithCStringNoCopy", cf_string_create_with_cstring);
    reg!("_CFStringCreateCopy", cf_string_create_copy);
    reg!("_CFStringGetLength", cf_string_get_length);
    reg!("_CFStringGetMaximumSizeForEncoding", cf_string_get_maximum_size_for_encoding);
    reg!("_CFStringGetCString", cf_string_get_cstring);
    reg!("_CFStringGetCStringPtr", cf_string_get_cstring_ptr);
    reg!("_CFStringCreateWithCharacters", cf_string_create_with_characters);
    reg!("_CFStringCreateWithCharactersNoCopy", cf_string_create_with_characters);
    reg!("_CFStringGetCharacters", cf_string_get_characters);
    reg!("_CFStringGetCharactersPtr", cf_string_get_characters_ptr);
    reg!("_CFStringCreateWithBytes", cf_string_create_with_bytes);
    reg!("_CFStringCreateWithBytesNoCopy", cf_string_create_with_bytes);
    reg!("_CFStringGetBytes", cf_string_get_bytes);
    reg!("_CFStringCreateWithFileSystemRepresentation", cf_string_create_with_fs_rep);
    reg!("_CFStringGetFileSystemRepresentation", cf_string_get_fs_rep);
    reg!("_CFStringCreateMutable", cf_string_create_mutable);
    reg!("_CFStringCreateMutableCopy", cf_string_create_mutable_copy);
    reg!("_CFStringAppend", cf_string_append);
    reg!("_CFStringInsert", cf_string_insert);
    reg!("_CFStringCompare", cf_string_compare);
    reg!("_CFStringCompareWithOptions", cf_string_compare_with_options);
    reg!("_CFStringHasSuffix", cf_string_has_suffix);
    reg!("_CFStringGetSystemEncoding", cf_string_get_system_encoding);
    reg!("_CFStringNormalize", cf_string_normalize);
    reg!("_CFCopyDescription", cf_copy_description);
    reg!("_CFCopyTypeIDDescription", cf_copy_type_id_description);
    reg!("_CFDateGetTypeID", cf_date_get_type_id);
    reg!("_CFDateCreate", cf_date_create);
    reg!("_CFDateGetAbsoluteTime", cf_date_get_absolute_time);
    reg!("_CFNotificationCenterGetLocalCenter", cf_notification_center_get);
    reg!("_CFNotificationCenterGetDistributedCenter", cf_notification_center_get);
    reg!("_CFNotificationCenterAddObserver", cf_run_loop_noop);
    reg!("_CFNotificationCenterRemoveEveryObserver", cf_run_loop_noop);
    reg!("_CFRunLoopCopyCurrentMode", cf_run_loop_copy_current_mode);
    reg!("_CFRunLoopRemoveObserver", cf_run_loop_remove_observer);
    reg!("_CFRunLoopTimerSetTolerance", cf_run_loop_noop);
    reg!("_CFMachPortInvalidate", cf_run_loop_noop);
    reg!("_CFMachPortCreateRunLoopSource", cf_run_loop_create_obj);
    reg!("_CFPropertyListCreateData", cf_property_list_create_data);
    reg!("_CFPropertyListCreateWithData", cf_property_list_create_with_data);
    reg!("_CFPropertyListCreateFromXMLData", cf_return_null);
    reg!("_CFLocaleCopyCurrent", cf_locale_copy_current);
    reg!("_CFLocaleGetSystem", cf_locale_copy_current);
    reg!("_CFLocaleGetIdentifier", cf_locale_get_identifier);
    reg!("_CFLocaleGetValue", cf_locale_get_value);
    reg!("_CFLocaleCopyPreferredLanguages", cf_locale_copy_preferred_languages);
    reg!("_CFTimeZoneCopySystem", cf_timezone_copy_system);
    reg!("_CFTimeZoneCopyDefault", cf_timezone_copy_system);
    reg!("_CFTimeZoneGetName", cf_timezone_get_name);
    reg!("_CFNumberFormatterCreate", cf_return_null);
    reg!("_CFNumberFormatterCopyProperty", cf_return_null);
    reg!("_CFNumberFormatterSetProperty", cf_run_loop_noop);
    reg!("_CFNumberFormatterGetFormat", cf_return_null);
    reg!("_CFNumberFormatterCreateStringWithValue", cf_number_formatter_create_string_with_value);
    reg!("_CFNumberFormatterCreateStringWithNumber", cf_empty_string);
    reg!("_CFDateFormatterCreate", cf_return_null);
    reg!("_CFDateFormatterGetFormat", cf_return_null);
    reg!("_CFDateFormatterCopyProperty", cf_return_null);
    reg!("_CFDateFormatterCreateStringWithDate", cf_empty_string);
    reg!("_CFCalendarCreateWithIdentifier", cf_return_null);
    reg!("_CFCalendarCopyCurrent", cf_return_null);
    reg!("_CFCalendarGetFirstWeekday", cf_return_one_isize);
    reg!("_CFBundleGetMainBundle", cf_bundle_get_main_bundle);
    reg!("_CFBundleCreate", cf_bundle_create);
    reg!("_CFBundleLoadExecutable", cf_bundle_load_executable);
    reg!("_CFBundleIsExecutableLoaded", cf_bundle_is_executable_loaded);
    reg!("_CFBundleUnloadExecutable", cf_run_loop_noop);
    reg!("_CFBundleGetFunctionPointerForName", cf_bundle_get_function_pointer_for_name);
    reg!("_CFBundleGetDataPointerForName", cf_bundle_get_function_pointer_for_name);
    reg!("_CFBundleGetBundleWithIdentifier", cf_bundle_get_bundle_with_identifier);
    reg!("_CFBundleGetIdentifier", cf_bundle_get_identifier);
    reg!("_CFBundleGetPlugIn", cf_plugin_get_bundle);
    reg!("_CFPlugInCreate", cf_bundle_create);
    reg!("_CFPlugInGetBundle", cf_plugin_get_bundle);
    reg!("_CFPlugInFindFactoriesForPlugInTypeInPlugIn", cf_plugin_find_factories);
    reg!("_CFPlugInInstanceCreate", cf_return_null);

    // CoreServices UnicodeUtilities / FSEvents / DNSService
    reg!("_LocaleRefFromLocaleString", locale_ref_from_locale_string);
    reg!("_UCCreateCollator", uc_create_collator);
    reg!("_UCCompareText", uc_compare_text);
    reg!("_UCCompareTextDefault", uc_compare_text);
    reg!("_UCDisposeCollator", uc_dispose_collator);
    reg!("_UCKeyTranslate", uc_key_translate);
    reg!("_FSEventStreamCreate", fsevents::fs_event_stream_create);
    reg!("_FSEventStreamScheduleWithRunLoop", fsevents::fs_event_stream_schedule);
    reg!("_FSEventStreamSetDispatchQueue", fsevents::fs_event_stream_set_dispatch_queue);
    reg!("_FSEventStreamStart", fsevents::fs_event_stream_start);
    reg!("_FSEventStreamStop", fsevents::fs_event_stream_stop);
    reg!("_FSEventStreamInvalidate", fsevents::fs_event_stream_invalidate);
    reg!("_FSEventStreamRelease", fsevents::fs_event_stream_release);
    reg!("_FSEventStreamFlushSync", fsevents::fs_event_stream_flush_sync);
    reg!("_CFBundleCopyBundleURL", cf_bundle_copy_bundle_url);
    reg!("_CFBundleCopyBuiltInPlugInsURL", cf_bundle_copy_builtin_plugins_url);
    reg!("_CFBundleCopyExecutableURL", cf_bundle_copy_executable_url);
    reg!("_CFBundleCopyResourcesDirectoryURL", cf_bundle_copy_resources_url);
    reg!("_CFBundleCopyResourceURL", cf_return_null);
    reg!("_CFBundleCopyInfoDictionaryForURL", cf_bundle_copy_info_dictionary_in_directory);
    reg!("_CFBundleCopyInfoDictionaryInDirectory", cf_bundle_copy_info_dictionary_in_directory);
    reg!("_CFBundleGetPackageInfoInDirectory", cf_return_zero_u8);
    reg!("_CFBundleGetInfoDictionary", cf_bundle_get_info_dictionary);
    reg!("_CFBundleGetValueForInfoDictionaryKey", cf_bundle_get_value_for_info_key);
    reg!("_CFURLCopyAbsoluteURL", cf_url_copy_absolute_url);
    reg!("_CFURLCopyFileSystemPath", cf_url_copy_file_system_path);
    reg!("_CFURLGetFileSystemRepresentation", cf_url_get_file_system_representation);
    reg!("_CFURLCreateFromFileSystemRepresentation", cf_url_create_from_fs_rep);
    reg!("_CFURLCreateWithString", cf_url_create_with_string);
    reg!("_CFURLGetString", cf_url_get_string);
    reg!("_CFURLCopyScheme", cf_url_copy_scheme);
    reg!("_CFURLCopyHostName", cf_url_copy_host_name);
    reg!("_CFURLGetPortNumber", cf_url_get_port_number);
    reg!("_CFURLCopyPath", cf_url_copy_path);
    reg!("_CFURLCopyQueryString", cf_url_copy_query_string);
    reg!("_CFURLCopyFragment", cf_url_copy_fragment);
    reg!("_CFURLCopyResourcePropertiesForKeys", cf_return_null);
    reg!("_CFURLCopyResourcePropertyForKey", cf_return_zero_u8);
    reg!("_CFURLCreateBookmarkDataFromFile", cf_return_null);
    reg!("_CFURLCreateByResolvingBookmarkData", cf_return_null);
    reg!("_CFURLEnumeratorCreateForMountedVolumes", cf_url_enumerator_create_for_mounted_volumes);
    reg!("_CFURLEnumeratorGetNextURL", cf_url_enumerator_get_next_url);
    reg!("_CFDataCreate", cf_data_create);
    reg!("_CFDataCreateWithBytesNoCopy", cf_data_create_with_bytes_nocopy);
    reg!("_CFDataCreateMutable", cf_data_create_mutable);
    reg!("_CFDataAppendBytes", cf_data_append_bytes);
    reg!("_CFDataReplaceBytes", cf_data_replace_bytes);
    reg!("_CFDataGetLength", cf_data_get_length);
    reg!("_CFDataGetBytePtr", cf_data_get_byte_ptr);
    reg!("_CFDataGetBytes", cf_data_get_bytes);
    reg!("_CFDataGetMutableBytePtr", cf_data_get_mutable_byte_ptr);
    reg!("_CFArrayCreate", cf_array_create);
    reg!("_CFArrayGetCount", cf_array_get_count);
    reg!("_CFArrayGetValueAtIndex", cf_array_get_value_at_index);
    reg!("_CFArrayAppendValue", cf_array_append_value);
    reg!("_CFArrayAppendArray", cf_array_append_array);
    reg!("_CFArrayContainsValue", cf_array_contains_value);
    reg!("_CFDictionaryCreate", cf_dictionary_create);
    reg!("_CFDictionaryCreateMutable", cf_dictionary_create_mutable);
    reg!("_CFDictionarySetValue", cf_dictionary_set_value);
    reg!("_CFDictionaryAddValue", cf_dictionary_add_value);
    reg!("_CFDictionaryGetKeysAndValues", cf_dictionary_get_keys_and_values);
    reg!("_CFDictionaryGetValue", cf_dictionary_get_value);
    reg!("_CFDictionaryContainsKey", cf_dictionary_contains_key);
    reg!("_CFDictionaryGetCount", cf_dictionary_get_count);
    reg!("_CFDictionaryRemoveValue", cf_dictionary_remove_value);
    reg!("_CFDictionaryGetValueIfPresent", cf_dictionary_get_value_if_present);
    reg!("_CFDictionaryApplyFunction", cf_dictionary_apply_function);
    reg!("_kCFTypeDictionaryKeyCallBacks", &raw const K_CF_TYPE_DICT_KEY_CBS);
    reg!("_kCFTypeDictionaryValueCallBacks", &raw const K_CF_TYPE_DICT_VAL_CBS);
    reg!("_kCFTypeArrayCallBacks", &raw const K_CF_TYPE_ARRAY_CBS);
    reg!("_CFNumberCreate", cf_number_create);
    reg!("_CFNumberGetValue", cf_number_get_value);
    reg!("_CFNumberIsFloatType", cf_number_is_float_type);
    reg!("_CFNumberGetType", cf_number_get_type);
    reg!("_CFUUIDCreate", cf_uuid_create);
    reg!("_CFUUIDGetUUIDBytes", cf_uuid_get_uuid_bytes);
    reg!("_CFUUIDCreateString", cf_uuid_create_string);
    reg!("_CFAllocatorAllocate", cf_allocator_allocate);
    reg!("_CFAllocatorDeallocate", cf_allocator_deallocate);
    reg!("_CFArrayExchangeValuesAtIndices", cf_array_exchange_values_at_indices);
    reg!("_CFStringCreateWithFormat", cf_string_create_with_format);
    reg!("_CFMessagePortCreateLocal", cf_run_loop_create_obj);
    reg!("_CFMessagePortCreateRemote", cf_return_null);
    reg!("_CFMessagePortInvalidate", cf_run_loop_noop);
    reg!("_CFMessagePortIsValid", cf_return_zero_isize);
    reg!("_CFMessagePortSendRequest", cf_message_port_send_request);
    reg!("_CFMessagePortSetDispatchQueue", cf_run_loop_noop);
    reg!("_LSCopyApplicationURLsForURL", cf_return_null);
    reg!("_UTCreateStringForOSType", ut_create_string_for_ostype);
    // Security (Authorization, SecureTransport SSL, SecCode/SecItem/SecKey)
    reg!("_AuthorizationRightGet", auth_right_get);
    reg!("_AuthorizationRightSet", cf_return_param_err);
    reg!("_SSLCreateContext", ssl_create_context);
    reg!("_SSLClose", cf_return_zero_isize);
    reg!("_SSLCopyPeerTrust", ssl_copy_peer_trust);
    reg!("_SSLGetBufferedReadSize", ssl_get_buffered_read_size);
    reg!("_SSLHandshake", cf_return_param_err);
    reg!("_SSLRead", ssl_read_write);
    reg!("_SSLWrite", ssl_read_write);
    reg!("_SSLSetALPNProtocols", cf_return_zero_isize);
    reg!("_SSLSetCertificate", cf_return_zero_isize);
    reg!("_SSLSetConnection", cf_return_zero_isize);
    reg!("_SSLSetDiffieHellmanParams", cf_return_zero_isize);
    reg!("_SSLSetEnabledCiphers", cf_return_zero_isize);
    reg!("_SSLSetIOFuncs", cf_return_zero_isize);
    reg!("_SSLSetPeerDomainName", cf_return_zero_isize);
    reg!("_SSLSetPeerID", cf_return_zero_isize);
    reg!("_SSLSetProtocolVersionMax", cf_return_zero_isize);
    reg!("_SSLSetProtocolVersionMin", cf_return_zero_isize);
    reg!("_SSLSetSessionOption", cf_return_zero_isize);
    reg!("_SecCodeCopyDesignatedRequirement", sec_out_ptr_arg3_err);
    reg!("_SecCodeCopySigningInformation", sec_out_ptr_arg3_err);
    reg!("_SecRequirementCopyString", sec_out_ptr_arg3_err);
    reg!("_SecItemImport", sec_item_import);
    reg!("_SecKeyCreateDecryptedData", sec_key_create_decrypted_data);
    // DiskArbitration
    reg!("_DAApprovalSessionCreate", cf_run_loop_create_obj);
    reg!("_DAApprovalSessionScheduleWithRunLoop", cf_run_loop_noop);
    reg!("_DAApprovalSessionUnscheduleFromRunLoop", cf_run_loop_noop);
    reg!("_DADiskCopyDescription", cf_return_null);
    reg!("_DADiskCopyWholeDisk", cf_return_null);
    reg!("_DADiskCreateFromVolumePath", cf_return_null);
    reg!("_DADissenterCreate", cf_run_loop_create_obj);
    reg!("_DARegisterDiskEjectApprovalCallback", cf_run_loop_noop);
    reg!("_DARegisterDiskUnmountApprovalCallback", cf_run_loop_noop);
    reg!("_DAUnregisterApprovalCallback", cf_run_loop_noop);
    // ServiceManagement
    reg!("_SMJobRemove", sm_job_noop);
    reg!("_SMJobSubmit", sm_job_noop);
    reg!("_kCFAbsoluteTimeIntervalSince1970", &raw const K_CF_ABSOLUTE_TIME_INTERVAL_SINCE_1970);

    // FSEvents, SystemConfiguration, CFNetwork, LaunchServices & UTType shims
    reg!("_FSEventsGetCurrentEventId", fs_events_get_current_event_id);
    reg!("_FSEventStreamGetLatestEventId", cf_return_zero_isize);
    reg!("__CSCheckFixDisable", cf_run_loop_noop);
    reg!("__LSSetApplicationLaunchServicesServerConnectionStatus", cf_return_zero_isize);
    reg!("_LSOpenFromURLSpec", cf_return_zero_isize);
    reg!("_LSSharedFileListCreate", cf_return_null);
    reg!("_LSSharedFileListCopySnapshot", cf_return_null);
    reg!("_LSSharedFileListInsertItemURL", cf_return_null);
    reg!("_LSSharedFileListItemCopyProperty", cf_return_null);
    reg!("_LSSharedFileListItemCopyResolvedURL", cf_return_param_err);
    reg!("_LSSharedFileListItemRemove", cf_return_zero_isize);
    reg!("_MDItemCreate", cf_return_null);
    reg!("_UCGetCollationKey", cf_return_zero_isize);
    reg!("_UCCompareCollationKeys", cf_return_zero_isize);
    reg!("_SCDynamicStoreCreate", cf_run_loop_create_obj);
    reg!("_SCDynamicStoreCreateRunLoopSource", cf_run_loop_create_obj);
    reg!("_SCDynamicStoreSetNotificationKeys", cf_return_one_isize);
    reg!("_SCDynamicStoreSetDispatchQueue", cf_return_one_isize);
    reg!("_SCDynamicStoreCopyConsoleUser", sc_dynamic_store_copy_console_user);
    reg!("_SCDynamicStoreCopyComputerName", sc_dynamic_store_copy_computer_name);
    reg!("_SCDynamicStoreCopyValue", cf_return_null);
    reg!("_SCDynamicStoreCopyProxies", cf_network_copy_system_proxy_settings);
    reg!("_SCDynamicStoreKeyCreateNetworkGlobalEntity", sc_dynamic_store_key_create_network_global_entity);
    reg!("_SCDynamicStoreKeyCreateProxies", sc_dynamic_store_key_create_proxies);
    reg!("_SCError", cf_return_zero_isize);
    reg!("_SCErrorString", sc_error_string);
    reg!("_SCNetworkReachabilityCreateWithAddress", cf_run_loop_create_obj);
    reg!("_SCNetworkReachabilityCreateWithAddressPair", cf_run_loop_create_obj);
    reg!("_SCNetworkReachabilityCreateWithName", cf_run_loop_create_obj);
    reg!("_SCNetworkReachabilityGetFlags", sc_network_reachability_get_flags);
    reg!("_SCNetworkReachabilitySetCallback", cf_return_one_isize);
    reg!("_SCNetworkReachabilitySetDispatchQueue", cf_return_one_isize);
    reg!("_SCNetworkReachabilityScheduleWithRunLoop", cf_return_one_isize);
    reg!("_SCNetworkReachabilityUnscheduleFromRunLoop", cf_return_one_isize);
    reg!("_CFArrayCreateCopy", cf_array_create_copy);
    reg!("_CFArrayCreateMutableCopy", cf_array_create_mutable_copy);
    reg!("_CFArrayInsertValueAtIndex", cf_array_insert_value_at_index);
    reg!("_CFArrayRemoveValueAtIndex", cf_array_remove_value_at_index);
    reg!("_CFArrayRemoveAllValues", cf_array_remove_all_values);
    reg!("_CFArrayReplaceValues", cf_array_replace_values);
    reg!("_CFArrayApplyFunction", cf_array_apply_function);
    reg!("_kCFTypeSetCallBacks", &raw const K_CF_TYPE_SET_CBS);
    reg!("_CFSetGetTypeID", cf_set_get_type_id);
    reg!("_CFSetCreate", cf_set_create);
    reg!("_CFSetCreateMutable", cf_set_create_mutable);
    reg!("_CFSetAddValue", cf_set_add_value);
    reg!("_CFSetContainsValue", cf_set_contains_value);
    reg!("_CFSetGetCount", cf_set_get_count);
    reg!("_CFSetGetValues", cf_set_get_values);
    reg!("_CFErrorGetTypeID", cf_error_get_type_id);
    reg!("_CFNullGetTypeID", cf_null_get_type_id);
    reg!("_CFBagGetTypeID", cf_bag_get_type_id);
    reg!("_CFErrorCreate", cf_error_create);
    reg!("_CFErrorGetCode", cf_error_get_code);
    reg!("_CFErrorGetDomain", cf_error_get_domain);
    reg!("_CFErrorCopyDescription", cf_error_copy_description);
    reg!("_CFErrorCopyUserInfo", cf_error_copy_user_info);
    reg!("_CFStringReplaceAll", cf_string_replace_all);
    reg!("_CFStringGetCharacterAtIndex", cf_string_get_character_at_index);
    reg!("_CFStringGetMaximumSizeOfFileSystemRepresentation", cf_string_get_max_fs_rep_size);
    reg!("_CFStringFindWithOptions", cf_string_find_with_options);
    reg!("_CFStringIsHyphenationAvailableForLocale", cf_return_zero_u8);
    reg!("_CFStringGetHyphenationLocationBeforeIndex", cf_return_neg_one_isize);
    reg!("_CFURLCreateWithBytes", cf_url_create_with_bytes);
    reg!("_CFBundleGetPackageInfo", cf_bundle_get_package_info);
    reg!("_CFLocaleCreate", cf_locale_create);
    reg!("_CFCharacterSetGetPredefined", cf_run_loop_create_obj);
    reg!("_CFCharacterSetCreateMutable", cf_run_loop_create_obj);
    reg!("_CFCharacterSetCreateBitmapRepresentation", cf_run_loop_create_obj);
    reg!("_CFCharacterSetAddCharactersInRange", cf_run_loop_noop);
    reg!("_CFCharacterSetAddCharactersInString", cf_run_loop_noop);
    reg!("_CFCharacterSetUnion", cf_run_loop_noop);
    reg!("_CFCharacterSetIsLongCharacterMember", cf_return_zero_u8);
    reg!("_CFNetworkCopySystemProxySettings", cf_network_copy_system_proxy_settings);
    reg!("_CFNetworkCopyProxiesForURL", cf_plugin_find_factories);
    reg!("_CFNetworkExecuteProxyAutoConfigurationURL", cf_return_null);
    reg!("_LSCopyDefaultApplicationURLForURL", cf_return_null);
    // `_UTTypeCreatePreferredIdentifierForTag` and `_UTTypeConformsTo` are provided by `frameworks::net_sec_real`.
    reg!("_SecTrustSettingsCopyCertificates", sec_trust_settings_copy_certificates);
    reg!("_SecTrustSettingsCopyTrustSettings", sec_trust_settings_copy_trust_settings);
    reg!("_SecItemCopyMatching", sec_item_copy_matching);
    reg!("_SecItemAdd", sec_item_add);
    reg!("_SecItemDelete", sec_item_delete);
    reg!("_SecCertificateCreateWithData", sec_certificate_create_with_data);
    reg!("_SecCertificateCopyData", sec_certificate_copy_data);
    reg!("_SecCertificateGetTypeID", sec_certificate_get_type_id);
    reg!("_SecCertificateGetCLHandle", cf_return_zero_isize);
    reg!(
        "_SecCertificateCopyNormalizedIssuerSequence",
        sec_certificate_copy_normalized_issuer_sequence
    );
    reg!("_SecCertificateGetData", sec_certificate_get_data);
    reg!("_SecPolicyCopyProperties", sec_policy_copy_properties);
    reg!("_SecPolicyGetTypeID", sec_policy_get_type_id);
    reg!("_SecPolicyCreateBasicX509", cf_run_loop_create_obj);
    reg!("_SecPolicyCreateSSL", cf_run_loop_create_obj);
    reg!("_SecPolicyCreateRevocation", cf_run_loop_create_obj);
    reg!("_SecTrustCreateWithCertificates", sec_trust_create_with_certificates);
    reg!("_SecTrustSetAnchorCertificates", sec_return_success);
    reg!("_SecTrustSetAnchorCertificatesOnly", sec_return_success);
    reg!("_SecTrustSetKeychains", sec_return_success);
    reg!("_SecTrustSetOCSPResponse", sec_return_success);
    reg!("_SecTrustSetParameters", sec_return_success);
    reg!("_SecTrustSetSignedCertificateTimestamps", sec_return_success);
    reg!("_SecTrustEvaluate", sec_trust_evaluate);
    reg!("_SecTrustEvaluateWithError", sec_trust_evaluate_with_error);
    reg!("_SecTrustGetResult", sec_trust_get_result);
    reg!("_SecTrustGetCssmResultCode", sec_trust_get_cssm_result_code);
    reg!("_SecTrustCopyCertificateChain", sec_trust_copy_certificate_chain);
    reg!("_SecKeychainAddCallback", sec_return_success);
    reg!("_SecKeychainRemoveCallback", sec_return_success);
    reg!("_SecKeychainSetUserInteractionAllowed", sec_return_success);
    reg!(
        "_SecKeychainGetUserInteractionAllowed",
        sec_keychain_get_user_interaction_allowed
    );
    reg!("_SecKeychainCopyDefault", sec_keychain_copy_default);
    reg!("_SecKeychainCopyDomainDefault", sec_keychain_copy_domain_default);
    reg!("_SecKeychainGetTypeID", sec_keychain_get_type_id);
    reg!("_SecKeychainItemGetTypeID", sec_keychain_item_get_type_id);
    reg!("_SecKeychainCopySearchList", sec_keychain_copy_search_list);
    reg!("_SecKeychainOpen", sec_keychain_open);
    reg!("_SecKeychainFindGenericPassword", sec_keychain_find_generic_password);
    reg!("_SecKeychainAddGenericPassword", sec_keychain_add_generic_password);
    reg!(
        "_SecKeychainItemModifyAttributesAndData",
        sec_keychain_item_modify_attributes_and_data
    );
    reg!("_SecKeychainItemDelete", sec_keychain_item_delete);
    reg!("_SecKeychainItemFreeContent", sec_keychain_item_free_content);
    reg!("_SecItemUpdate", sec_return_success);
    reg!("_SecTaskCreateFromSelf", cf_run_loop_create_obj);
    reg!("_SecTaskCopySigningIdentifier", sec_task_copy_signing_identifier);
    reg!("_SecTaskCopyValueForEntitlement", sec_clear_err_return_null_3);
    reg!("_SecTaskGetCodeSignStatus", cf_return_zero_isize);
    reg!("_SecAccessControlGetTypeID", sec_access_control_get_type_id);
    reg!("_SecAccessControlCreateWithFlags", cf_run_loop_create_obj);
    reg!("_SecKeyGetTypeID", sec_key_get_type_id);
    reg!("_SecKeyIsAlgorithmSupported", cf_return_zero_u8);
    // `_SecKeyCreateRandomKey`, `_SecKeyCopyPublicKey`, `_SecKeyCreateSignature` are provided by `frameworks::net_sec_real`.
    reg!("_SecKeyCopyExternalRepresentation", sec_clear_err_return_null_2);
    reg!("_SecIdentityCopyCertificate", sec_return_item_not_found);
    reg!("_SecIdentityCopyPrivateKey", sec_return_item_not_found);
    reg!("_SecIdentitySearchCreate", sec_return_item_not_found);
    reg!("_SecIdentitySearchCopyNext", sec_return_item_not_found);
    reg!("_SecIdentityCopyPreferred", cf_return_null);
    reg!("_AuthorizationCreate", sec_authorization_denied);
    reg!("_AuthorizationCopyRights", sec_authorization_denied);
    reg!("_AuthorizationExecuteWithPrivileges", sec_authorization_denied);
    reg!("_AuthorizationFree", sec_return_success);
    reg!("_CSSM_CL_CertCache", sec_return_success);
    reg!("_CSSM_CL_CertAbortCache", sec_return_success);
    reg!("_CSSM_CL_CertAbortQuery", sec_return_success);
    reg!("_CSSM_CL_CertGetFirstCachedFieldValue", cssm_cl_fail);
    reg!("_CSSM_CL_FreeFieldValue", sec_return_success);
    reg!("_CSSMOID_ECDSA_WithSHA1", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_MD2WithRSA", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_MD4WithRSA", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_MD5WithRSA", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_SHA1WithDSA", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_SHA1WithDSA_CMS", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_SHA1WithDSA_JDK", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_SHA1WithRSA", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_SHA1WithRSA_OIW", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_X509V1SerialNumber", &raw const CSSM_OID_STUB);
    reg!("_CSSMOID_X509V1SignatureAlgorithm", &raw const CSSM_OID_STUB);

    const CF_STRING_KEYS: &[(&str, &str)] = &[
        ("_kCGColorSpaceSRGB", "kCGColorSpaceSRGB"),
        ("_kCGColorSpaceExtendedLinearSRGB", "kCGColorSpaceExtendedLinearSRGB"),
        ("_kCTFontAttributeName", "NSFont"),
        ("_kCTForegroundColorAttributeName", "CTForegroundColor"),
        ("_kCFLocaleLanguageCode", "kCFLocaleLanguageCodeKey"),
        ("_kCFLocaleCountryCode", "kCFLocaleCountryCodeKey"),
        ("_kCFLocaleScriptCode", "kCFLocaleScriptCodeKey"),
        ("_kCFLocaleDecimalSeparator", "kCFLocaleDecimalSeparatorKey"),
        ("_kCFLocaleGroupingSeparator", "kCFLocaleGroupingSeparatorKey"),
        ("_kCFLocaleCurrencySymbol", "kCFLocaleCurrencySymbolKey"),
        ("_kCFLocaleCurrencyCode", "kCFLocaleCurrencyCodeKey"),
        ("_kCFLocaleMeasurementSystem", "kCFLocaleMeasurementSystemKey"),
        ("_kCFLocaleQuotationBeginDelimiterKey", "kCFLocaleQuotationBeginDelimiterKey"),
        ("_kCFLocaleQuotationEndDelimiterKey", "kCFLocaleQuotationEndDelimiterKey"),
        ("_kCFLocaleAlternateQuotationBeginDelimiterKey", "kCFLocaleAlternateQuotationBeginDelimiterKey"),
        ("_kCFLocaleAlternateQuotationEndDelimiterKey", "kCFLocaleAlternateQuotationEndDelimiterKey"),
        ("_kCFPreferencesAnyApplication", "kCFPreferencesAnyApplication"),
        ("_kCFPreferencesCurrentApplication", "kCFPreferencesCurrentApplication"),
        ("_kCFPreferencesAnyHost", "kCFPreferencesAnyHost"),
        ("_kCFPreferencesAnyUser", "kCFPreferencesAnyUser"),
        ("_kCFPreferencesCurrentHost", "kCFPreferencesCurrentHost"),
        ("_kCFPreferencesCurrentUser", "kCFPreferencesCurrentUser"),
        ("_kCFURLIsAliasFileKey", "NSURLIsAliasFileKey"),
        ("_kCFURLIsHiddenKey", "NSURLIsHiddenKey"),
        ("_kCFURLIsPackageKey", "NSURLIsPackageKey"),
        ("_kCFURLLocalizedNameKey", "NSURLLocalizedNameKey"),
        ("_kCFURLNameKey", "NSURLNameKey"),
        ("_kCFURLVolumeAvailableCapacityKey", "NSURLVolumeAvailableCapacityKey"),
        ("_kCFURLVolumeTotalCapacityKey", "NSURLVolumeTotalCapacityKey"),
        ("_kCFURLVolumeURLKey", "NSURLVolumeURLKey"),
        ("_kUTTagClassFilenameExtension", "public.filename-extension"),
        ("_kUTTypeBundle", "com.apple.bundle"),
        ("_kUTTypeFileURL", "public.file-url"),
        ("_kUTTypeInkText", "com.apple.ink.text"),
        ("_kUTTypeTIFF", "public.tiff"),
        ("_kUTTypeVCard", "public.vcard"),
        ("_NSPasteboardNameDrag", "Apple CFPasteboard drag"),
        ("_NSPasteboardNameGeneral", "Apple CFPasteboard general"),
        ("_NSDragPboard", "Apple CFPasteboard drag"),
        ("_NSGeneralPboard", "Apple CFPasteboard general"),
        ("_kCFDateFormatterAMSymbol", "AMSymbol"),
        ("_kCFDateFormatterPMSymbol", "PMSymbol"),
        ("_kCFDateFormatterMonthSymbols", "monthSymbols"),
        ("_kCFDateFormatterShortMonthSymbols", "shortMonthSymbols"),
        ("_kCFDateFormatterStandaloneMonthSymbols", "standaloneMonthSymbols"),
        ("_kCFDateFormatterShortStandaloneMonthSymbols", "shortStandaloneMonthSymbols"),
        ("_kCFDateFormatterVeryShortMonthSymbols", "veryShortMonthSymbols"),
        ("_kCFDateFormatterVeryShortStandaloneMonthSymbols", "veryShortStandaloneMonthSymbols"),
        ("_kCFDateFormatterWeekdaySymbols", "weekdaySymbols"),
        ("_kCFDateFormatterShortWeekdaySymbols", "shortWeekdaySymbols"),
        ("_kCFDateFormatterStandaloneWeekdaySymbols", "standaloneWeekdaySymbols"),
        ("_kCFDateFormatterShortStandaloneWeekdaySymbols", "shortStandaloneWeekdaySymbols"),
        ("_kCFDateFormatterVeryShortWeekdaySymbols", "veryShortWeekdaySymbols"),
        ("_kCFDateFormatterVeryShortStandaloneWeekdaySymbols", "veryShortStandaloneWeekdaySymbols"),
        ("_kCFNumberFormatterCurrencySymbol", "currencySymbol"),
        ("_kCFNetworkProxiesExceptionsList", "ExceptionsList"),
        ("_kCFNetworkProxiesExcludeSimpleHostnames", "ExcludeSimpleHostnames"),
        ("_kCFNetworkProxiesFTPEnable", "FTPEnable"),
        ("_kCFNetworkProxiesFTPPort", "FTPPort"),
        ("_kCFNetworkProxiesFTPProxy", "FTPProxy"),
        ("_kCFNetworkProxiesHTTPEnable", "HTTPEnable"),
        ("_kCFNetworkProxiesHTTPPort", "HTTPPort"),
        ("_kCFNetworkProxiesHTTPProxy", "HTTPProxy"),
        ("_kCFNetworkProxiesHTTPSEnable", "HTTPSEnable"),
        ("_kCFNetworkProxiesHTTPSPort", "HTTPSPort"),
        ("_kCFNetworkProxiesHTTPSProxy", "HTTPSProxy"),
        ("_kCFNetworkProxiesProxyAutoConfigEnable", "ProxyAutoConfigEnable"),
        ("_kCFNetworkProxiesProxyAutoConfigURLString", "ProxyAutoConfigURLString"),
        ("_kCFNetworkProxiesSOCKSEnable", "SOCKSEnable"),
        ("_kCFNetworkProxiesSOCKSPort", "SOCKSPort"),
        ("_kCFNetworkProxiesSOCKSProxy", "SOCKSProxy"),
        ("_kCFProxyHostNameKey", "kCFProxyHostNameKey"),
        ("_kCFProxyPasswordKey", "kCFProxyPasswordKey"),
        ("_kCFProxyPortNumberKey", "kCFProxyPortNumberKey"),
        ("_kCFProxyTypeFTP", "kCFProxyTypeFTP"),
        ("_kCFProxyTypeHTTP", "kCFProxyTypeHTTP"),
        ("_kCFProxyTypeHTTPS", "kCFProxyTypeHTTPS"),
        ("_kCFProxyTypeKey", "kCFProxyTypeKey"),
        ("_kCFProxyTypeNone", "kCFProxyTypeNone"),
        ("_kCFProxyTypeSOCKS", "kCFProxyTypeSOCKS"),
        ("_kCFProxyUsernameKey", "kCFProxyUsernameKey"),
        ("_NSWindowDidBecomeKeyNotification", "NSWindowDidBecomeKeyNotification"),
        ("_NSWindowDidResignKeyNotification", "NSWindowDidResignKeyNotification"),
        ("_NSWindowDidBecomeMainNotification", "NSWindowDidBecomeMainNotification"),
        ("_NSWindowDidResignMainNotification", "NSWindowDidResignMainNotification"),
        ("_NSWindowWillCloseNotification", "NSWindowWillCloseNotification"),
        ("_NSWindowDidResizeNotification", "NSWindowDidResizeNotification"),
        ("_NSWindowDidMoveNotification", "NSWindowDidMoveNotification"),
        ("_NSWindowDidChangeScreenNotification", "NSWindowDidChangeScreenNotification"),
        ("_NSWindowDidChangeBackingPropertiesNotification", "NSWindowDidChangeBackingPropertiesNotification"),
        ("_NSApplicationDidFinishLaunchingNotification", "NSApplicationDidFinishLaunchingNotification"),
        ("_NSApplicationWillBecomeActiveNotification", "NSApplicationWillBecomeActiveNotification"),
        ("_NSApplicationDidBecomeActiveNotification", "NSApplicationDidBecomeActiveNotification"),
        ("_NSApplicationWillResignActiveNotification", "NSApplicationWillResignActiveNotification"),
        ("_NSApplicationDidResignActiveNotification", "NSApplicationDidResignActiveNotification"),
        ("_NSViewFrameDidChangeNotification", "NSViewFrameDidChangeNotification"),
        ("_kSecAttrAccount", "acct"),
        ("_kSecAttrProtocol", "ptcl"),
        ("_kSecAttrProtocolFTPProxy", "ftpx"),
        ("_kSecAttrProtocolHTTPProxy", "htpx"),
        ("_kSecAttrProtocolHTTPSProxy", "htsx"),
        ("_kSecAttrServer", "srvr"),
        ("_kSecAttrService", "svce"),
        ("_kSecClass", "class"),
        ("_kSecClassInternetPassword", "inet"),
        ("_kSecPolicyAppleSSL", "1.2.840.113635.100.1.3"),
        ("_kSecPolicyClient", "client"),
        ("_kSecPolicyOid", "SecPolicyOid"),
        ("_kSecReturnAttributes", "r_Attributes"),
        ("_kSecReturnData", "r_Data"),
        ("_kSecValueData", "v_Data"),
        ("_kCAFilterLinear", "linear"),
        ("_kCAFilterNearest", "nearest"),
        ("_kCAGravityTopLeft", "topLeft"),
        ("_kCATransactionDisableActions", "disableActions"),
        ("_kIOSurfacePlaneBytesPerElement", "IOSurfacePlaneBytesPerElement"),
        ("_kIOSurfacePlaneBytesPerRow", "IOSurfacePlaneBytesPerRow"),
        ("_kIOSurfacePlaneHeight", "IOSurfacePlaneHeight"),
        ("_kIOSurfacePlaneInfo", "IOSurfacePlaneInfo"),
        ("_kIOSurfacePlaneOffset", "IOSurfacePlaneOffset"),
        ("_kIOSurfacePlaneSize", "IOSurfacePlaneSize"),
        ("_kIOSurfacePlaneWidth", "IOSurfacePlaneWidth"),
        ("_kCGColorSpaceDisplayP3", "kCGColorSpaceDisplayP3"),
        ("_kCGColorSpaceExtendedSRGB", "kCGColorSpaceExtendedSRGB"),
        ("_kCGColorSpaceGenericRGB", "kCGColorSpaceGenericRGB"),
        ("_kCGColorSpaceITUR_2100_HLG", "kCGColorSpaceITUR_2100_HLG"),
        ("_kCGColorSpaceITUR_2100_PQ", "kCGColorSpaceITUR_2100_PQ"),
        ("_kCGDisplayStreamShowCursor", "kCGDisplayStreamShowCursor"),
        ("_kCGWindowBounds", "kCGWindowBounds"),
        ("_kCGWindowIsOnscreen", "kCGWindowIsOnscreen"),
        ("_kCGWindowLayer", "kCGWindowLayer"),
        ("_kCGWindowName", "kCGWindowName"),
        ("_kCGWindowNumber", "kCGWindowNumber"),
        ("_kCGWindowOwnerName", "kCGWindowOwnerName"),
        ("_kCGWindowOwnerPID", "kCGWindowOwnerPID"),
        ("_kSCDynamicStoreDomainState", "State:"),
        ("_kSCEntNetIPv4", "IPv4"),
        ("_kSCEntNetIPv6", "IPv6"),
        ("_kSCEntNetInterface", "Interface"),
        ("_kSCPropNetProxiesExceptionsList", "ExceptionsList"),
        ("_kSCPropNetProxiesExcludeSimpleHostnames", "ExcludeSimpleHostnames"),
        ("_kSCPropNetProxiesFTPEnable", "FTPEnable"),
        ("_kSCPropNetProxiesFTPPort", "FTPPort"),
        ("_kSCPropNetProxiesFTPProxy", "FTPProxy"),
        ("_kSCPropNetProxiesHTTPEnable", "HTTPEnable"),
        ("_kSCPropNetProxiesHTTPPort", "HTTPPort"),
        ("_kSCPropNetProxiesHTTPProxy", "HTTPProxy"),
        ("_kSCPropNetProxiesHTTPSEnable", "HTTPSEnable"),
        ("_kSCPropNetProxiesHTTPSPort", "HTTPSPort"),
        ("_kSCPropNetProxiesHTTPSProxy", "HTTPSProxy"),
        ("_kSCPropNetProxiesProxyAutoConfigEnable", "ProxyAutoConfigEnable"),
        ("_kSCPropNetProxiesProxyAutoConfigURLString", "ProxyAutoConfigURLString"),
        ("_kSCPropNetProxiesProxyAutoDiscoveryEnable", "ProxyAutoDiscoveryEnable"),
        ("_kSCPropNetProxiesSOCKSEnable", "SOCKSEnable"),
        ("_kSCPropNetProxiesSOCKSPort", "SOCKSPort"),
        ("_kSCPropNetProxiesSOCKSProxy", "SOCKSProxy"),
        ("__kCFSystemVersionProductNameKey", "ProductName"),
        ("__kCFSystemVersionProductVersionKey", "ProductVersion"),
        ("__kCFSystemVersionBuildVersionKey", "ProductBuildVersion"),
        ("__kCFSystemVersionProductVersionExtraKey", "ProductVersionExtra"),
        ("_kCFErrorDescriptionKey", "NSLocalizedDescription"),
        ("_kCFErrorLocalizedDescriptionKey", "NSLocalizedDescription"),
        ("_NSDefaultRunLoopMode", "kCFRunLoopDefaultMode"),
        ("_NSCalendarIdentifierGregorian", "gregorian"),
        ("_NSLocaleCountryCode", "kCFLocaleCountryCodeKey"),
        ("_NSLocaleLanguageCode", "kCFLocaleLanguageCodeKey"),
        ("_NSCurrentLocaleDidChangeNotification", "kCFLocaleCurrentLocaleDidChangeNotification"),
        ("_NSSystemTimeZoneDidChangeNotification", "NSSystemTimeZoneDidChangeNotification"),
        ("_NSURLContentTypeKey", "NSURLContentTypeKey"),
        ("_NSURLFileSizeKey", "NSURLFileSizeKey"),
        ("_NSURLHasHiddenExtensionKey", "NSURLHasHiddenExtensionKey"),
        ("_NSURLIsExcludedFromBackupKey", "NSURLIsExcludedFromBackupKey"),
        ("_NSURLLocalizedNameKey", "NSURLLocalizedNameKey"),
        ("_NSURLQuarantinePropertiesKey", "NSURLQuarantinePropertiesKey"),
        ("_NSArgumentDomain", "NSArgumentDomain"),
        ("_NSCocoaErrorDomain", "NSCocoaErrorDomain"),
        ("_NSOSStatusErrorDomain", "NSOSStatusErrorDomain"),
        ("_NSKeyValueChangeNewKey", "new"),
        ("_NSLocalizedDescriptionKey", "NSLocalizedDescription"),
        ("_NSProcessInfoThermalStateDidChangeNotification", "NSProcessInfoThermalStateDidChangeNotification"),
        ("_kLSQuarantineDataURLKey", "LSQuarantineDataURL"),
        ("_kLSQuarantineOriginURLKey", "LSQuarantineOriginURL"),
        ("_kLSQuarantineTypeKey", "LSQuarantineType"),
        ("_kLSQuarantineTypeOtherDownload", "LSQuarantineTypeOtherDownload"),
        ("_kLSQuarantineTypeWebDownload", "LSQuarantineTypeWebDownload"),
        ("_kMDItemWhereFroms", "kMDItemWhereFroms"),
        ("_kLSSharedFileListLoginItemHidden", "com.apple.LSSharedFileList.LoginItemHidden"),
        ("_kLSSharedFileListSessionLoginItems", "com.apple.LSSharedFileList.SessionLoginItems"),
        ("_kLSSharedFileListItemLast", "kLSSharedFileListItemLast"),
        ("_kTISPropertyInputSourceID", "TISPropertyInputSourceID"),
        (
            "_kMACaptionAppearanceSettingsChangedNotification",
            "MACaptionAppearanceSettingsChangedNotification",
        ),
        ("_kCTFontCollectionRemoveDuplicatesOption", "NSCTFontCollectionRemoveDuplicatesOption"),
        ("_kCTFontFamilyNameKey", "NSFontFamilyAttribute"),
        ("_kCTFontFormatAttribute", "NSCTFontFormatAttribute"),
        (
            "_kCTFontManagerRegisteredFontsChangedNotification",
            "CTFontManagerRegisteredFontsChangedNotification",
        ),
        ("_kCTFontVariationAttribute", "NSCTFontVariationAttribute"),
        ("_kCTFontVariationAxisDefaultValueKey", "NSCTFontVariationAxisDefaultValue"),
        ("_kCTFontVariationAxisIdentifierKey", "NSCTFontVariationAxisIdentifier"),
        ("_kCTFontVariationAxisMaximumValueKey", "NSCTFontVariationAxisMaximumValue"),
        ("_kCTFontVariationAxisMinimumValueKey", "NSCTFontVariationAxisMinimumValue"),
        ("_kCTFontWidthTrait", "NSCTFontWidthTrait"),
        ("_kSecAttrAccessControl", "accc"),
        ("_kSecAttrAccessGroup", "agrp"),
        ("_kSecAttrAccessibleWhenUnlockedThisDeviceOnly", "aku"),
        ("_kSecAttrApplicationLabel", "klbl"),
        ("_kSecAttrApplicationTag", "atag"),
        ("_kSecAttrCanSign", "sign"),
        ("_kSecAttrCreationDate", "cdat"),
        ("_kSecAttrIsPermanent", "perm"),
        ("_kSecAttrKeySizeInBits", "bsiz"),
        ("_kSecAttrKeyType", "type"),
        ("_kSecAttrKeyTypeECSECPrimeRandom", "73"),
        ("_kSecAttrLabel", "labl"),
        ("_kSecAttrSubject", "subj"),
        ("_kSecAttrSynchronizable", "sync"),
        ("_kSecAttrTokenID", "tkid"),
        ("_kSecAttrTokenIDSecureEnclave", "com.apple.setoken"),
        ("_kSecClassCertificate", "cert"),
        ("_kSecClassIdentity", "idnt"),
        ("_kSecClassKey", "keys"),
        ("_kSecKeyAlgorithmECDSASignatureDigestX962SHA1", "algid:sign:ECDSA:digest-X962:SHA1"),
        ("_kSecKeyAlgorithmECDSASignatureDigestX962SHA256", "algid:sign:ECDSA:digest-X962:SHA256"),
        ("_kSecKeyAlgorithmECDSASignatureDigestX962SHA384", "algid:sign:ECDSA:digest-X962:SHA384"),
        ("_kSecKeyAlgorithmECDSASignatureDigestX962SHA512", "algid:sign:ECDSA:digest-X962:SHA512"),
        ("_kSecKeyAlgorithmECDSASignatureMessageX962SHA256", "algid:sign:ECDSA:message-X962:SHA256"),
        ("_kSecKeyAlgorithmRSASignatureDigestPKCS1v15SHA1", "algid:sign:RSA:digest-PKCS1v15:SHA1"),
        ("_kSecKeyAlgorithmRSASignatureDigestPKCS1v15SHA256", "algid:sign:RSA:digest-PKCS1v15:SHA256"),
        ("_kSecKeyAlgorithmRSASignatureDigestPKCS1v15SHA384", "algid:sign:RSA:digest-PKCS1v15:SHA384"),
        ("_kSecKeyAlgorithmRSASignatureDigestPKCS1v15SHA512", "algid:sign:RSA:digest-PKCS1v15:SHA512"),
        ("_kSecKeyAlgorithmRSASignatureDigestPSSSHA256", "algid:sign:RSA:digest-PSS:SHA256"),
        ("_kSecKeyAlgorithmRSASignatureDigestPSSSHA384", "algid:sign:RSA:digest-PSS:SHA384"),
        ("_kSecKeyAlgorithmRSASignatureDigestPSSSHA512", "algid:sign:RSA:digest-PSS:SHA512"),
        ("_kSecKeyAlgorithmRSASignatureRaw", "algid:sign:RSA:raw"),
        ("_kSecMatchLimit", "m_Limit"),
        ("_kSecMatchLimitAll", "m_LimitAll"),
        ("_kSecMatchSearchList", "m_MatchSearchList"),
        ("_kSecPrivateKeyAttrs", "private"),
        ("_kSecReturnRef", "r_Ref"),
        ("_kSecUseAuthenticationContext", "u_AuthCtx"),
        ("_kSecValueRef", "v_Ref"),
        // AppKit & CoreMIDI keys/notifications
        ("_NSAppearanceNameAqua", "NSAppearanceNameAqua"),
        ("_NSAppearanceNameDarkAqua", "NSAppearanceNameDarkAqua"),
        ("_NSDocumentTypeDocumentAttribute", "DocumentType"),
        ("_NSFontSetChangedNotification", "NSFontSetChangedNotification"),
        ("_NSHTMLTextDocumentType", "NSHTML"),
        ("_NSRTFTextDocumentType", "NSRTF"),
        ("_NSWindowDidEndLiveResizeNotification", "NSWindowDidEndLiveResizeNotification"),
        ("_NSWindowWillEnterFullScreenNotification", "NSWindowWillEnterFullScreenNotification"),
        ("_NSWindowWillStartLiveResizeNotification", "NSWindowWillStartLiveResizeNotification"),
        ("_kMIDIPropertyConnectionUniqueID", "connectionUniqueID"),
        ("_kMIDIPropertyName", "name"),
    ];
    for &(sym, val) in CF_STRING_KEYS {
        s.insert(sym, leak_cf_string_cell(val));
    }

    reg!("_CFShow", cf_show);
    reg!("_CFAttributedStringGetTypeID", cf_attributed_string_get_type_id);
    reg!("_CFAttributedStringCreate", cf_attributed_string_create);
    reg!("_CFAttributedStringCreateMutable", cf_attributed_string_create_mutable);
    reg!("_CFAttributedStringReplaceString", cf_attributed_string_replace_string);
    reg!("_CFAttributedStringSetAttribute", cf_attributed_string_set_attribute);
    reg!("_CFAttributedStringGetString", cf_attributed_string_get_string);
    reg!("_CFAttributedStringGetLength", cf_attributed_string_get_length);
    containers_stream::register_symbols(s);

    darwin_gui::coregraphics::set_cf_attr_bridge(darwin_gui::coregraphics::CfAttrBridge {
        read_attr_string: read_cf_attributed_string_for_coretext,
    });
}

#[cfg(test)]
pub(crate) static MAIN_RL_TEST_LOCK: Mutex<()> = Mutex::new(());
