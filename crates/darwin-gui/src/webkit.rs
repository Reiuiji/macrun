//! Zero-dependency dynamic `webkit2gtk-4.1` bridge for macOS `WKWebView` / `WKWebViewConfiguration`.
//!
//! Loads GLib, GObject, GIO, libsoup-3.0, GTK3, JavaScriptCoreGTK-4.1, and WebKit2GTK-4.1 via
//! `dlopen` at runtime so `darwin-gui` builds cleanly without pkg-config/system `-dev` link deps
//! and degrades gracefully in headless or unit-test environments.

use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex, OnceLock};

const RTLD_LAZY: c_int = 1;
const RTLD_GLOBAL: c_int = 0x100;

const SOUP_MESSAGE_HEADERS_RESPONSE: c_int = 1;
const GTK_WINDOW_TOPLEVEL: c_int = 0;

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn pthread_self() -> usize;
}

#[repr(C)]
#[derive(Clone, Copy)]
struct GdkRGBA {
    red: f64,
    green: f64,
    blue: f64,
    alpha: f64,
}

#[repr(C)]
struct GError {
    domain: u32,
    code: c_int,
    message: *mut c_char,
}

type GDestroyNotify = unsafe extern "C" fn(*mut c_void);
type GClosureNotify = unsafe extern "C" fn(*mut c_void, *mut c_void);
type GAsyncReadyCallback = unsafe extern "C" fn(*mut c_void, *mut c_void, *mut c_void);
type SoupMessageHeadersForeachFunc =
    unsafe extern "C" fn(*const c_char, *const c_char, *mut c_void);
type WebKitUriSchemeRequestCallback = unsafe extern "C" fn(*mut c_void, *mut c_void);

struct WebKitApi {
    // GLib
    g_main_context_iteration: unsafe extern "C" fn(*mut c_void, c_int) -> c_int,
    g_malloc: unsafe extern "C" fn(usize) -> *mut c_void,
    g_free: GDestroyNotify,
    g_error_new_literal: unsafe extern "C" fn(u32, c_int, *const c_char) -> *mut GError,
    g_error_free: unsafe extern "C" fn(*mut GError),
    g_quark_from_static_string: unsafe extern "C" fn(*const c_char) -> u32,
    // GObject
    g_object_new: unsafe extern "C" fn(usize, *const c_char, ...) -> *mut c_void,
    g_object_ref: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    g_object_unref: unsafe extern "C" fn(*mut c_void),
    g_signal_connect_data: unsafe extern "C" fn(
        *mut c_void,
        *const c_char,
        *const c_void,
        *mut c_void,
        Option<GClosureNotify>,
        u32,
    ) -> usize,
    // GIO
    g_memory_input_stream_new_from_data:
        unsafe extern "C" fn(*const c_void, isize, Option<GDestroyNotify>) -> *mut c_void,
    g_input_stream_read:
        unsafe extern "C" fn(*mut c_void, *mut c_void, usize, *mut c_void, *mut *mut GError) -> isize,
    // libsoup-3.0
    soup_message_headers_new: unsafe extern "C" fn(c_int) -> *mut c_void,
    soup_message_headers_append: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char),
    soup_message_headers_foreach:
        unsafe extern "C" fn(*mut c_void, SoupMessageHeadersForeachFunc, *mut c_void),
    // GTK3
    gtk_init_check: unsafe extern "C" fn(*mut c_int, *mut *mut *mut c_char) -> c_int,
    gtk_window_new: unsafe extern "C" fn(c_int) -> *mut c_void,
    gtk_window_set_title: unsafe extern "C" fn(*mut c_void, *const c_char),
    gtk_window_set_default_size: unsafe extern "C" fn(*mut c_void, c_int, c_int),
    gtk_window_resize: unsafe extern "C" fn(*mut c_void, c_int, c_int),
    gtk_window_get_size: unsafe extern "C" fn(*mut c_void, *mut c_int, *mut c_int),
    gtk_container_add: unsafe extern "C" fn(*mut c_void, *mut c_void),
    gtk_widget_show_all: unsafe extern "C" fn(*mut c_void),
    gtk_widget_hide: unsafe extern "C" fn(*mut c_void),
    gtk_widget_destroy: unsafe extern "C" fn(*mut c_void),
    // JavaScriptCoreGTK-4.1
    jsc_value_is_string: unsafe extern "C" fn(*mut c_void) -> c_int,
    jsc_value_to_string: unsafe extern "C" fn(*mut c_void) -> *mut c_char,
    jsc_value_is_boolean: unsafe extern "C" fn(*mut c_void) -> c_int,
    jsc_value_to_boolean: unsafe extern "C" fn(*mut c_void) -> c_int,
    jsc_value_is_number: unsafe extern "C" fn(*mut c_void) -> c_int,
    jsc_value_to_double: unsafe extern "C" fn(*mut c_void) -> f64,
    jsc_value_is_null: unsafe extern "C" fn(*mut c_void) -> c_int,
    jsc_value_is_undefined: unsafe extern "C" fn(*mut c_void) -> c_int,
    jsc_value_to_json: unsafe extern "C" fn(*mut c_void, c_uint) -> *mut c_char,
    // WebKit2GTK-4.1
    webkit_web_view_get_type: unsafe extern "C" fn() -> usize,
    webkit_web_context_new: unsafe extern "C" fn() -> *mut c_void,
    webkit_web_context_new_ephemeral: unsafe extern "C" fn() -> *mut c_void,
    webkit_web_context_new_with_website_data_manager:
        unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    webkit_website_data_manager_new:
        unsafe extern "C" fn(*const c_char, ...) -> *mut c_void,
    webkit_web_context_register_uri_scheme: unsafe extern "C" fn(
        *mut c_void,
        *const c_char,
        WebKitUriSchemeRequestCallback,
        *mut c_void,
        Option<GDestroyNotify>,
    ),
    webkit_web_context_get_security_manager: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    webkit_security_manager_register_uri_scheme_as_secure:
        unsafe extern "C" fn(*mut c_void, *const c_char),
    webkit_security_manager_register_uri_scheme_as_cors_enabled:
        unsafe extern "C" fn(*mut c_void, *const c_char),
    webkit_uri_scheme_request_get_uri: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    webkit_uri_scheme_request_get_http_method: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    webkit_uri_scheme_request_get_http_headers: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    webkit_uri_scheme_request_get_http_body: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    webkit_uri_scheme_request_finish_with_response:
        unsafe extern "C" fn(*mut c_void, *mut c_void),
    webkit_uri_scheme_request_finish_error: unsafe extern "C" fn(*mut c_void, *mut GError),
    webkit_uri_scheme_response_new: unsafe extern "C" fn(*mut c_void, i64) -> *mut c_void,
    webkit_uri_scheme_response_set_status:
        unsafe extern "C" fn(*mut c_void, c_uint, *const c_char),
    webkit_uri_scheme_response_set_content_type:
        unsafe extern "C" fn(*mut c_void, *const c_char),
    webkit_uri_scheme_response_set_http_headers:
        unsafe extern "C" fn(*mut c_void, *mut c_void),
    webkit_user_content_manager_new: unsafe extern "C" fn() -> *mut c_void,
    webkit_user_content_manager_add_script: unsafe extern "C" fn(*mut c_void, *mut c_void),
    webkit_user_content_manager_register_script_message_handler:
        unsafe extern "C" fn(*mut c_void, *const c_char) -> c_int,
    webkit_user_script_new: unsafe extern "C" fn(
        *const c_char,
        c_int,
        c_int,
        *const *const c_char,
        *const *const c_char,
    ) -> *mut c_void,
    webkit_javascript_result_get_js_value: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    webkit_web_view_load_uri: unsafe extern "C" fn(*mut c_void, *const c_char),
    webkit_web_view_load_html: unsafe extern "C" fn(*mut c_void, *const c_char, *const c_char),
    webkit_web_view_evaluate_javascript: unsafe extern "C" fn(
        *mut c_void,
        *const c_char,
        isize,
        *const c_char,
        *const c_char,
        *mut c_void,
        Option<GAsyncReadyCallback>,
        *mut c_void,
    ),
    webkit_web_view_evaluate_javascript_finish:
        unsafe extern "C" fn(*mut c_void, *mut c_void, *mut *mut GError) -> *mut c_void,
    webkit_web_view_get_settings: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    webkit_settings_set_enable_developer_extras: unsafe extern "C" fn(*mut c_void, c_int),
    webkit_settings_set_user_agent: unsafe extern "C" fn(*mut c_void, *const c_char),
    webkit_web_view_set_background_color: unsafe extern "C" fn(*mut c_void, *const GdkRGBA),
    webkit_web_view_reload: unsafe extern "C" fn(*mut c_void),
    webkit_web_view_stop_loading: unsafe extern "C" fn(*mut c_void),
    webkit_web_view_go_back: unsafe extern "C" fn(*mut c_void),
    webkit_web_view_go_forward: unsafe extern "C" fn(*mut c_void),
    webkit_web_view_can_go_back: unsafe extern "C" fn(*mut c_void) -> c_int,
    webkit_web_view_can_go_forward: unsafe extern "C" fn(*mut c_void) -> c_int,
    webkit_web_view_get_uri: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    webkit_web_view_get_title: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    webkit_web_view_set_zoom_level: unsafe extern "C" fn(*mut c_void, f64),
    webkit_web_view_get_zoom_level: unsafe extern "C" fn(*mut c_void) -> f64,
    webkit_navigation_policy_decision_get_navigation_action:
        unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    webkit_navigation_action_get_request: unsafe extern "C" fn(*mut c_void) -> *mut c_void,
    webkit_uri_request_get_uri: unsafe extern "C" fn(*mut c_void) -> *const c_char,
    webkit_policy_decision_use: unsafe extern "C" fn(*mut c_void),
    webkit_policy_decision_ignore: unsafe extern "C" fn(*mut c_void),
}

unsafe impl Send for WebKitApi {}
unsafe impl Sync for WebKitApi {}

fn load_lib(name: &CStr) -> Option<*mut c_void> {
    let h = unsafe { dlopen(name.as_ptr(), RTLD_LAZY | RTLD_GLOBAL) };
    if h.is_null() { None } else { Some(h) }
}

unsafe fn sym<T: Copy>(lib: *mut c_void, name: &CStr) -> Option<T> {
    let p = unsafe { dlsym(lib, name.as_ptr()) };
    if p.is_null() {
        None
    } else {
        Some(unsafe { core::mem::transmute_copy(&p) })
    }
}

fn has_display_env() -> bool {
    let has = |k: &str| std::env::var(k).is_ok_and(|v| !v.is_empty());
    has("WAYLAND_DISPLAY") || has("DISPLAY")
}

static GTK_MAIN_THREAD: AtomicUsize = AtomicUsize::new(0);
static WK_API: OnceLock<Option<WebKitApi>> = OnceLock::new();

fn api() -> Option<&'static WebKitApi> {
    if cfg!(test) || !has_display_env() {
        return None;
    }
    WK_API
        .get_or_init(|| {
            let glib = load_lib(c"libglib-2.0.so.0")?;
            let gobj = load_lib(c"libgobject-2.0.so.0")?;
            let gio = load_lib(c"libgio-2.0.so.0")?;
            let soup = load_lib(c"libsoup-3.0.so.0")?;
            let gtk = load_lib(c"libgtk-3.so.0")?;
            let jsc = load_lib(c"libjavascriptcoregtk-4.1.so.0")?;
            let wk = load_lib(c"libwebkit2gtk-4.1.so.0")?;

            let loaded = unsafe {
                WebKitApi {
                    g_main_context_iteration: sym(glib, c"g_main_context_iteration")?,
                    g_malloc: sym(glib, c"g_malloc")?,
                    g_free: sym(glib, c"g_free")?,
                    g_error_new_literal: sym(glib, c"g_error_new_literal")?,
                    g_error_free: sym(glib, c"g_error_free")?,
                    g_quark_from_static_string: sym(glib, c"g_quark_from_static_string")?,
                    g_object_new: sym(gobj, c"g_object_new")?,
                    g_object_ref: sym(gobj, c"g_object_ref")?,
                    g_object_unref: sym(gobj, c"g_object_unref")?,
                    g_signal_connect_data: sym(gobj, c"g_signal_connect_data")?,
                    g_memory_input_stream_new_from_data: sym(
                        gio,
                        c"g_memory_input_stream_new_from_data",
                    )?,
                    g_input_stream_read: sym(gio, c"g_input_stream_read")?,
                    soup_message_headers_new: sym(soup, c"soup_message_headers_new")?,
                    soup_message_headers_append: sym(soup, c"soup_message_headers_append")?,
                    soup_message_headers_foreach: sym(soup, c"soup_message_headers_foreach")?,
                    gtk_init_check: sym(gtk, c"gtk_init_check")?,
                    gtk_window_new: sym(gtk, c"gtk_window_new")?,
                    gtk_window_set_title: sym(gtk, c"gtk_window_set_title")?,
                    gtk_window_set_default_size: sym(gtk, c"gtk_window_set_default_size")?,
                    gtk_window_resize: sym(gtk, c"gtk_window_resize")?,
                    gtk_window_get_size: sym(gtk, c"gtk_window_get_size")?,
                    gtk_container_add: sym(gtk, c"gtk_container_add")?,
                    gtk_widget_show_all: sym(gtk, c"gtk_widget_show_all")?,
                    gtk_widget_hide: sym(gtk, c"gtk_widget_hide")?,
                    gtk_widget_destroy: sym(gtk, c"gtk_widget_destroy")?,
                    jsc_value_is_string: sym(jsc, c"jsc_value_is_string")?,
                    jsc_value_to_string: sym(jsc, c"jsc_value_to_string")?,
                    jsc_value_is_boolean: sym(jsc, c"jsc_value_is_boolean")?,
                    jsc_value_to_boolean: sym(jsc, c"jsc_value_to_boolean")?,
                    jsc_value_is_number: sym(jsc, c"jsc_value_is_number")?,
                    jsc_value_to_double: sym(jsc, c"jsc_value_to_double")?,
                    jsc_value_is_null: sym(jsc, c"jsc_value_is_null")?,
                    jsc_value_is_undefined: sym(jsc, c"jsc_value_is_undefined")?,
                    jsc_value_to_json: sym(jsc, c"jsc_value_to_json")?,
                    webkit_web_view_get_type: sym(wk, c"webkit_web_view_get_type")?,
                    webkit_web_context_new: sym(wk, c"webkit_web_context_new")?,
                    webkit_web_context_new_ephemeral: sym(
                        wk,
                        c"webkit_web_context_new_ephemeral",
                    )?,
                    webkit_web_context_new_with_website_data_manager: sym(
                        wk,
                        c"webkit_web_context_new_with_website_data_manager",
                    )?,
                    webkit_website_data_manager_new: sym(wk, c"webkit_website_data_manager_new")?,
                    webkit_web_context_register_uri_scheme: sym(
                        wk,
                        c"webkit_web_context_register_uri_scheme",
                    )?,
                    webkit_web_context_get_security_manager: sym(
                        wk,
                        c"webkit_web_context_get_security_manager",
                    )?,
                    webkit_security_manager_register_uri_scheme_as_secure: sym(
                        wk,
                        c"webkit_security_manager_register_uri_scheme_as_secure",
                    )?,
                    webkit_security_manager_register_uri_scheme_as_cors_enabled: sym(
                        wk,
                        c"webkit_security_manager_register_uri_scheme_as_cors_enabled",
                    )?,
                    webkit_uri_scheme_request_get_uri: sym(
                        wk,
                        c"webkit_uri_scheme_request_get_uri",
                    )?,
                    webkit_uri_scheme_request_get_http_method: sym(
                        wk,
                        c"webkit_uri_scheme_request_get_http_method",
                    )?,
                    webkit_uri_scheme_request_get_http_headers: sym(
                        wk,
                        c"webkit_uri_scheme_request_get_http_headers",
                    )?,
                    webkit_uri_scheme_request_get_http_body: sym(
                        wk,
                        c"webkit_uri_scheme_request_get_http_body",
                    )?,
                    webkit_uri_scheme_request_finish_with_response: sym(
                        wk,
                        c"webkit_uri_scheme_request_finish_with_response",
                    )?,
                    webkit_uri_scheme_request_finish_error: sym(
                        wk,
                        c"webkit_uri_scheme_request_finish_error",
                    )?,
                    webkit_uri_scheme_response_new: sym(wk, c"webkit_uri_scheme_response_new")?,
                    webkit_uri_scheme_response_set_status: sym(
                        wk,
                        c"webkit_uri_scheme_response_set_status",
                    )?,
                    webkit_uri_scheme_response_set_content_type: sym(
                        wk,
                        c"webkit_uri_scheme_response_set_content_type",
                    )?,
                    webkit_uri_scheme_response_set_http_headers: sym(
                        wk,
                        c"webkit_uri_scheme_response_set_http_headers",
                    )?,
                    webkit_user_content_manager_new: sym(wk, c"webkit_user_content_manager_new")?,
                    webkit_user_content_manager_add_script: sym(
                        wk,
                        c"webkit_user_content_manager_add_script",
                    )?,
                    webkit_user_content_manager_register_script_message_handler: sym(
                        wk,
                        c"webkit_user_content_manager_register_script_message_handler",
                    )?,
                    webkit_user_script_new: sym(wk, c"webkit_user_script_new")?,
                    webkit_javascript_result_get_js_value: sym(
                        wk,
                        c"webkit_javascript_result_get_js_value",
                    )?,
                    webkit_web_view_load_uri: sym(wk, c"webkit_web_view_load_uri")?,
                    webkit_web_view_load_html: sym(wk, c"webkit_web_view_load_html")?,
                    webkit_web_view_evaluate_javascript: sym(
                        wk,
                        c"webkit_web_view_evaluate_javascript",
                    )?,
                    webkit_web_view_evaluate_javascript_finish: sym(
                        wk,
                        c"webkit_web_view_evaluate_javascript_finish",
                    )?,
                    webkit_web_view_get_settings: sym(wk, c"webkit_web_view_get_settings")?,
                    webkit_settings_set_enable_developer_extras: sym(
                        wk,
                        c"webkit_settings_set_enable_developer_extras",
                    )?,
                    webkit_settings_set_user_agent: sym(wk, c"webkit_settings_set_user_agent")?,
                    webkit_web_view_set_background_color: sym(
                        wk,
                        c"webkit_web_view_set_background_color",
                    )?,
                    webkit_web_view_reload: sym(wk, c"webkit_web_view_reload")?,
                    webkit_web_view_stop_loading: sym(wk, c"webkit_web_view_stop_loading")?,
                    webkit_web_view_go_back: sym(wk, c"webkit_web_view_go_back")?,
                    webkit_web_view_go_forward: sym(wk, c"webkit_web_view_go_forward")?,
                    webkit_web_view_can_go_back: sym(wk, c"webkit_web_view_can_go_back")?,
                    webkit_web_view_can_go_forward: sym(wk, c"webkit_web_view_can_go_forward")?,
                    webkit_web_view_get_uri: sym(wk, c"webkit_web_view_get_uri")?,
                    webkit_web_view_get_title: sym(wk, c"webkit_web_view_get_title")?,
                    webkit_web_view_set_zoom_level: sym(wk, c"webkit_web_view_set_zoom_level")?,
                    webkit_web_view_get_zoom_level: sym(wk, c"webkit_web_view_get_zoom_level")?,
                    webkit_navigation_policy_decision_get_navigation_action: sym(
                        wk,
                        c"webkit_navigation_policy_decision_get_navigation_action",
                    )?,
                    webkit_navigation_action_get_request: sym(
                        wk,
                        c"webkit_navigation_action_get_request",
                    )?,
                    webkit_uri_request_get_uri: sym(wk, c"webkit_uri_request_get_uri")?,
                    webkit_policy_decision_use: sym(wk, c"webkit_policy_decision_use")?,
                    webkit_policy_decision_ignore: sym(wk, c"webkit_policy_decision_ignore")?,
                }
            };

            let ok = unsafe { (loaded.gtk_init_check)(core::ptr::null_mut(), core::ptr::null_mut()) };
            if ok == 0 {
                eprintln!("[macrun-webkit] gtk_init_check failed; WebKit2GTK backend disabled");
                return None;
            }
            GTK_MAIN_THREAD.store(unsafe { pthread_self() }, Ordering::Release);
            eprintln!("[macrun-webkit] webkit2gtk-4.1 bridge initialized");
            Some(loaded)
        })
        .as_ref()
}

pub fn is_available() -> bool {
    api().is_some()
}

fn on_gtk_main_thread() -> bool {
    let main = GTK_MAIN_THREAD.load(Ordering::Acquire);
    main != 0 && main == unsafe { pthread_self() }
}

// ============================================================================
// Public Types & Callbacks
// ============================================================================

#[derive(Clone, Debug)]
pub enum WebKitJsValue {
    Null,
    Bool(bool),
    Number(f64),
    String(String),
    Json(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WebKitLoadEvent {
    Started,
    Redirected,
    Committed,
    Finished,
}

#[derive(Clone, Debug)]
pub struct WebViewUserScript {
    pub source: String,
    pub injection_time: i32, // 0 = DocumentStart, 1 = DocumentEnd
    pub for_main_frame_only: bool,
}

#[derive(Clone, Debug, Default)]
pub struct WebViewCreateConfig {
    pub width: i32,
    pub height: i32,
    pub ephemeral: bool,
    pub data_dir: Option<String>,
    pub cache_dir: Option<String>,
    pub custom_schemes: Vec<String>,
    pub user_scripts: Vec<WebViewUserScript>,
    pub script_handlers: Vec<String>,
    pub developer_extras: bool,
    pub user_agent: Option<String>,
    pub bg_rgba: Option<[f64; 4]>,
}

#[derive(Clone, Copy)]
pub struct WebKitCallbacks {
    pub on_uri_scheme_request:
        fn(usize, &str, u64, &str, &str, Vec<(String, String)>, Vec<u8>),
    pub on_script_message: fn(usize, &str, WebKitJsValue),
    pub on_load_changed: fn(usize, WebKitLoadEvent),
    pub on_decide_policy: fn(usize, &str) -> bool,
    pub on_window_resized: fn(usize, i32, i32),
    pub on_window_closed: fn(usize),
    pub on_js_eval_complete: fn(u64, Option<WebKitJsValue>, Option<String>),
}

static CALLBACKS: OnceLock<WebKitCallbacks> = OnceLock::new();

pub fn set_callbacks(cbs: WebKitCallbacks) {
    let _ = CALLBACKS.set(cbs);
}

// ============================================================================
// State Tables
// ============================================================================

struct WebViewHandle {
    gtk_win: usize,
    webview: usize,
    context: usize,
    ucm: usize,
    connected_handlers: Vec<String>,
}

static WEBVIEWS: LazyLock<Mutex<HashMap<usize, WebViewHandle>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_SCHEME_TASK_ID: AtomicU64 = AtomicU64::new(1);
static PENDING_SCHEME_TASKS: LazyLock<Mutex<HashMap<u64, usize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static IN_PUMP: AtomicBool = AtomicBool::new(false);

enum CompletedSchemeTask {
    Finish {
        task_id: u64,
        status_code: u32,
        mime_type: String,
        headers: Vec<(String, String)>,
        body: Vec<u8>,
    },
    Fail {
        task_id: u64,
        message: String,
    },
}

static COMPLETED_SCHEME_TASKS: LazyLock<Mutex<Vec<CompletedSchemeTask>>> =
    LazyLock::new(|| Mutex::new(Vec::new()));

struct SchemeCtx {
    webview_id: usize,
    scheme: String,
}

struct ScriptHandlerCtx {
    webview_id: usize,
    handler_name: String,
}

// ============================================================================
// Helper Conversions
// ============================================================================

fn read_cstr(ptr: *const c_char) -> String {
    if ptr.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(ptr) }.to_string_lossy().into_owned()
    }
}

unsafe fn jsc_value_to_rust(api: &WebKitApi, val: *mut c_void) -> WebKitJsValue {
    if val.is_null() {
        return WebKitJsValue::Null;
    }
    if unsafe { (api.jsc_value_is_null)(val) } != 0
        || unsafe { (api.jsc_value_is_undefined)(val) } != 0
    {
        return WebKitJsValue::Null;
    }
    if unsafe { (api.jsc_value_is_boolean)(val) } != 0 {
        return WebKitJsValue::Bool(unsafe { (api.jsc_value_to_boolean)(val) } != 0);
    }
    if unsafe { (api.jsc_value_is_number)(val) } != 0 {
        return WebKitJsValue::Number(unsafe { (api.jsc_value_to_double)(val) });
    }
    if unsafe { (api.jsc_value_is_string)(val) } != 0 {
        let s = unsafe { (api.jsc_value_to_string)(val) };
        let out = read_cstr(s);
        if !s.is_null() {
            unsafe { (api.g_free)(s as *mut c_void) };
        }
        return WebKitJsValue::String(out);
    }
    let j = unsafe { (api.jsc_value_to_json)(val, 0) };
    if !j.is_null() {
        let out = read_cstr(j);
        unsafe { (api.g_free)(j as *mut c_void) };
        return WebKitJsValue::Json(out);
    }
    WebKitJsValue::Null
}

fn http_reason_phrase(code: u32) -> &'static CStr {
    match code {
        100 => c"Continue",
        101 => c"Switching Protocols",
        200 => c"OK",
        201 => c"Created",
        202 => c"Accepted",
        204 => c"No Content",
        206 => c"Partial Content",
        301 => c"Moved Permanently",
        302 => c"Found",
        304 => c"Not Modified",
        307 => c"Temporary Redirect",
        308 => c"Permanent Redirect",
        400 => c"Bad Request",
        401 => c"Unauthorized",
        403 => c"Forbidden",
        404 => c"Not Found",
        405 => c"Method Not Allowed",
        500 => c"Internal Server Error",
        502 => c"Bad Gateway",
        503 => c"Service Unavailable",
        _ => c"OK",
    }
}

// ============================================================================
// C Signal Callbacks
// ============================================================================

unsafe extern "C" fn drop_scheme_ctx(data: *mut c_void) {
    if !data.is_null() {
        drop(unsafe { Box::from_raw(data as *mut SchemeCtx) });
    }
}

unsafe extern "C" fn drop_script_handler_ctx(data: *mut c_void, _closure: *mut c_void) {
    if !data.is_null() {
        drop(unsafe { Box::from_raw(data as *mut ScriptHandlerCtx) });
    }
}

unsafe extern "C" fn collect_soup_header(
    name: *const c_char,
    value: *const c_char,
    user_data: *mut c_void,
) {
    if name.is_null() || value.is_null() || user_data.is_null() {
        return;
    }
    let out = unsafe { &mut *(user_data as *mut Vec<(String, String)>) };
    out.push((read_cstr(name), read_cstr(value)));
}

unsafe extern "C" fn on_uri_scheme_request_cb(request: *mut c_void, user_data: *mut c_void) {
    let Some(api) = api() else {
        return;
    };
    if request.is_null() || user_data.is_null() {
        return;
    }
    let ctx = unsafe { &*(user_data as *const SchemeCtx) };
    unsafe { (api.g_object_ref)(request) };

    let uri = read_cstr(unsafe { (api.webkit_uri_scheme_request_get_uri)(request) });
    let method = {
        let m = read_cstr(unsafe { (api.webkit_uri_scheme_request_get_http_method)(request) });
        if m.is_empty() { "GET".to_string() } else { m }
    };

    let mut headers: Vec<(String, String)> = Vec::new();
    let soup_hdrs = unsafe { (api.webkit_uri_scheme_request_get_http_headers)(request) };
    if !soup_hdrs.is_null() {
        unsafe {
            (api.soup_message_headers_foreach)(
                soup_hdrs,
                collect_soup_header,
                (&raw mut headers) as *mut c_void,
            );
        }
    }

    let mut body = Vec::new();
    let stream = unsafe { (api.webkit_uri_scheme_request_get_http_body)(request) };
    if !stream.is_null() {
        const MAX_BODY: usize = 64 * 1024 * 1024;
        let mut buf = [0u8; 16 * 1024];
        loop {
            if body.len() >= MAX_BODY {
                break;
            }
            let want = buf.len().min(MAX_BODY - body.len());
            let mut err: *mut GError = core::ptr::null_mut();
            let n = unsafe {
                (api.g_input_stream_read)(
                    stream,
                    buf.as_mut_ptr() as *mut c_void,
                    want,
                    core::ptr::null_mut(),
                    &raw mut err,
                )
            };
            if !err.is_null() {
                unsafe { (api.g_error_free)(err) };
                break;
            }
            if n <= 0 {
                break;
            }
            body.extend_from_slice(&buf[..n as usize]);
        }
    }

    let task_id = NEXT_SCHEME_TASK_ID.fetch_add(1, Ordering::Relaxed);
    PENDING_SCHEME_TASKS
        .lock()
        .unwrap()
        .insert(task_id, request as usize);

    if let Some(cbs) = CALLBACKS.get() {
        (cbs.on_uri_scheme_request)(ctx.webview_id, &ctx.scheme, task_id, &uri, &method, headers, body);
    } else {
        fail_uri_scheme_task(task_id, "No URI scheme handler registered");
    }
}

unsafe extern "C" fn on_script_message_cb(
    _ucm: *mut c_void,
    js_result: *mut c_void,
    user_data: *mut c_void,
) {
    let Some(api) = api() else {
        return;
    };
    if js_result.is_null() || user_data.is_null() {
        return;
    }
    let ctx = unsafe { &*(user_data as *const ScriptHandlerCtx) };
    let val = unsafe { (api.webkit_javascript_result_get_js_value)(js_result) };
    let converted = unsafe { jsc_value_to_rust(api, val) };
    if let Some(cbs) = CALLBACKS.get() {
        (cbs.on_script_message)(ctx.webview_id, &ctx.handler_name, converted);
    }
}

unsafe extern "C" fn on_load_changed_cb(
    _wv: *mut c_void,
    load_event: c_int,
    user_data: *mut c_void,
) {
    let wv_id = user_data as usize;
    let ev = match load_event {
        0 => WebKitLoadEvent::Started,
        1 => WebKitLoadEvent::Redirected,
        2 => WebKitLoadEvent::Committed,
        _ => WebKitLoadEvent::Finished,
    };
    if let Some(cbs) = CALLBACKS.get() {
        (cbs.on_load_changed)(wv_id, ev);
    }
}

unsafe extern "C" fn on_decide_policy_cb(
    _wv: *mut c_void,
    decision: *mut c_void,
    decision_type: c_int,
    user_data: *mut c_void,
) -> c_int {
    let Some(api) = api() else {
        return 0;
    };
    if decision.is_null() || (decision_type != 0 && decision_type != 1) {
        return 0;
    }
    let action =
        unsafe { (api.webkit_navigation_policy_decision_get_navigation_action)(decision) };
    if action.is_null() {
        return 0;
    }
    let req = unsafe { (api.webkit_navigation_action_get_request)(action) };
    if req.is_null() {
        return 0;
    }
    let uri = read_cstr(unsafe { (api.webkit_uri_request_get_uri)(req) });
    let wv_id = user_data as usize;
    let allow = CALLBACKS
        .get()
        .map(|cbs| (cbs.on_decide_policy)(wv_id, &uri))
        .unwrap_or(true);
    if allow {
        unsafe { (api.webkit_policy_decision_use)(decision) };
    } else {
        unsafe { (api.webkit_policy_decision_ignore)(decision) };
    }
    1
}

unsafe extern "C" fn on_delete_event_cb(
    _win: *mut c_void,
    _event: *mut c_void,
    user_data: *mut c_void,
) -> c_int {
    let wv_id = user_data as usize;
    if let Some(cbs) = CALLBACKS.get() {
        (cbs.on_window_closed)(wv_id);
    }
    1 // Prevent GTK from destroying the widget without Objective-C closing it.
}

unsafe extern "C" fn on_configure_event_cb(
    win: *mut c_void,
    _event: *mut c_void,
    user_data: *mut c_void,
) -> c_int {
    let Some(api) = api() else {
        return 0;
    };
    let mut w: c_int = 0;
    let mut h: c_int = 0;
    unsafe { (api.gtk_window_get_size)(win, &raw mut w, &raw mut h) };
    if w > 0 && h > 0 {
        let wv_id = user_data as usize;
        if let Some(cbs) = CALLBACKS.get() {
            (cbs.on_window_resized)(wv_id, w, h);
        }
    }
    0
}

unsafe extern "C" fn on_js_eval_ready_cb(
    source_obj: *mut c_void,
    res: *mut c_void,
    user_data: *mut c_void,
) {
    let Some(api) = api() else {
        return;
    };
    let eval_id = user_data as usize as u64;
    let mut err: *mut GError = core::ptr::null_mut();
    let val = unsafe { (api.webkit_web_view_evaluate_javascript_finish)(source_obj, res, &raw mut err) };
    let (result, error) = if !err.is_null() {
        let msg = read_cstr(unsafe { (*err).message });
        unsafe { (api.g_error_free)(err) };
        (None, Some(msg))
    } else if !val.is_null() {
        let converted = unsafe { jsc_value_to_rust(api, val) };
        unsafe { (api.g_object_unref)(val) };
        (Some(converted), None)
    } else {
        (Some(WebKitJsValue::Null), None)
    };
    if let Some(cbs) = CALLBACKS.get() {
        (cbs.on_js_eval_complete)(eval_id, result, error);
    }
}

// ============================================================================
// Scheme Task Flushing
// ============================================================================

fn flush_completed_scheme_tasks() {
    let Some(api) = api() else {
        return;
    };
    let batch: Vec<CompletedSchemeTask> = {
        let mut q = COMPLETED_SCHEME_TASKS.lock().unwrap();
        std::mem::take(&mut *q)
    };
    for item in batch {
        match item {
            CompletedSchemeTask::Finish {
                task_id,
                status_code,
                mime_type,
                headers,
                body,
            } => {
                let Some(req_addr) = PENDING_SCHEME_TASKS.lock().unwrap().remove(&task_id) else {
                    continue;
                };
                let req = req_addr as *mut c_void;
                let stream = if body.is_empty() {
                    unsafe { (api.g_memory_input_stream_new_from_data)(core::ptr::null(), 0, None) }
                } else {
                    let gbuf = unsafe { (api.g_malloc)(body.len()) };
                    unsafe {
                        core::ptr::copy_nonoverlapping(body.as_ptr(), gbuf as *mut u8, body.len());
                        (api.g_memory_input_stream_new_from_data)(
                            gbuf,
                            body.len() as isize,
                            Some(api.g_free),
                        )
                    }
                };
                let resp =
                    unsafe { (api.webkit_uri_scheme_response_new)(stream, body.len() as i64) };
                unsafe { (api.g_object_unref)(stream) };

                let reason = http_reason_phrase(status_code);
                unsafe {
                    (api.webkit_uri_scheme_response_set_status)(
                        resp,
                        status_code,
                        reason.as_ptr(),
                    );
                }
                if !mime_type.is_empty() {
                    if let Ok(cmime) = CString::new(mime_type.as_str()) {
                        unsafe {
                            (api.webkit_uri_scheme_response_set_content_type)(resp, cmime.as_ptr());
                        }
                    }
                }
                if !headers.is_empty() {
                    let soup_hdrs =
                        unsafe { (api.soup_message_headers_new)(SOUP_MESSAGE_HEADERS_RESPONSE) };
                    if !soup_hdrs.is_null() {
                        for (k, v) in &headers {
                            if k.eq_ignore_ascii_case("content-length") {
                                continue;
                            }
                            if let (Ok(ck), Ok(cv)) =
                                (CString::new(k.as_str()), CString::new(v.as_str()))
                            {
                                unsafe {
                                    (api.soup_message_headers_append)(
                                        soup_hdrs,
                                        ck.as_ptr(),
                                        cv.as_ptr(),
                                    );
                                }
                            }
                        }
                        // Ownership of `soup_hdrs` transfers to `resp`; do NOT unref it.
                        unsafe {
                            (api.webkit_uri_scheme_response_set_http_headers)(resp, soup_hdrs);
                        }
                    }
                }
                unsafe {
                    (api.webkit_uri_scheme_request_finish_with_response)(req, resp);
                    (api.g_object_unref)(resp);
                    (api.g_object_unref)(req);
                }
            }
            CompletedSchemeTask::Fail { task_id, message } => {
                let Some(req_addr) = PENDING_SCHEME_TASKS.lock().unwrap().remove(&task_id) else {
                    continue;
                };
                let req = req_addr as *mut c_void;
                let cmsg = CString::new(message.as_str())
                    .unwrap_or_else(|_| CString::new("URI scheme error").unwrap());
                unsafe {
                    let domain = (api.g_quark_from_static_string)(c"macrun-webkit-error".as_ptr());
                    let err = (api.g_error_new_literal)(domain, 1, cmsg.as_ptr());
                    (api.webkit_uri_scheme_request_finish_error)(req, err);
                    (api.g_error_free)(err);
                    (api.g_object_unref)(req);
                }
            }
        }
    }
}

pub fn finish_uri_scheme_task(
    task_id: u64,
    status_code: u32,
    mime_type: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
) {
    COMPLETED_SCHEME_TASKS
        .lock()
        .unwrap()
        .push(CompletedSchemeTask::Finish {
            task_id,
            status_code,
            mime_type,
            headers,
            body,
        });
    if on_gtk_main_thread() {
        flush_completed_scheme_tasks();
    }
}

pub fn fail_uri_scheme_task(task_id: u64, message: &str) {
    COMPLETED_SCHEME_TASKS
        .lock()
        .unwrap()
        .push(CompletedSchemeTask::Fail {
            task_id,
            message: message.to_string(),
        });
    if on_gtk_main_thread() {
        flush_completed_scheme_tasks();
    }
}

// ============================================================================
// WebView Lifecycle & Controls
// ============================================================================

fn connect_script_handler(api: &WebKitApi, ucm: *mut c_void, webview_id: usize, name: &str) {
    let Ok(cname) = CString::new(name) else {
        return;
    };
    let ok =
        unsafe { (api.webkit_user_content_manager_register_script_message_handler)(ucm, cname.as_ptr()) };
    if ok == 0 {
        eprintln!("[macrun-webkit] failed to register script message handler '{name}'");
        return;
    }
    let sig_name = format!("script-message-received::{name}");
    let Ok(csig) = CString::new(sig_name) else {
        return;
    };
    let ctx = Box::into_raw(Box::new(ScriptHandlerCtx {
        webview_id,
        handler_name: name.to_string(),
    })) as *mut c_void;
    unsafe {
        (api.g_signal_connect_data)(
            ucm,
            csig.as_ptr(),
            on_script_message_cb as *const () as *const c_void,
            ctx,
            Some(drop_script_handler_ctx),
            0,
        );
    }
}

fn add_script_to_ucm(api: &WebKitApi, ucm: *mut c_void, script: &WebViewUserScript) {
    let Ok(csource) = CString::new(script.source.as_str()) else {
        return;
    };
    let injected_frames = if script.for_main_frame_only { 1 } else { 0 };
    let injection_time = if script.injection_time != 0 { 1 } else { 0 };
    let us = unsafe {
        (api.webkit_user_script_new)(
            csource.as_ptr(),
            injected_frames,
            injection_time,
            core::ptr::null(),
            core::ptr::null(),
        )
    };
    if !us.is_null() {
        unsafe { (api.webkit_user_content_manager_add_script)(ucm, us) };
    }
}

pub fn create_webview(webview_id: usize, cfg: WebViewCreateConfig) -> bool {
    let Some(api) = api() else {
        return false;
    };
    let ctx = if cfg.ephemeral {
        unsafe { (api.webkit_web_context_new_ephemeral)() }
    } else if let (Some(data_dir), Some(cache_dir)) = (&cfg.data_dir, &cfg.cache_dir) {
        let _ = std::fs::create_dir_all(data_dir);
        let _ = std::fs::create_dir_all(cache_dir);
        if let (Ok(cd), Ok(cc)) = (CString::new(data_dir.as_str()), CString::new(cache_dir.as_str()))
        {
            let wdm = unsafe {
                (api.webkit_website_data_manager_new)(
                    c"base-data-directory".as_ptr(),
                    cd.as_ptr(),
                    c"base-cache-directory".as_ptr(),
                    cc.as_ptr(),
                    core::ptr::null::<c_char>(),
                )
            };
            if !wdm.is_null() {
                let c = unsafe { (api.webkit_web_context_new_with_website_data_manager)(wdm) };
                unsafe { (api.g_object_unref)(wdm) };
                c
            } else {
                unsafe { (api.webkit_web_context_new)() }
            }
        } else {
            unsafe { (api.webkit_web_context_new)() }
        }
    } else {
        unsafe { (api.webkit_web_context_new)() }
    };
    if ctx.is_null() {
        return false;
    }

    let sec_mgr = unsafe { (api.webkit_web_context_get_security_manager)(ctx) };
    for scheme in &cfg.custom_schemes {
        let Ok(cs) = CString::new(scheme.as_str()) else {
            continue;
        };
        let sctx = Box::into_raw(Box::new(SchemeCtx {
            webview_id,
            scheme: scheme.clone(),
        })) as *mut c_void;
        unsafe {
            (api.webkit_web_context_register_uri_scheme)(
                ctx,
                cs.as_ptr(),
                on_uri_scheme_request_cb,
                sctx,
                Some(drop_scheme_ctx),
            );
            if !sec_mgr.is_null() {
                (api.webkit_security_manager_register_uri_scheme_as_secure)(sec_mgr, cs.as_ptr());
                (api.webkit_security_manager_register_uri_scheme_as_cors_enabled)(
                    sec_mgr,
                    cs.as_ptr(),
                );
            }
        }
    }

    let ucm = unsafe { (api.webkit_user_content_manager_new)() };
    if ucm.is_null() {
        unsafe { (api.g_object_unref)(ctx) };
        return false;
    }
    for script in &cfg.user_scripts {
        add_script_to_ucm(api, ucm, script);
    }
    let mut connected_handlers = Vec::new();
    for h in &cfg.script_handlers {
        connect_script_handler(api, ucm, webview_id, h);
        connected_handlers.push(h.clone());
    }

    let wv_type = unsafe { (api.webkit_web_view_get_type)() };
    let wv = unsafe {
        (api.g_object_new)(
            wv_type,
            c"web-context".as_ptr(),
            ctx,
            c"user-content-manager".as_ptr(),
            ucm,
            core::ptr::null::<c_char>(),
        )
    };
    if wv.is_null() {
        unsafe {
            (api.g_object_unref)(ucm);
            (api.g_object_unref)(ctx);
        }
        return false;
    }

    let settings = unsafe { (api.webkit_web_view_get_settings)(wv) };
    if !settings.is_null() {
        unsafe {
            (api.webkit_settings_set_enable_developer_extras)(
                settings,
                if cfg.developer_extras { 1 } else { 0 },
            );
        }
        if let Some(ref ua) = cfg.user_agent {
            if let Ok(cua) = CString::new(ua.as_str()) {
                unsafe { (api.webkit_settings_set_user_agent)(settings, cua.as_ptr()) };
            }
        }
    }
    if let Some([r, g, b, a]) = cfg.bg_rgba {
        let rgba = GdkRGBA {
            red: r,
            green: g,
            blue: b,
            alpha: a,
        };
        unsafe { (api.webkit_web_view_set_background_color)(wv, &raw const rgba) };
    }

    unsafe {
        (api.g_signal_connect_data)(
            wv,
            c"load-changed".as_ptr(),
            on_load_changed_cb as *const () as *const c_void,
            webview_id as *mut c_void,
            None,
            0,
        );
        (api.g_signal_connect_data)(
            wv,
            c"decide-policy".as_ptr(),
            on_decide_policy_cb as *const () as *const c_void,
            webview_id as *mut c_void,
            None,
            0,
        );
    }

    let gtk_win = unsafe { (api.gtk_window_new)(GTK_WINDOW_TOPLEVEL) };
    if gtk_win.is_null() {
        unsafe {
            (api.g_object_unref)(wv);
            (api.g_object_unref)(ucm);
            (api.g_object_unref)(ctx);
        }
        return false;
    }
    let init_w = cfg.width.max(100);
    let init_h = cfg.height.max(100);
    unsafe {
        (api.gtk_window_set_default_size)(gtk_win, init_w, init_h);
        (api.gtk_container_add)(gtk_win, wv);
        (api.g_signal_connect_data)(
            gtk_win,
            c"delete-event".as_ptr(),
            on_delete_event_cb as *const () as *const c_void,
            webview_id as *mut c_void,
            None,
            0,
        );
        (api.g_signal_connect_data)(
            gtk_win,
            c"configure-event".as_ptr(),
            on_configure_event_cb as *const () as *const c_void,
            webview_id as *mut c_void,
            None,
            0,
        );
    }

    WEBVIEWS.lock().unwrap().insert(
        webview_id,
        WebViewHandle {
            gtk_win: gtk_win as usize,
            webview: wv as usize,
            context: ctx as usize,
            ucm: ucm as usize,
            connected_handlers,
        },
    );
    eprintln!(
        "[macrun-webkit] created WebKitWebView id=0x{webview_id:x} ({init_w}x{init_h}, schemes={:?}, handlers={:?})",
        cfg.custom_schemes, cfg.script_handlers
    );
    true
}

pub fn attach_window(webview_id: usize, title: &str, width: i32, height: i32, visible: bool) {
    let Some(api) = api() else {
        return;
    };
    let gtk_win = WEBVIEWS
        .lock()
        .unwrap()
        .get(&webview_id)
        .map(|h| h.gtk_win)
        .unwrap_or(0);
    if gtk_win == 0 {
        return;
    }
    if let Ok(ct) = CString::new(title) {
        unsafe { (api.gtk_window_set_title)(gtk_win as *mut c_void, ct.as_ptr()) };
    }
    if width > 0 && height > 0 {
        unsafe { (api.gtk_window_resize)(gtk_win as *mut c_void, width, height) };
    }
    if visible {
        unsafe { (api.gtk_widget_show_all)(gtk_win as *mut c_void) };
    }
}

pub fn set_window_title(webview_id: usize, title: &str) {
    let Some(api) = api() else {
        return;
    };
    let gtk_win = WEBVIEWS
        .lock()
        .unwrap()
        .get(&webview_id)
        .map(|h| h.gtk_win)
        .unwrap_or(0);
    if gtk_win != 0 {
        if let Ok(ct) = CString::new(title) {
            unsafe { (api.gtk_window_set_title)(gtk_win as *mut c_void, ct.as_ptr()) };
        }
    }
}

pub fn set_window_size(webview_id: usize, width: i32, height: i32) {
    let Some(api) = api() else {
        return;
    };
    let gtk_win = WEBVIEWS
        .lock()
        .unwrap()
        .get(&webview_id)
        .map(|h| h.gtk_win)
        .unwrap_or(0);
    if gtk_win != 0 && width > 0 && height > 0 {
        unsafe { (api.gtk_window_resize)(gtk_win as *mut c_void, width, height) };
    }
}

pub fn show_window(webview_id: usize) {
    let Some(api) = api() else {
        return;
    };
    let gtk_win = WEBVIEWS
        .lock()
        .unwrap()
        .get(&webview_id)
        .map(|h| h.gtk_win)
        .unwrap_or(0);
    if gtk_win != 0 {
        unsafe { (api.gtk_widget_show_all)(gtk_win as *mut c_void) };
    }
}

pub fn hide_window(webview_id: usize) {
    let Some(api) = api() else {
        return;
    };
    let gtk_win = WEBVIEWS
        .lock()
        .unwrap()
        .get(&webview_id)
        .map(|h| h.gtk_win)
        .unwrap_or(0);
    if gtk_win != 0 {
        unsafe { (api.gtk_widget_hide)(gtk_win as *mut c_void) };
    }
}

pub fn destroy_webview(webview_id: usize) {
    let Some(h) = WEBVIEWS.lock().unwrap().remove(&webview_id) else {
        return;
    };
    let Some(api) = api() else {
        return;
    };
    unsafe {
        if h.gtk_win != 0 {
            (api.gtk_widget_destroy)(h.gtk_win as *mut c_void);
        }
        if h.ucm != 0 {
            (api.g_object_unref)(h.ucm as *mut c_void);
        }
        if h.context != 0 {
            (api.g_object_unref)(h.context as *mut c_void);
        }
    }
}

pub fn load_uri(webview_id: usize, uri: &str) {
    let Some(api) = api() else {
        return;
    };
    let wv = WEBVIEWS
        .lock()
        .unwrap()
        .get(&webview_id)
        .map(|h| h.webview)
        .unwrap_or(0);
    if wv != 0 {
        if let Ok(cu) = CString::new(uri) {
            unsafe { (api.webkit_web_view_load_uri)(wv as *mut c_void, cu.as_ptr()) };
        }
    }
}

pub fn load_html(webview_id: usize, html: &str, base_uri: Option<&str>) {
    let Some(api) = api() else {
        return;
    };
    let wv = WEBVIEWS
        .lock()
        .unwrap()
        .get(&webview_id)
        .map(|h| h.webview)
        .unwrap_or(0);
    if wv != 0 {
        if let Ok(ch) = CString::new(html) {
            let cb = base_uri.and_then(|b| CString::new(b).ok());
            let bp = cb.as_ref().map_or(core::ptr::null(), |s| s.as_ptr());
            unsafe { (api.webkit_web_view_load_html)(wv as *mut c_void, ch.as_ptr(), bp) };
        }
    }
}

pub fn evaluate_javascript(webview_id: usize, js: &str, eval_id: Option<u64>) {
    let Some(api) = api() else {
        return;
    };
    let wv = WEBVIEWS
        .lock()
        .unwrap()
        .get(&webview_id)
        .map(|h| h.webview)
        .unwrap_or(0);
    if wv == 0 {
        return;
    }
    let (cb, ud): (Option<GAsyncReadyCallback>, *mut c_void) = match eval_id {
        Some(id) => (Some(on_js_eval_ready_cb), id as usize as *mut c_void),
        None => (None, core::ptr::null_mut()),
    };
    unsafe {
        (api.webkit_web_view_evaluate_javascript)(
            wv as *mut c_void,
            js.as_ptr() as *const c_char,
            js.len() as isize,
            core::ptr::null(),
            core::ptr::null(),
            core::ptr::null_mut(),
            cb,
            ud,
        );
    }
}

pub fn add_user_script(webview_id: usize, script: &WebViewUserScript) {
    let Some(api) = api() else {
        return;
    };
    let ucm = WEBVIEWS
        .lock()
        .unwrap()
        .get(&webview_id)
        .map(|h| h.ucm)
        .unwrap_or(0);
    if ucm != 0 {
        add_script_to_ucm(api, ucm as *mut c_void, script);
    }
}

pub fn add_script_message_handler(webview_id: usize, name: &str) {
    let Some(api) = api() else {
        return;
    };
    let ucm = {
        let mut g = WEBVIEWS.lock().unwrap();
        let Some(h) = g.get_mut(&webview_id) else {
            return;
        };
        if h.connected_handlers.iter().any(|s| s == name) {
            return;
        }
        h.connected_handlers.push(name.to_string());
        h.ucm
    };
    if ucm != 0 {
        connect_script_handler(api, ucm as *mut c_void, webview_id, name);
    }
}

pub fn reload(webview_id: usize) {
    let Some(api) = api() else {
        return;
    };
    if let Some(wv) = WEBVIEWS.lock().unwrap().get(&webview_id).map(|h| h.webview) {
        unsafe { (api.webkit_web_view_reload)(wv as *mut c_void) };
    }
}

pub fn stop_loading(webview_id: usize) {
    let Some(api) = api() else {
        return;
    };
    if let Some(wv) = WEBVIEWS.lock().unwrap().get(&webview_id).map(|h| h.webview) {
        unsafe { (api.webkit_web_view_stop_loading)(wv as *mut c_void) };
    }
}

pub fn go_back(webview_id: usize) {
    let Some(api) = api() else {
        return;
    };
    if let Some(wv) = WEBVIEWS.lock().unwrap().get(&webview_id).map(|h| h.webview) {
        unsafe { (api.webkit_web_view_go_back)(wv as *mut c_void) };
    }
}

pub fn go_forward(webview_id: usize) {
    let Some(api) = api() else {
        return;
    };
    if let Some(wv) = WEBVIEWS.lock().unwrap().get(&webview_id).map(|h| h.webview) {
        unsafe { (api.webkit_web_view_go_forward)(wv as *mut c_void) };
    }
}

pub fn can_go_back(webview_id: usize) -> bool {
    let Some(api) = api() else {
        return false;
    };
    WEBVIEWS
        .lock()
        .unwrap()
        .get(&webview_id)
        .map(|h| unsafe { (api.webkit_web_view_can_go_back)(h.webview as *mut c_void) != 0 })
        .unwrap_or(false)
}

pub fn can_go_forward(webview_id: usize) -> bool {
    let Some(api) = api() else {
        return false;
    };
    WEBVIEWS
        .lock()
        .unwrap()
        .get(&webview_id)
        .map(|h| unsafe { (api.webkit_web_view_can_go_forward)(h.webview as *mut c_void) != 0 })
        .unwrap_or(false)
}

pub fn get_uri(webview_id: usize) -> Option<String> {
    let api = api()?;
    let wv = WEBVIEWS.lock().unwrap().get(&webview_id).map(|h| h.webview)?;
    let p = unsafe { (api.webkit_web_view_get_uri)(wv as *mut c_void) };
    if p.is_null() {
        None
    } else {
        Some(read_cstr(p))
    }
}

pub fn get_title(webview_id: usize) -> Option<String> {
    let api = api()?;
    let wv = WEBVIEWS.lock().unwrap().get(&webview_id).map(|h| h.webview)?;
    let p = unsafe { (api.webkit_web_view_get_title)(wv as *mut c_void) };
    if p.is_null() {
        None
    } else {
        Some(read_cstr(p))
    }
}

pub fn set_user_agent(webview_id: usize, ua: &str) {
    let Some(api) = api() else {
        return;
    };
    if let Some(wv) = WEBVIEWS.lock().unwrap().get(&webview_id).map(|h| h.webview) {
        let settings = unsafe { (api.webkit_web_view_get_settings)(wv as *mut c_void) };
        if !settings.is_null() {
            if let Ok(cua) = CString::new(ua) {
                unsafe { (api.webkit_settings_set_user_agent)(settings, cua.as_ptr()) };
            }
        }
    }
}

pub fn set_developer_extras(webview_id: usize, enabled: bool) {
    let Some(api) = api() else {
        return;
    };
    if let Some(wv) = WEBVIEWS.lock().unwrap().get(&webview_id).map(|h| h.webview) {
        let settings = unsafe { (api.webkit_web_view_get_settings)(wv as *mut c_void) };
        if !settings.is_null() {
            unsafe {
                (api.webkit_settings_set_enable_developer_extras)(
                    settings,
                    if enabled { 1 } else { 0 },
                );
            }
        }
    }
}

pub fn set_zoom_level(webview_id: usize, level: f64) {
    let Some(api) = api() else {
        return;
    };
    if let Some(wv) = WEBVIEWS.lock().unwrap().get(&webview_id).map(|h| h.webview) {
        unsafe { (api.webkit_web_view_set_zoom_level)(wv as *mut c_void, level) };
    }
}

pub fn get_zoom_level(webview_id: usize) -> f64 {
    let Some(api) = api() else {
        return 1.0;
    };
    WEBVIEWS
        .lock()
        .unwrap()
        .get(&webview_id)
        .map(|h| unsafe { (api.webkit_web_view_get_zoom_level)(h.webview as *mut c_void) })
        .unwrap_or(1.0)
}

pub fn set_background_rgba(webview_id: usize, rgba: [f64; 4]) {
    let Some(api) = api() else {
        return;
    };
    if let Some(wv) = WEBVIEWS.lock().unwrap().get(&webview_id).map(|h| h.webview) {
        let c = GdkRGBA {
            red: rgba[0],
            green: rgba[1],
            blue: rgba[2],
            alpha: rgba[3],
        };
        unsafe { (api.webkit_web_view_set_background_color)(wv as *mut c_void, &raw const c) };
    }
}

pub fn pump_events() -> usize {
    if cfg!(test) || WK_API.get().and_then(|o| o.as_ref()).is_none() {
        return 0;
    }
    if IN_PUMP.swap(true, Ordering::AcqRel) {
        return 0;
    }
    let Some(api) = api() else {
        IN_PUMP.store(false, Ordering::Release);
        return 0;
    };
    flush_completed_scheme_tasks();
    let mut processed = 0usize;
    while processed < 64 {
        let did = unsafe { (api.g_main_context_iteration)(core::ptr::null_mut(), 0) };
        if did == 0 {
            break;
        }
        processed += 1;
    }
    flush_completed_scheme_tasks();
    IN_PUMP.store(false, Ordering::Release);
    processed
}
