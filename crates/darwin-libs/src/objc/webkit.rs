//! Objective-C `WKWebView` / `WKWebViewConfiguration` / `WKWebsiteDataStore` /
//! `WKUserContentController` / `WKURLSchemeTask` bridge backed by `darwin_gui::webkit`
//! (`webkit2gtk-4.1`).

use std::collections::HashMap;
use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
use std::sync::{LazyLock, Mutex, Once};

use darwin_gui::webkit::{
    self as host_wk, WebKitCallbacks, WebKitJsValue, WebKitLoadEvent, WebViewCreateConfig,
    WebViewUserScript,
};

use crate::objc::*;

#[derive(Clone, Default)]
struct DataStoreState {
    persistent: bool,
    identifier: Option<String>,
}

#[derive(Clone, Default)]
struct PreferencesState {
    js_enabled: bool,
    js_can_open_windows: bool,
    developer_extras: bool,
    allow_file_access: bool,
}

#[derive(Clone, Default)]
struct WebpagePrefsState {
    allows_content_js: bool,
    preferred_content_mode: isize,
}

#[derive(Clone)]
struct UserScriptState {
    source: String,
    injection_time: i32,
    for_main_frame_only: bool,
}

#[derive(Clone, Default)]
struct UserContentControllerState {
    scripts: Vec<usize>,
    handlers: Vec<(String, usize)>, // (name, WKScriptMessageHandler obj)
}

#[derive(Clone, Default)]
struct ConfigState {
    ucc: usize,
    data_store: usize,
    prefs: usize,
    webpage_prefs: usize,
    scheme_handlers: Vec<(String, usize)>, // (scheme, WKURLSchemeHandler obj)
    app_name_for_ua: Option<String>,
}

#[derive(Clone, Default)]
struct WebViewState {
    config: usize,
    navigation_delegate: usize,
    ui_delegate: usize,
    custom_user_agent: Option<String>,
    last_requested_url: Option<String>,
    zoom_level: f64,
    inspectable: bool,
    allows_magnification: bool,
    draws_background: bool,
    host_created: bool,
}

#[derive(Clone)]
struct SchemeTaskState {
    host_task_id: u64,
    request_obj: usize,
    status_code: u32,
    mime_type: String,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
    finished: bool,
}

#[derive(Clone)]
struct ScriptMessageState {
    body: usize,
    name: String,
    webview: usize,
    frame_info: usize,
}

#[derive(Clone)]
struct NavActionState {
    request_obj: usize,
    nav_type: isize,
    source_frame: usize,
    target_frame: usize,
}

#[derive(Clone)]
struct NavResponseState {
    response_obj: usize,
    is_main_frame: bool,
}

#[derive(Clone)]
struct FrameInfoState {
    is_main_frame: bool,
    request_obj: usize,
    webview: usize,
}

static WK_DATA_STORES: LazyLock<Mutex<HashMap<usize, DataStoreState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static WK_PREFERENCES: LazyLock<Mutex<HashMap<usize, PreferencesState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static WK_WEBPAGE_PREFS: LazyLock<Mutex<HashMap<usize, WebpagePrefsState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static WK_USER_SCRIPTS: LazyLock<Mutex<HashMap<usize, UserScriptState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static WK_USER_CONTROLLERS: LazyLock<Mutex<HashMap<usize, UserContentControllerState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static WK_CONFIGS: LazyLock<Mutex<HashMap<usize, ConfigState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static WK_WEBVIEWS: LazyLock<Mutex<HashMap<usize, WebViewState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static WK_SCHEME_TASKS: LazyLock<Mutex<HashMap<usize, SchemeTaskState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static WK_SCRIPT_MESSAGES: LazyLock<Mutex<HashMap<usize, ScriptMessageState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static WK_NAV_ACTIONS: LazyLock<Mutex<HashMap<usize, NavActionState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static WK_NAV_RESPONSES: LazyLock<Mutex<HashMap<usize, NavResponseState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static WK_FRAME_INFOS: LazyLock<Mutex<HashMap<usize, FrameInfoState>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NSWIN_TO_WEBVIEW: LazyLock<Mutex<HashMap<usize, usize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static NEXT_JS_EVAL_ID: AtomicU64 = AtomicU64::new(1);
static PENDING_JS_EVALS: LazyLock<Mutex<HashMap<u64, usize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

static DEFAULT_DATA_STORE_PTR: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);
static CALLBACKS_INIT: Once = Once::new();

// ============================================================================
// Selector & Receiver Classification
// ============================================================================

const WEBKIT_SELECTORS: &[&str] = &[
    // WKWebsiteDataStore
    "defaultDataStore",
    "nonPersistentDataStore",
    "dataStoreForIdentifier:",
    "isPersistent",
    "httpCookieStore",
    // WKWebViewConfiguration
    "userContentController",
    "setUserContentController:",
    "websiteDataStore",
    "setWebsiteDataStore:",
    "preferences",
    "setPreferences:",
    "defaultWebpagePreferences",
    "setDefaultWebpagePreferences:",
    "setURLSchemeHandler:forURLScheme:",
    "urlSchemeHandlerForURLScheme:",
    "URLSchemeHandlerForURLScheme:",
    "applicationNameForUserAgent",
    "setApplicationNameForUserAgent:",
    "setAllowsAirPlayForMediaPlayback:",
    "setSuppressesIncrementalRendering:",
    "setMediaTypesRequiringUserActionForPlayback:",
    // WKPreferences
    "javaScriptEnabled",
    "setJavaScriptEnabled:",
    "setJavaScriptCanOpenWindowsAutomatically:",
    // WKWebpagePreferences
    "allowsContentJavaScript",
    "setAllowsContentJavaScript:",
    "preferredContentMode",
    "setPreferredContentMode:",
    // WKUserScript
    "initWithSource:injectionTime:forMainFrameOnly:",
    "source",
    "injectionTime",
    "isForMainFrameOnly",
    // WKUserContentController
    "addUserScript:",
    "userScripts",
    "removeAllUserScripts",
    "addScriptMessageHandler:name:",
    "removeScriptMessageHandlerForName:",
    // WKWebView
    "initWithFrame:configuration:",
    "configuration",
    "loadRequest:",
    "loadHTMLString:baseURL:",
    "evaluateJavaScript:completionHandler:",
    "navigationDelegate",
    "setNavigationDelegate:",
    "UIDelegate",
    "setUIDelegate:",
    "customUserAgent",
    "setCustomUserAgent:",
    "reload",
    "stopLoading",
    "goBack",
    "goForward",
    "canGoBack",
    "canGoForward",
    "pageZoom",
    "setPageZoom:",
    "isInspectable",
    "setInspectable:",
    "setAllowsBackForwardNavigationGestures:",
    "setAllowsLinkPreview:",
    "allowsMagnification",
    "setAllowsMagnification:",
    // WKURLSchemeTask / WKScriptMessage / WKNavigationAction / WKFrameInfo
    "request",
    "didReceiveResponse:",
    "didReceiveData:",
    "didFinish",
    "didFailWithError:",
    "body",
    "webView",
    "frameInfo",
    "navigationType",
    "sourceFrame",
    "targetFrame",
    "modifierFlags",
    "buttonNumber",
    "response",
    "isForMainFrame",
    "canShowMIMEType",
    "isMainFrame",
    "securityOrigin",
    // Shared (scoped via is_webkit_receiver)
    "URL",
    "title",
    "name",
    "setValue:forKey:",
    "valueForKey:",
];

#[inline]
pub(in crate::objc) fn has_webkit_selector(sname: &str) -> bool {
    WEBKIT_SELECTORS.contains(&sname)
}

#[inline]
pub(in crate::objc) fn responds_to_selector(obj: *const c_void, sname: &str) -> bool {
    has_webkit_selector(sname) && is_webkit_receiver(obj as *mut c_void)
}

#[inline]
fn host_available() -> bool {
    !cfg!(test) && host_wk::is_available()
}

fn is_webkit_class_ptr(ptr: usize) -> bool {
    use crate::objc_extra::*;
    ptr == (&raw const OBJC_CLASS_WKWEBVIEW) as usize
        || ptr == (&raw const OBJC_CLASS_WKWEBVIEWCONFIGURATION) as usize
        || ptr == (&raw const OBJC_CLASS_WKWEBSITEDATASTORE) as usize
        || ptr == (&raw const OBJC_CLASS_WKUSERCONTENTCONTROLLER) as usize
        || ptr == (&raw const OBJC_CLASS_WKUSERSCRIPT) as usize
        || ptr == (&raw const OBJC_CLASS_WKPREFERENCES) as usize
        || ptr == (&raw const OBJC_CLASS_WKWEBPAGEPREFERENCES) as usize
        || ptr == (&raw const OBJC_CLASS_WKURLSCHEMETASK) as usize
        || ptr == (&raw const OBJC_CLASS_WKSCRIPTMESSAGE) as usize
        || ptr == (&raw const OBJC_CLASS_WKNAVIGATIONACTION) as usize
        || ptr == (&raw const OBJC_CLASS_WKNAVIGATIONRESPONSE) as usize
        || ptr == (&raw const OBJC_CLASS_WKFRAMEINFO) as usize
        || ptr == (&raw const OBJC_CLASS_WKNAVIGATION) as usize
        || ptr == (&raw const OBJC_CLASS_WKSECURITYORIGIN) as usize
        || ptr == (&raw const OBJC_CLASS_WKHTTPCOOKIESTORE) as usize
}

fn is_webkit_receiver(self_obj: *mut c_void) -> bool {
    if self_obj.is_null() {
        return false;
    }
    let addr = self_obj as usize;
    if is_webkit_class_ptr(addr) {
        return true;
    }
    if WK_WEBVIEWS.lock().unwrap().contains_key(&addr)
        || WK_CONFIGS.lock().unwrap().contains_key(&addr)
        || WK_DATA_STORES.lock().unwrap().contains_key(&addr)
        || WK_USER_CONTROLLERS.lock().unwrap().contains_key(&addr)
        || WK_USER_SCRIPTS.lock().unwrap().contains_key(&addr)
        || WK_PREFERENCES.lock().unwrap().contains_key(&addr)
        || WK_WEBPAGE_PREFS.lock().unwrap().contains_key(&addr)
        || WK_SCHEME_TASKS.lock().unwrap().contains_key(&addr)
        || WK_SCRIPT_MESSAGES.lock().unwrap().contains_key(&addr)
        || WK_NAV_ACTIONS.lock().unwrap().contains_key(&addr)
        || WK_NAV_RESPONSES.lock().unwrap().contains_key(&addr)
        || WK_FRAME_INFOS.lock().unwrap().contains_key(&addr)
    {
        return true;
    }
    if !is_objc_class(self_obj) {
        use crate::objc_extra::*;
        let isa = unsafe { *(self_obj as *const usize) };
        if is_webkit_class_ptr(isa) {
            return true;
        }
        if objc_opt_is_kind_of_class(self_obj, (&raw const OBJC_CLASS_WKWEBVIEW) as *const c_void)
            != 0
        {
            return true;
        }
    }
    false
}

fn is_class_or_instance(obj: *mut c_void, cls: *const ObjcClass) -> bool {
    if obj.is_null() {
        return false;
    }
    obj == cls as *mut c_void
        || (!is_objc_class(obj) && objc_opt_is_kind_of_class(obj, cls as *const c_void) != 0)
}

// ============================================================================
// Lazy Sub-Object Builders
// ============================================================================

fn ensure_default_data_store() -> *mut c_void {
    let cur = DEFAULT_DATA_STORE_PTR.load(Ordering::Acquire);
    if cur != 0 {
        return cur as *mut c_void;
    }
    let obj = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_WKWEBSITEDATASTORE) as *mut c_void);
    WK_DATA_STORES.lock().unwrap().insert(
        obj as usize,
        DataStoreState {
            persistent: true,
            identifier: None,
        },
    );
    DEFAULT_DATA_STORE_PTR.store(obj as usize, Ordering::Release);
    obj
}

fn alloc_user_controller() -> *mut c_void {
    let obj = objc_alloc(
        (&raw const crate::objc_extra::OBJC_CLASS_WKUSERCONTENTCONTROLLER) as *mut c_void,
    );
    WK_USER_CONTROLLERS
        .lock()
        .unwrap()
        .insert(obj as usize, UserContentControllerState::default());
    obj
}

fn alloc_preferences() -> *mut c_void {
    let obj =
        objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_WKPREFERENCES) as *mut c_void);
    WK_PREFERENCES.lock().unwrap().insert(
        obj as usize,
        PreferencesState {
            js_enabled: true,
            js_can_open_windows: false,
            developer_extras: false,
            allow_file_access: false,
        },
    );
    obj
}

fn alloc_webpage_prefs() -> *mut c_void {
    let obj = objc_alloc(
        (&raw const crate::objc_extra::OBJC_CLASS_WKWEBPAGEPREFERENCES) as *mut c_void,
    );
    WK_WEBPAGE_PREFS.lock().unwrap().insert(
        obj as usize,
        WebpagePrefsState {
            allows_content_js: true,
            preferred_content_mode: 0,
        },
    );
    obj
}

fn ensure_config_state(cfg_ptr: usize) {
    let mut g = WK_CONFIGS.lock().unwrap();
    g.entry(cfg_ptr).or_default();
}

fn read_url_str(arg: *mut c_void) -> String {
    if arg.is_null() {
        return String::new();
    }
    cf::read_cf_string(cf::cf_url_get_string(arg))
        .or_else(|| cf::read_cf_string(arg))
        .unwrap_or_default()
}

fn read_bool_nsnumber(val: *mut c_void) -> Option<bool> {
    if val.is_null() {
        return None;
    }
    let tid = cf::cf_get_type_id(val);
    if tid == cf::cf_boolean_get_type_id() {
        return Some(val == cf::K_CF_BOOLEAN_TRUE.0 as *mut c_void);
    }
    if tid == cf::cf_number_get_type_id() {
        let mut v: i64 = 0;
        cf::cf_number_get_value(val, 4, (&raw mut v) as *mut c_void);
        return Some(v != 0);
    }
    let b = msg_send0(val, c"boolValue") as usize;
    Some(b != 0)
}

fn current_bundle_id() -> String {
    let root = main_bundle_root();
    let info = bundle_info_plist_for(&root)
        .and_then(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
    info_plist_string(&info, "CFBundleIdentifier")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "dev.macrun.app".to_string())
}

fn build_nsurl_request(url: &str, method: &str, headers: &[(String, String)], body: &[u8]) -> *mut c_void {
    let req = objc_alloc(
        (&raw const crate::objc_extra::OBJC_CLASS_NSMUTABLEURLREQUEST) as *mut c_void,
    );
    if !req.is_null() {
        URL_REQUESTS.lock().insert(
            req as usize,
            UrlRequestState {
                url: url.to_string(),
                method: method.to_string(),
                headers: headers.to_vec(),
                body: body.to_vec(),
                timeout_secs: 30.0,
                cache_policy: 0,
            },
        );
    }
    req
}

fn js_value_to_ns_object(val: WebKitJsValue) -> *mut c_void {
    match val {
        WebKitJsValue::Null => (&raw const OBJC_CLASS_NSNULL) as *mut c_void,
        WebKitJsValue::Bool(b) => {
            if b {
                cf::K_CF_BOOLEAN_TRUE.0 as *mut c_void
            } else {
                cf::K_CF_BOOLEAN_FALSE.0 as *mut c_void
            }
        }
        WebKitJsValue::Number(n) => {
            cf::cf_number_create(core::ptr::null(), 6, (&raw const n) as *const c_void)
        }
        WebKitJsValue::String(s) => cf::create_cf_string_from_str(&s),
        WebKitJsValue::Json(j) => {
            let data = cf::cf_data_create(core::ptr::null(), j.as_ptr(), j.len() as isize);
            let cls = (&raw const crate::objc_extra::OBJC_CLASS_NSJSONSERIALIZATION) as *mut c_void;
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, usize, *mut c_void) -> *mut c_void =
                unsafe { core::mem::transmute(objc_msg_send as *const ()) };
            let obj = f(
                cls,
                sel_register_name(c"JSONObjectWithData:options:error:".as_ptr()),
                data,
                0,
                core::ptr::null_mut(),
            );
            if !obj.is_null() {
                obj
            } else {
                cf::create_cf_string_from_str(&j)
            }
        }
    }
}

fn invoke_js_completion_block(block_ptr: usize, result: *mut c_void, err: *mut c_void) {
    if block_ptr == 0 || !is_valid_ptr(block_ptr) {
        return;
    }
    let invoke = unsafe { *((block_ptr + 16) as *const usize) };
    if invoke != 0 {
        let f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) =
            unsafe { core::mem::transmute(invoke) };
        f(block_ptr as *mut c_void, result, err);
    }
}

fn create_wk_error(msg: &str) -> *mut c_void {
    let domain = cf::create_cf_string_from_str("WKErrorDomain");
    let dk = cf::create_cf_string_from_str("NSLocalizedDescription") as *const c_void;
    let dv = cf::create_cf_string_from_str(msg) as *const c_void;
    let info = cf::cf_dictionary_create(
        core::ptr::null(),
        &raw const dk,
        &raw const dv,
        1,
        core::ptr::null(),
        core::ptr::null(),
    );
    crate::objc::doc_pasteboard::create_ns_error(core::ptr::null_mut(), true, domain, 1, info)
}

// ============================================================================
// Host WebKit2GTK Callbacks
// ============================================================================

fn ensure_webkit_callbacks() {
    CALLBACKS_INIT.call_once(|| {
        host_wk::set_callbacks(WebKitCallbacks {
            on_uri_scheme_request: handle_uri_scheme_request,
            on_script_message: handle_script_message,
            on_load_changed: handle_load_changed,
            on_decide_policy: handle_decide_policy,
            on_window_resized: handle_window_resized,
            on_window_closed: handle_window_closed,
            on_js_eval_complete: handle_js_eval_complete,
        });
    });
}

fn handle_uri_scheme_request(
    wv_id: usize,
    scheme: &str,
    task_id: u64,
    uri: &str,
    method: &str,
    headers: Vec<(String, String)>,
    body: Vec<u8>,
) {
    let cfg_ptr = WK_WEBVIEWS
        .lock()
        .unwrap()
        .get(&wv_id)
        .map(|s| s.config)
        .unwrap_or(0);
    let handler = WK_CONFIGS
        .lock()
        .unwrap()
        .get(&cfg_ptr)
        .and_then(|c| {
            c.scheme_handlers
                .iter()
                .find(|(s, _)| s.eq_ignore_ascii_case(scheme))
                .map(|&(_, h)| h)
        })
        .unwrap_or(0);
    if handler == 0 {
        host_wk::fail_uri_scheme_task(task_id, "No handler for URL scheme");
        return;
    }

    let req_obj = build_nsurl_request(uri, method, &headers, &body);
    let task_obj =
        objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_WKURLSCHEMETASK) as *mut c_void);
    WK_SCHEME_TASKS.lock().unwrap().insert(
        task_obj as usize,
        SchemeTaskState {
            host_task_id: task_id,
            request_obj: req_obj as usize,
            status_code: 200,
            mime_type: "application/octet-stream".to_string(),
            headers: Vec::new(),
            body: Vec::new(),
            finished: false,
        },
    );

    let sel = sel_register_name(c"webView:startURLSchemeTask:".as_ptr());
    let imp = resolve_macho_imp(handler as *mut c_void, sel);
    if imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) =
            unsafe { core::mem::transmute(imp) };
        f(handler as *mut c_void, sel, wv_id as *mut c_void, task_obj);
    } else {
        host_wk::fail_uri_scheme_task(task_id, "Handler missing webView:startURLSchemeTask:");
    }
}

fn handle_script_message(wv_id: usize, handler_name: &str, value: WebKitJsValue) {
    let cfg_ptr = WK_WEBVIEWS
        .lock()
        .unwrap()
        .get(&wv_id)
        .map(|s| s.config)
        .unwrap_or(0);
    let ucc_ptr = WK_CONFIGS
        .lock()
        .unwrap()
        .get(&cfg_ptr)
        .map(|c| c.ucc)
        .unwrap_or(0);
    let handler = WK_USER_CONTROLLERS
        .lock()
        .unwrap()
        .get(&ucc_ptr)
        .and_then(|u| {
            u.handlers
                .iter()
                .find(|(n, _)| n == handler_name)
                .map(|&(_, h)| h)
        })
        .unwrap_or(0);
    if handler == 0 {
        return;
    }

    let body_obj = js_value_to_ns_object(value);
    let frame_obj = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_WKFRAMEINFO) as *mut c_void);
    WK_FRAME_INFOS.lock().unwrap().insert(
        frame_obj as usize,
        FrameInfoState {
            is_main_frame: true,
            request_obj: 0,
            webview: wv_id,
        },
    );
    let msg_obj =
        objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_WKSCRIPTMESSAGE) as *mut c_void);
    WK_SCRIPT_MESSAGES.lock().unwrap().insert(
        msg_obj as usize,
        ScriptMessageState {
            body: body_obj as usize,
            name: handler_name.to_string(),
            webview: wv_id,
            frame_info: frame_obj as usize,
        },
    );

    let sel = sel_register_name(c"userContentController:didReceiveScriptMessage:".as_ptr());
    let imp = resolve_macho_imp(handler as *mut c_void, sel);
    if imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) =
            unsafe { core::mem::transmute(imp) };
        f(handler as *mut c_void, sel, ucc_ptr as *mut c_void, msg_obj);
    }
}

fn handle_load_changed(wv_id: usize, ev: WebKitLoadEvent) {
    let nav_del = WK_WEBVIEWS
        .lock()
        .unwrap()
        .get(&wv_id)
        .map(|s| s.navigation_delegate)
        .unwrap_or(0);
    if nav_del == 0 {
        return;
    }
    let sel_cstr = match ev {
        WebKitLoadEvent::Started => c"webView:didStartProvisionalNavigation:",
        WebKitLoadEvent::Committed => c"webView:didCommitNavigation:",
        WebKitLoadEvent::Finished => c"webView:didFinishNavigation:",
        WebKitLoadEvent::Redirected => return,
    };
    let sel = sel_register_name(sel_cstr.as_ptr());
    let imp = resolve_macho_imp(nav_del as *mut c_void, sel);
    if imp != 0 {
        let nav = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_WKNAVIGATION) as *mut c_void);
        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) =
            unsafe { core::mem::transmute(imp) };
        f(nav_del as *mut c_void, sel, wv_id as *mut c_void, nav);
    }
}

#[repr(C)]
struct PolicyBlockDescriptor {
    reserved: usize,
    size: usize,
}
unsafe impl Sync for PolicyBlockDescriptor {}

#[repr(C)]
struct PolicyDecisionBlock {
    isa: *const c_void,
    flags: i32,
    reserved: i32,
    invoke: extern "C" fn(*mut PolicyDecisionBlock, isize),
    descriptor: *const PolicyBlockDescriptor,
    decision: *const AtomicIsize,
}

static POLICY_BLOCK_DESC: PolicyBlockDescriptor = PolicyBlockDescriptor {
    reserved: 0,
    size: core::mem::size_of::<PolicyDecisionBlock>(),
};

extern "C" fn capture_policy_decision(block: *mut PolicyDecisionBlock, policy: isize) {
    if !block.is_null() {
        let slot = unsafe { (*block).decision };
        if !slot.is_null() {
            unsafe { (*slot).store(policy, Ordering::Release) };
        }
    }
}

fn handle_decide_policy(wv_id: usize, uri: &str) -> bool {
    let nav_del = WK_WEBVIEWS
        .lock()
        .unwrap()
        .get(&wv_id)
        .map(|s| s.navigation_delegate)
        .unwrap_or(0);
    if nav_del == 0 {
        return true;
    }
    let sel = sel_register_name(c"webView:decidePolicyForNavigationAction:decisionHandler:".as_ptr());
    let imp = resolve_macho_imp(nav_del as *mut c_void, sel);
    if imp == 0 {
        return true;
    }

    let req_obj = build_nsurl_request(uri, "GET", &[], &[]);
    let frame_obj = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_WKFRAMEINFO) as *mut c_void);
    WK_FRAME_INFOS.lock().unwrap().insert(
        frame_obj as usize,
        FrameInfoState {
            is_main_frame: true,
            request_obj: req_obj as usize,
            webview: wv_id,
        },
    );
    let action_obj =
        objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_WKNAVIGATIONACTION) as *mut c_void);
    WK_NAV_ACTIONS.lock().unwrap().insert(
        action_obj as usize,
        NavActionState {
            request_obj: req_obj as usize,
            nav_type: -1, // WKNavigationTypeOther
            source_frame: frame_obj as usize,
            target_frame: frame_obj as usize,
        },
    );

    let result = AtomicIsize::new(1); // default Allow
    let mut block = PolicyDecisionBlock {
        isa: (&raw const NS_CONCRETE_STACK_BLOCK) as *const c_void,
        flags: 0,
        reserved: 0,
        invoke: capture_policy_decision,
        descriptor: &raw const POLICY_BLOCK_DESC,
        decision: &raw const result,
    };
    let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void, *mut c_void) =
        unsafe { core::mem::transmute(imp) };
    f(
        nav_del as *mut c_void,
        sel,
        wv_id as *mut c_void,
        action_obj,
        (&raw mut block) as *mut c_void,
    );
    result.load(Ordering::Acquire) != 0
}

fn find_nswin_for_webview(wv_id: usize) -> Option<usize> {
    NSWIN_TO_WEBVIEW
        .lock()
        .unwrap()
        .iter()
        .find_map(|(&nswin, &w)| if w == wv_id { Some(nswin) } else { None })
}

fn handle_window_resized(wv_id: usize, width: i32, height: i32) {
    if let Some(nswin) = find_nswin_for_webview(wv_id) {
        let mut frames = WINDOW_FRAMES.lock();
        if let Some(r) = frames.get_mut(&nswin) {
            r.size.width = width as f64;
            r.size.height = height as f64;
        }
        frames.insert(
            wv_id,
            darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                size: darwin_gui::coregraphics::CGSize {
                    width: width as f64,
                    height: height as f64,
                },
            },
        );
        drop(frames);
        post_ns_notification("NSWindowDidResizeNotification", nswin as *mut c_void);
        invoke_window_delegate_sel(nswin, c"windowDidResize:");
    }
}

fn handle_window_closed(wv_id: usize) {
    if let Some(nswin) = find_nswin_for_webview(wv_id) {
        let sel = sel_register_name(c"performClose:".as_ptr());
        let _ = msg_send1(nswin as *mut c_void, sel, core::ptr::null_mut());
    }
}

fn handle_js_eval_complete(eval_id: u64, result: Option<WebKitJsValue>, error: Option<String>) {
    let Some(block_ptr) = PENDING_JS_EVALS.lock().unwrap().remove(&eval_id) else {
        return;
    };
    if let Some(err_msg) = error {
        let err_obj = create_wk_error(&err_msg);
        invoke_js_completion_block(block_ptr, core::ptr::null_mut(), err_obj);
    } else {
        let res_obj = result
            .map(js_value_to_ns_object)
            .unwrap_or(core::ptr::null_mut());
        invoke_js_completion_block(block_ptr, res_obj, core::ptr::null_mut());
    }
}

// ============================================================================
// NSWindow / View Attachment Hooks
// ============================================================================

pub(in crate::objc) fn is_webkit_hosted_window(nswin: usize) -> bool {
    NSWIN_TO_WEBVIEW.lock().unwrap().contains_key(&nswin) && host_available()
}

pub(in crate::objc) fn on_webview_attached_to_window(view: usize, nswin: usize) {
    if !WK_WEBVIEWS.lock().unwrap().contains_key(&view) {
        return;
    }
    NSWIN_TO_WEBVIEW.lock().unwrap().insert(nswin, view);
    if !host_available() {
        return;
    }
    if let Some(wid) = win_id_for_window(nswin) {
        darwin_gui::x11_backend::hide_window(wid);
    }
    let title = WINDOW_TITLES
        .lock()
        .get(&nswin)
        .cloned()
        .unwrap_or_else(|| "macrun".to_string());
    let r = window_frame_or_default(nswin);
    let visible = WINDOW_VISIBLE.lock().get(&nswin).copied().unwrap_or(false);
    host_wk::attach_window(view, &title, r.size.width.round() as i32, r.size.height.round() as i32, visible);
}

pub(in crate::objc) fn on_webview_detached_from_window(view: usize) {
    NSWIN_TO_WEBVIEW.lock().unwrap().retain(|_, &mut w| w != view);
}

pub(in crate::objc) fn on_nswindow_show(nswin: usize) {
    if let Some(&wv) = NSWIN_TO_WEBVIEW.lock().unwrap().get(&nswin) {
        let title = WINDOW_TITLES
            .lock()
            .get(&nswin)
            .cloned()
            .unwrap_or_else(|| "macrun".to_string());
        let r = window_frame_or_default(nswin);
        host_wk::attach_window(wv, &title, r.size.width.round() as i32, r.size.height.round() as i32, true);
    }
}

pub(in crate::objc) fn on_nswindow_hide(nswin: usize) {
    if let Some(&wv) = NSWIN_TO_WEBVIEW.lock().unwrap().get(&nswin) {
        host_wk::hide_window(wv);
    }
}

pub(in crate::objc) fn on_nswindow_close(nswin: usize) {
    if let Some(wv) = NSWIN_TO_WEBVIEW.lock().unwrap().remove(&nswin) {
        host_wk::hide_window(wv);
    }
}

pub(in crate::objc) fn on_nswindow_set_title(nswin: usize, title: &str) {
    if let Some(&wv) = NSWIN_TO_WEBVIEW.lock().unwrap().get(&nswin) {
        host_wk::set_window_title(wv, title);
    }
}

pub(in crate::objc) fn on_nswindow_set_size(nswin: usize, width: i32, height: i32) {
    if let Some(&wv) = NSWIN_TO_WEBVIEW.lock().unwrap().get(&nswin) {
        host_wk::set_window_size(wv, width, height);
    }
}

pub(in crate::objc) fn purge_object(ptr: usize) {
    let was_wv = WK_WEBVIEWS.lock().unwrap().remove(&ptr).is_some();
    if was_wv {
        NSWIN_TO_WEBVIEW.lock().unwrap().retain(|_, &mut w| w != ptr);
        host_wk::destroy_webview(ptr);
    }
    WK_CONFIGS.lock().unwrap().remove(&ptr);
    WK_DATA_STORES.lock().unwrap().remove(&ptr);
    WK_USER_CONTROLLERS.lock().unwrap().remove(&ptr);
    WK_USER_SCRIPTS.lock().unwrap().remove(&ptr);
    WK_PREFERENCES.lock().unwrap().remove(&ptr);
    WK_WEBPAGE_PREFS.lock().unwrap().remove(&ptr);
    WK_SCHEME_TASKS.lock().unwrap().remove(&ptr);
    WK_SCRIPT_MESSAGES.lock().unwrap().remove(&ptr);
    WK_NAV_ACTIONS.lock().unwrap().remove(&ptr);
    WK_NAV_RESPONSES.lock().unwrap().remove(&ptr);
    WK_FRAME_INFOS.lock().unwrap().remove(&ptr);
}

// ============================================================================
// Objective-C Selector Dispatcher
// ============================================================================

#[allow(clippy::too_many_arguments)]
pub(in crate::objc) fn try_dispatch_selector(
    self_obj: *mut c_void,
    sname: &str,
    a1: *mut c_void,
    a2: usize,
    a3: usize,
    _a4: usize,
    xmm0: f64,
    stack_rect: darwin_gui::coregraphics::CGRect,
) -> Option<*mut c_void> {
    if !is_webkit_receiver(self_obj) {
        return None;
    }
    let addr = self_obj as usize;

    match sname {
        // --- WKWebsiteDataStore ---
        "defaultDataStore" => Some(ensure_default_data_store()),
        "nonPersistentDataStore" => {
            let obj = objc_alloc(
                (&raw const crate::objc_extra::OBJC_CLASS_WKWEBSITEDATASTORE) as *mut c_void,
            );
            WK_DATA_STORES.lock().unwrap().insert(
                obj as usize,
                DataStoreState {
                    persistent: false,
                    identifier: None,
                },
            );
            Some(obj)
        }
        "dataStoreForIdentifier:" => {
            let id = if !a1.is_null() {
                let s = msg_send0(a1, c"UUIDString");
                cf::read_cf_string(s).or_else(|| cf::read_cf_string(a1))
            } else {
                None
            };
            let obj = objc_alloc(
                (&raw const crate::objc_extra::OBJC_CLASS_WKWEBSITEDATASTORE) as *mut c_void,
            );
            WK_DATA_STORES.lock().unwrap().insert(
                obj as usize,
                DataStoreState {
                    persistent: true,
                    identifier: id,
                },
            );
            Some(obj)
        }
        "isPersistent" => {
            let p = WK_DATA_STORES
                .lock()
                .unwrap()
                .get(&addr)
                .map(|s| s.persistent)
                .unwrap_or(true);
            Some((if p { 1usize } else { 0usize }) as *mut c_void)
        }
        "httpCookieStore" => Some(objc_alloc(
            (&raw const crate::objc_extra::OBJC_CLASS_WKHTTPCOOKIESTORE) as *mut c_void,
        )),

        // --- WKWebViewConfiguration ---
        "userContentController" => {
            ensure_config_state(addr);
            let existing = WK_CONFIGS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|c| c.ucc)
                .unwrap_or(0);
            if existing != 0 {
                Some(existing as *mut c_void)
            } else {
                let ucc = alloc_user_controller();
                WK_CONFIGS.lock().unwrap().entry(addr).or_default().ucc = ucc as usize;
                Some(ucc)
            }
        }
        "setUserContentController:" => {
            WK_CONFIGS.lock().unwrap().entry(addr).or_default().ucc = a1 as usize;
            Some(core::ptr::null_mut())
        }
        "websiteDataStore" => {
            ensure_config_state(addr);
            let existing = WK_CONFIGS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|c| c.data_store)
                .unwrap_or(0);
            if existing != 0 {
                Some(existing as *mut c_void)
            } else {
                let ds = ensure_default_data_store();
                WK_CONFIGS
                    .lock()
                    .unwrap()
                    .entry(addr)
                    .or_default()
                    .data_store = ds as usize;
                Some(ds)
            }
        }
        "setWebsiteDataStore:" => {
            WK_CONFIGS
                .lock()
                .unwrap()
                .entry(addr)
                .or_default()
                .data_store = a1 as usize;
            Some(core::ptr::null_mut())
        }
        "preferences" => {
            ensure_config_state(addr);
            let existing = WK_CONFIGS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|c| c.prefs)
                .unwrap_or(0);
            if existing != 0 {
                Some(existing as *mut c_void)
            } else {
                let p = alloc_preferences();
                WK_CONFIGS.lock().unwrap().entry(addr).or_default().prefs = p as usize;
                Some(p)
            }
        }
        "setPreferences:" => {
            WK_CONFIGS.lock().unwrap().entry(addr).or_default().prefs = a1 as usize;
            Some(core::ptr::null_mut())
        }
        "defaultWebpagePreferences" => {
            ensure_config_state(addr);
            let existing = WK_CONFIGS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|c| c.webpage_prefs)
                .unwrap_or(0);
            if existing != 0 {
                Some(existing as *mut c_void)
            } else {
                let wp = alloc_webpage_prefs();
                WK_CONFIGS
                    .lock()
                    .unwrap()
                    .entry(addr)
                    .or_default()
                    .webpage_prefs = wp as usize;
                Some(wp)
            }
        }
        "setDefaultWebpagePreferences:" => {
            WK_CONFIGS
                .lock()
                .unwrap()
                .entry(addr)
                .or_default()
                .webpage_prefs = a1 as usize;
            Some(core::ptr::null_mut())
        }
        "setURLSchemeHandler:forURLScheme:" => {
            if let Some(scheme) = cf::read_cf_string(a2 as *const c_void) {
                if !scheme.is_empty() {
                    let mut g = WK_CONFIGS.lock().unwrap();
                    let cfg = g.entry(addr).or_default();
                    cfg.scheme_handlers
                        .retain(|(s, _)| !s.eq_ignore_ascii_case(&scheme));
                    if !a1.is_null() {
                        cfg.scheme_handlers.push((scheme, a1 as usize));
                    }
                }
            }
            Some(core::ptr::null_mut())
        }
        "urlSchemeHandlerForURLScheme:" | "URLSchemeHandlerForURLScheme:" => {
            let scheme = cf::read_cf_string(a1).unwrap_or_default();
            let h = WK_CONFIGS
                .lock()
                .unwrap()
                .get(&addr)
                .and_then(|c| {
                    c.scheme_handlers
                        .iter()
                        .find(|(s, _)| s.eq_ignore_ascii_case(&scheme))
                        .map(|&(_, h)| h)
                })
                .unwrap_or(0);
            Some(h as *mut c_void)
        }
        "applicationNameForUserAgent" => {
            let ua = WK_CONFIGS
                .lock()
                .unwrap()
                .get(&addr)
                .and_then(|c| c.app_name_for_ua.clone());
            Some(ua.map_or(core::ptr::null_mut(), |s| cf::create_cf_string_from_str(&s)))
        }
        "setApplicationNameForUserAgent:" => {
            WK_CONFIGS
                .lock()
                .unwrap()
                .entry(addr)
                .or_default()
                .app_name_for_ua = cf::read_cf_string(a1);
            Some(core::ptr::null_mut())
        }
        "setAllowsAirPlayForMediaPlayback:"
        | "setSuppressesIncrementalRendering:"
        | "setMediaTypesRequiringUserActionForPlayback:" => Some(core::ptr::null_mut()),

        // --- WKPreferences ---
        "javaScriptEnabled" => {
            let on = WK_PREFERENCES
                .lock()
                .unwrap()
                .get(&addr)
                .map(|p| p.js_enabled)
                .unwrap_or(true);
            Some((if on { 1usize } else { 0usize }) as *mut c_void)
        }
        "setJavaScriptEnabled:" => {
            WK_PREFERENCES
                .lock()
                .unwrap()
                .entry(addr)
                .or_default()
                .js_enabled = (a1 as usize) != 0;
            Some(core::ptr::null_mut())
        }
        "setJavaScriptCanOpenWindowsAutomatically:" => {
            WK_PREFERENCES
                .lock()
                .unwrap()
                .entry(addr)
                .or_default()
                .js_can_open_windows = (a1 as usize) != 0;
            Some(core::ptr::null_mut())
        }

        // --- WKWebpagePreferences ---
        "allowsContentJavaScript" => {
            let on = WK_WEBPAGE_PREFS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|p| p.allows_content_js)
                .unwrap_or(true);
            Some((if on { 1usize } else { 0usize }) as *mut c_void)
        }
        "setAllowsContentJavaScript:" => {
            WK_WEBPAGE_PREFS
                .lock()
                .unwrap()
                .entry(addr)
                .or_default()
                .allows_content_js = (a1 as usize) != 0;
            Some(core::ptr::null_mut())
        }
        "preferredContentMode" => {
            let m = WK_WEBPAGE_PREFS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|p| p.preferred_content_mode)
                .unwrap_or(0);
            Some(m as usize as *mut c_void)
        }
        "setPreferredContentMode:" => {
            WK_WEBPAGE_PREFS
                .lock()
                .unwrap()
                .entry(addr)
                .or_default()
                .preferred_content_mode = a1 as isize;
            Some(core::ptr::null_mut())
        }

        // --- WKUserScript ---
        "initWithSource:injectionTime:forMainFrameOnly:" => {
            let source = cf::read_cf_string(a1).unwrap_or_default();
            WK_USER_SCRIPTS.lock().unwrap().insert(
                addr,
                UserScriptState {
                    source,
                    injection_time: if a2 != 0 { 1 } else { 0 },
                    for_main_frame_only: a3 != 0,
                },
            );
            Some(self_obj)
        }
        "source" => {
            let s = WK_USER_SCRIPTS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|u| u.source.clone())
                .unwrap_or_default();
            Some(cf::create_cf_string_from_str(&s))
        }
        "injectionTime" => {
            let t = WK_USER_SCRIPTS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|u| u.injection_time)
                .unwrap_or(0);
            Some(t as usize as *mut c_void)
        }
        "isForMainFrameOnly" => {
            let f = WK_USER_SCRIPTS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|u| u.for_main_frame_only)
                .unwrap_or(true);
            Some((if f { 1usize } else { 0usize }) as *mut c_void)
        }

        // --- WKUserContentController ---
        "addUserScript:" => {
            if !a1.is_null() {
                WK_USER_CONTROLLERS
                    .lock()
                    .unwrap()
                    .entry(addr)
                    .or_default()
                    .scripts
                    .push(a1 as usize);
                let script_opt = WK_USER_SCRIPTS.lock().unwrap().get(&(a1 as usize)).cloned();
                if let Some(us) = script_opt {
                    let matching_wvs: Vec<usize> = {
                        let cfgs = WK_CONFIGS.lock().unwrap();
                        let wvs = WK_WEBVIEWS.lock().unwrap();
                        wvs.iter()
                            .filter(|(_, w)| cfgs.get(&w.config).is_some_and(|c| c.ucc == addr))
                            .map(|(&id, _)| id)
                            .collect()
                    };
                    let hscript = WebViewUserScript {
                        source: us.source,
                        injection_time: us.injection_time,
                        for_main_frame_only: us.for_main_frame_only,
                    };
                    for wv_id in matching_wvs {
                        host_wk::add_user_script(wv_id, &hscript);
                    }
                }
            }
            Some(core::ptr::null_mut())
        }
        "userScripts" => {
            let items: Vec<*const c_void> = WK_USER_CONTROLLERS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|u| u.scripts.iter().map(|&p| p as *const c_void).collect())
                .unwrap_or_default();
            Some(cf::cf_array_create(
                core::ptr::null(),
                items.as_ptr(),
                items.len() as isize,
                core::ptr::null(),
            ))
        }
        "removeAllUserScripts" => {
            WK_USER_CONTROLLERS
                .lock()
                .unwrap()
                .entry(addr)
                .or_default()
                .scripts
                .clear();
            Some(core::ptr::null_mut())
        }
        "addScriptMessageHandler:name:" => {
            if !a1.is_null() {
                if let Some(name) = cf::read_cf_string(a2 as *const c_void) {
                    {
                        let mut g = WK_USER_CONTROLLERS.lock().unwrap();
                        let ucc = g.entry(addr).or_default();
                        ucc.handlers.retain(|(n, _)| n != &name);
                        ucc.handlers.push((name.clone(), a1 as usize));
                    }
                    let matching_wvs: Vec<usize> = {
                        let cfgs = WK_CONFIGS.lock().unwrap();
                        let wvs = WK_WEBVIEWS.lock().unwrap();
                        wvs.iter()
                            .filter(|(_, w)| cfgs.get(&w.config).is_some_and(|c| c.ucc == addr))
                            .map(|(&id, _)| id)
                            .collect()
                    };
                    for wv_id in matching_wvs {
                        host_wk::add_script_message_handler(wv_id, &name);
                    }
                }
            }
            Some(core::ptr::null_mut())
        }
        "removeScriptMessageHandlerForName:" => {
            if let Some(name) = cf::read_cf_string(a1) {
                WK_USER_CONTROLLERS
                    .lock()
                    .unwrap()
                    .entry(addr)
                    .or_default()
                    .handlers
                    .retain(|(n, _)| n != &name);
            }
            Some(core::ptr::null_mut())
        }

        // --- WKWebView ---
        "initWithFrame:configuration:" => {
            let r = sanitize_view_rect(stack_rect);
            WINDOW_FRAMES.lock().insert(addr, r);

            let cfg_ptr = if !a1.is_null() {
                a1 as usize
            } else {
                objc_alloc(
                    (&raw const crate::objc_extra::OBJC_CLASS_WKWEBVIEWCONFIGURATION)
                        as *mut c_void,
                ) as usize
            };
            ensure_config_state(cfg_ptr);

            let cfg = WK_CONFIGS.lock().unwrap().get(&cfg_ptr).cloned().unwrap_or_default();
            let ds = WK_DATA_STORES
                .lock()
                .unwrap()
                .get(&cfg.data_store)
                .cloned()
                .unwrap_or(DataStoreState {
                    persistent: true,
                    identifier: None,
                });
            let prefs = WK_PREFERENCES
                .lock()
                .unwrap()
                .get(&cfg.prefs)
                .cloned()
                .unwrap_or_default();
            let ucc = WK_USER_CONTROLLERS
                .lock()
                .unwrap()
                .get(&cfg.ucc)
                .cloned()
                .unwrap_or_default();
            let user_scripts: Vec<WebViewUserScript> = {
                let us_map = WK_USER_SCRIPTS.lock().unwrap();
                ucc.scripts
                    .iter()
                    .filter_map(|p| {
                        us_map.get(p).map(|u| WebViewUserScript {
                            source: u.source.clone(),
                            injection_time: u.injection_time,
                            for_main_frame_only: u.for_main_frame_only,
                        })
                    })
                    .collect()
            };
            let custom_schemes: Vec<String> =
                cfg.scheme_handlers.iter().map(|(s, _)| s.clone()).collect();
            let script_handlers: Vec<String> =
                ucc.handlers.iter().map(|(n, _)| n.clone()).collect();

            let (data_dir, cache_dir) = if ds.persistent {
                let bid = current_bundle_id();
                let suffix = ds.identifier.as_deref().unwrap_or("default");
                let d = darwin_sys::vfs::translate_path_str(&format!(
                    "/Users/user/Library/WebKit/{bid}/{suffix}/data"
                ));
                let c = darwin_sys::vfs::translate_path_str(&format!(
                    "/Users/user/Library/WebKit/{bid}/{suffix}/cache"
                ));
                (Some(d), Some(c))
            } else {
                (None, None)
            };

            ensure_webkit_callbacks();
            let host_created = if host_available() {
                host_wk::create_webview(
                    addr,
                    WebViewCreateConfig {
                        width: r.size.width.round() as i32,
                        height: r.size.height.round() as i32,
                        ephemeral: !ds.persistent,
                        data_dir,
                        cache_dir,
                        custom_schemes,
                        user_scripts,
                        script_handlers,
                        developer_extras: prefs.developer_extras,
                        user_agent: cfg.app_name_for_ua.clone(),
                        bg_rgba: None,
                    },
                )
            } else {
                false
            };

            WK_WEBVIEWS.lock().unwrap().insert(
                addr,
                WebViewState {
                    config: cfg_ptr,
                    navigation_delegate: 0,
                    ui_delegate: 0,
                    custom_user_agent: None,
                    last_requested_url: None,
                    zoom_level: 1.0,
                    inspectable: prefs.developer_extras,
                    allows_magnification: false,
                    draws_background: true,
                    host_created,
                },
            );
            Some(self_obj)
        }
        "configuration" => {
            let cfg_ptr = WK_WEBVIEWS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|w| w.config)
                .unwrap_or(0);
            Some(cfg_ptr as *mut c_void)
        }
        "loadRequest:" => {
            let url = URL_REQUESTS
                .lock()
                .get(&(a1 as usize))
                .map(|r| r.url.clone())
                .unwrap_or_default();
            if !url.is_empty() {
                WK_WEBVIEWS
                    .lock()
                    .unwrap()
                    .entry(addr)
                    .or_default()
                    .last_requested_url = Some(url.clone());
                host_wk::load_uri(addr, &url);
            }
            Some(objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_WKNAVIGATION) as *mut c_void))
        }
        "loadHTMLString:baseURL:" => {
            if let Some(html) = cf::read_cf_string(a1) {
                WK_WEBVIEW_HTML.lock().insert(addr, html.clone());
                let base = if a2 != 0 {
                    let s = read_url_str(a2 as *mut c_void);
                    if s.is_empty() { None } else { Some(s) }
                } else {
                    None
                };
                WK_WEBVIEWS
                    .lock()
                    .unwrap()
                    .entry(addr)
                    .or_default()
                    .last_requested_url =
                    Some(base.clone().unwrap_or_else(|| "about:blank".to_string()));
                host_wk::load_html(addr, &html, base.as_deref());
            }
            Some(objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_WKNAVIGATION) as *mut c_void))
        }
        "evaluateJavaScript:completionHandler:" => {
            let js = cf::read_cf_string(a1).unwrap_or_default();
            let host_created = WK_WEBVIEWS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|w| w.host_created)
                .unwrap_or(false);
            if host_created && host_available() {
                let eval_id = if a2 != 0 && is_valid_ptr(a2) {
                    let copied = crate::dispatch::block_copy(a2 as *mut c_void) as usize;
                    let id = NEXT_JS_EVAL_ID.fetch_add(1, Ordering::Relaxed);
                    PENDING_JS_EVALS.lock().unwrap().insert(id, copied);
                    Some(id)
                } else {
                    None
                };
                host_wk::evaluate_javascript(addr, &js, eval_id);
            } else if a2 != 0 && is_valid_ptr(a2) {
                invoke_js_completion_block(a2, core::ptr::null_mut(), core::ptr::null_mut());
            }
            Some(core::ptr::null_mut())
        }
        "navigationDelegate" => {
            let d = WK_WEBVIEWS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|w| w.navigation_delegate)
                .unwrap_or(0);
            Some(d as *mut c_void)
        }
        "setNavigationDelegate:" => {
            WK_WEBVIEWS
                .lock()
                .unwrap()
                .entry(addr)
                .or_default()
                .navigation_delegate = a1 as usize;
            Some(core::ptr::null_mut())
        }
        "UIDelegate" => {
            let d = WK_WEBVIEWS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|w| w.ui_delegate)
                .unwrap_or(0);
            Some(d as *mut c_void)
        }
        "setUIDelegate:" => {
            WK_WEBVIEWS
                .lock()
                .unwrap()
                .entry(addr)
                .or_default()
                .ui_delegate = a1 as usize;
            Some(core::ptr::null_mut())
        }
        "customUserAgent" => {
            let ua = WK_WEBVIEWS
                .lock()
                .unwrap()
                .get(&addr)
                .and_then(|w| w.custom_user_agent.clone());
            Some(ua.map_or(core::ptr::null_mut(), |s| cf::create_cf_string_from_str(&s)))
        }
        "setCustomUserAgent:" => {
            let ua = cf::read_cf_string(a1);
            WK_WEBVIEWS
                .lock()
                .unwrap()
                .entry(addr)
                .or_default()
                .custom_user_agent = ua.clone();
            if let Some(ref u) = ua {
                host_wk::set_user_agent(addr, u);
            }
            Some(core::ptr::null_mut())
        }
        "reload" => {
            host_wk::reload(addr);
            Some(core::ptr::null_mut())
        }
        "stopLoading" => {
            host_wk::stop_loading(addr);
            Some(core::ptr::null_mut())
        }
        "goBack" => {
            host_wk::go_back(addr);
            Some(core::ptr::null_mut())
        }
        "goForward" => {
            host_wk::go_forward(addr);
            Some(core::ptr::null_mut())
        }
        "canGoBack" => {
            Some((if host_wk::can_go_back(addr) { 1usize } else { 0usize }) as *mut c_void)
        }
        "canGoForward" => {
            Some((if host_wk::can_go_forward(addr) { 1usize } else { 0usize }) as *mut c_void)
        }
        "pageZoom" => {
            let z = host_wk::get_zoom_level(addr);
            let _ = z;
            Some(core::ptr::null_mut())
        }
        "setPageZoom:" => {
            if xmm0 > 0.0 && xmm0.is_finite() {
                WK_WEBVIEWS
                    .lock()
                    .unwrap()
                    .entry(addr)
                    .or_default()
                    .zoom_level = xmm0;
                host_wk::set_zoom_level(addr, xmm0);
            }
            Some(core::ptr::null_mut())
        }
        "isInspectable" => {
            let v = WK_WEBVIEWS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|w| w.inspectable)
                .unwrap_or(false);
            Some((if v { 1usize } else { 0usize }) as *mut c_void)
        }
        "setInspectable:" => {
            let on = (a1 as usize) != 0;
            WK_WEBVIEWS
                .lock()
                .unwrap()
                .entry(addr)
                .or_default()
                .inspectable = on;
            host_wk::set_developer_extras(addr, on);
            Some(core::ptr::null_mut())
        }
        "setAllowsBackForwardNavigationGestures:" | "setAllowsLinkPreview:" => {
            Some(core::ptr::null_mut())
        }
        "allowsMagnification" => {
            let v = WK_WEBVIEWS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|w| w.allows_magnification)
                .unwrap_or(false);
            Some((if v { 1usize } else { 0usize }) as *mut c_void)
        }
        "setAllowsMagnification:" => {
            WK_WEBVIEWS
                .lock()
                .unwrap()
                .entry(addr)
                .or_default()
                .allows_magnification = (a1 as usize) != 0;
            Some(core::ptr::null_mut())
        }

        // --- WKURLSchemeTask ---
        "request" => {
            if let Some(t) = WK_SCHEME_TASKS.lock().unwrap().get(&addr) {
                return Some(t.request_obj as *mut c_void);
            }
            if let Some(a) = WK_NAV_ACTIONS.lock().unwrap().get(&addr) {
                return Some(a.request_obj as *mut c_void);
            }
            if let Some(f) = WK_FRAME_INFOS.lock().unwrap().get(&addr) {
                return Some(f.request_obj as *mut c_void);
            }
            Some(core::ptr::null_mut())
        }
        "didReceiveResponse:" => {
            if !a1.is_null() {
                let (status, mime, headers) = if let Some(st) =
                    HTTP_URL_RESPONSES.lock().get(&(a1 as usize)).cloned()
                {
                    (st.status_code.max(100) as u32, st.mime_type, st.headers)
                } else {
                    let sc = msg_send0(a1, c"statusCode") as usize as u32;
                    let mt = cf::read_cf_string(msg_send0(a1, c"MIMEType"))
                        .unwrap_or_else(|| "application/octet-stream".to_string());
                    let hdr_dict = msg_send0(a1, c"allHeaderFields");
                    let mut hdrs = Vec::new();
                    if !hdr_dict.is_null() {
                        let cnt = cf::cf_dictionary_get_count(hdr_dict);
                        if cnt > 0 {
                            let n = cnt as usize;
                            let mut ks = vec![core::ptr::null::<c_void>(); n];
                            let mut vs = vec![core::ptr::null::<c_void>(); n];
                            cf::cf_dictionary_get_keys_and_values(
                                hdr_dict,
                                ks.as_mut_ptr(),
                                vs.as_mut_ptr(),
                            );
                            for i in 0..n {
                                if let (Some(k), Some(v)) =
                                    (cf::read_cf_string(ks[i]), cf::read_cf_string(vs[i]))
                                {
                                    hdrs.push((k, v));
                                }
                            }
                        }
                    }
                    (if sc >= 100 { sc } else { 200 }, mt, hdrs)
                };
                if let Some(t) = WK_SCHEME_TASKS.lock().unwrap().get_mut(&addr) {
                    t.status_code = status;
                    t.mime_type = mime;
                    t.headers = headers;
                }
            }
            Some(core::ptr::null_mut())
        }
        "didReceiveData:" => {
            if !a1.is_null() {
                let len = cf::cf_data_get_length(a1).max(0) as usize;
                let ptr = cf::cf_data_get_byte_ptr(a1);
                if !ptr.is_null() && len > 0 {
                    let slice = unsafe { core::slice::from_raw_parts(ptr, len) };
                    if let Some(t) = WK_SCHEME_TASKS.lock().unwrap().get_mut(&addr) {
                        t.body.extend_from_slice(slice);
                    }
                }
            }
            Some(core::ptr::null_mut())
        }
        "didFinish" => {
            let task = {
                let mut g = WK_SCHEME_TASKS.lock().unwrap();
                if let Some(t) = g.get_mut(&addr) {
                    if t.finished {
                        None
                    } else {
                        t.finished = true;
                        Some((
                            t.host_task_id,
                            t.status_code,
                            t.mime_type.clone(),
                            t.headers.clone(),
                            std::mem::take(&mut t.body),
                        ))
                    }
                } else {
                    None
                }
            };
            if let Some((tid, status, mime, headers, body)) = task {
                host_wk::finish_uri_scheme_task(tid, status, mime, headers, body);
            }
            Some(core::ptr::null_mut())
        }
        "didFailWithError:" => {
            let task_id = {
                let mut g = WK_SCHEME_TASKS.lock().unwrap();
                g.get_mut(&addr).and_then(|t| {
                    if t.finished {
                        None
                    } else {
                        t.finished = true;
                        Some(t.host_task_id)
                    }
                })
            };
            if let Some(tid) = task_id {
                let msg = if !a1.is_null() {
                    cf::read_cf_string(msg_send0(a1, c"localizedDescription"))
                        .unwrap_or_else(|| "URL scheme task failed".to_string())
                } else {
                    "URL scheme task failed".to_string()
                };
                host_wk::fail_uri_scheme_task(tid, &msg);
            }
            Some(core::ptr::null_mut())
        }

        // --- WKScriptMessage ---
        "body" => {
            let b = WK_SCRIPT_MESSAGES
                .lock()
                .unwrap()
                .get(&addr)
                .map(|m| m.body)
                .unwrap_or(0);
            Some(b as *mut c_void)
        }
        "name" => {
            let n = WK_SCRIPT_MESSAGES
                .lock()
                .unwrap()
                .get(&addr)
                .map(|m| m.name.clone())
                .unwrap_or_default();
            Some(cf::create_cf_string_from_str(&n))
        }
        "webView" => {
            if let Some(m) = WK_SCRIPT_MESSAGES.lock().unwrap().get(&addr) {
                return Some(m.webview as *mut c_void);
            }
            if let Some(f) = WK_FRAME_INFOS.lock().unwrap().get(&addr) {
                return Some(f.webview as *mut c_void);
            }
            Some(core::ptr::null_mut())
        }
        "frameInfo" => {
            let fi = WK_SCRIPT_MESSAGES
                .lock()
                .unwrap()
                .get(&addr)
                .map(|m| m.frame_info)
                .unwrap_or(0);
            Some(fi as *mut c_void)
        }

        // --- WKNavigationAction / WKNavigationResponse / WKFrameInfo ---
        "navigationType" => {
            let nt = WK_NAV_ACTIONS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|a| a.nav_type)
                .unwrap_or(-1);
            Some(nt as usize as *mut c_void)
        }
        "sourceFrame" => {
            let sf = WK_NAV_ACTIONS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|a| a.source_frame)
                .unwrap_or(0);
            Some(sf as *mut c_void)
        }
        "targetFrame" => {
            let tf = WK_NAV_ACTIONS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|a| a.target_frame)
                .unwrap_or(0);
            Some(tf as *mut c_void)
        }
        "modifierFlags" | "buttonNumber" => Some(core::ptr::null_mut()),
        "response" => {
            let r = WK_NAV_RESPONSES
                .lock()
                .unwrap()
                .get(&addr)
                .map(|nr| nr.response_obj)
                .unwrap_or(0);
            Some(r as *mut c_void)
        }
        "isForMainFrame" => {
            let m = WK_NAV_RESPONSES
                .lock()
                .unwrap()
                .get(&addr)
                .map(|nr| nr.is_main_frame)
                .unwrap_or(true);
            Some((if m { 1usize } else { 0usize }) as *mut c_void)
        }
        "canShowMIMEType" => Some(1usize as *mut c_void),
        "isMainFrame" => {
            let m = WK_FRAME_INFOS
                .lock()
                .unwrap()
                .get(&addr)
                .map(|fi| fi.is_main_frame)
                .unwrap_or(true);
            Some((if m { 1usize } else { 0usize }) as *mut c_void)
        }
        "securityOrigin" => Some(objc_alloc(
            (&raw const crate::objc_extra::OBJC_CLASS_WKSECURITYORIGIN) as *mut c_void,
        )),

        // --- Shared WebKit-scoped properties ---
        "URL" => {
            if let Some(st) = WK_WEBVIEWS.lock().unwrap().get(&addr).cloned() {
                let u = host_wk::get_uri(addr)
                    .filter(|s| !s.is_empty())
                    .or(st.last_requested_url)
                    .unwrap_or_else(|| "about:blank".to_string());
                let s = cf::create_cf_string_from_str(&u);
                return Some(cf::cf_url_create_with_string(
                    core::ptr::null(),
                    s,
                    core::ptr::null(),
                ));
            }
            None
        }
        "title" => {
            if WK_WEBVIEWS.lock().unwrap().contains_key(&addr) {
                let t = host_wk::get_title(addr).unwrap_or_default();
                return Some(cf::create_cf_string_from_str(&t));
            }
            None
        }
        "setValue:forKey:" => {
            let key = cf::read_cf_string(a2 as *const c_void).unwrap_or_default();
            if is_class_or_instance(self_obj, &raw const crate::objc_extra::OBJC_CLASS_WKPREFERENCES)
            {
                let b = read_bool_nsnumber(a1).unwrap_or(false);
                let mut g = WK_PREFERENCES.lock().unwrap();
                let prefs = g.entry(addr).or_default();
                match key.as_str() {
                    "developerExtrasEnabled" => prefs.developer_extras = b,
                    "allowFileAccessFromFileURLs" => prefs.allow_file_access = b,
                    _ => {}
                }
                return Some(core::ptr::null_mut());
            }
            if WK_WEBVIEWS.lock().unwrap().contains_key(&addr) && key == "drawsBackground" {
                let draw = read_bool_nsnumber(a1).unwrap_or(true);
                WK_WEBVIEWS
                    .lock()
                    .unwrap()
                    .entry(addr)
                    .or_default()
                    .draws_background = draw;
                if !draw {
                    host_wk::set_background_rgba(addr, [0.0, 0.0, 0.0, 0.0]);
                }
                return Some(core::ptr::null_mut());
            }
            None
        }
        "valueForKey:" => {
            let key = cf::read_cf_string(a1).unwrap_or_default();
            if is_class_or_instance(self_obj, &raw const crate::objc_extra::OBJC_CLASS_WKPREFERENCES)
            {
                let prefs = WK_PREFERENCES.lock().unwrap().get(&addr).cloned().unwrap_or_default();
                match key.as_str() {
                    "developerExtrasEnabled" => {
                        return Some(
                            if prefs.developer_extras {
                                cf::K_CF_BOOLEAN_TRUE.0
                            } else {
                                cf::K_CF_BOOLEAN_FALSE.0
                            } as *mut c_void,
                        );
                    }
                    "allowFileAccessFromFileURLs" => {
                        return Some(
                            if prefs.allow_file_access {
                                cf::K_CF_BOOLEAN_TRUE.0
                            } else {
                                cf::K_CF_BOOLEAN_FALSE.0
                            } as *mut c_void,
                        );
                    }
                    _ => {}
                }
            }
            if WK_WEBVIEWS.lock().unwrap().contains_key(&addr) && key == "drawsBackground" {
                let draw = WK_WEBVIEWS
                    .lock()
                    .unwrap()
                    .get(&addr)
                    .map(|w| w.draws_background)
                    .unwrap_or(true);
                return Some(
                    if draw {
                        cf::K_CF_BOOLEAN_TRUE.0
                    } else {
                        cf::K_CF_BOOLEAN_FALSE.0
                    } as *mut c_void,
                );
            }
            None
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webkit_classes_configuration_scripts_and_scheme_task() {
        // 1. WKWebsiteDataStore
        let ds_cls = (&raw const crate::objc_extra::OBJC_CLASS_WKWEBSITEDATASTORE) as *mut c_void;
        let ds_def = msg_send0(ds_cls, c"defaultDataStore");
        let ds_eph = msg_send0(ds_cls, c"nonPersistentDataStore");
        assert!(!ds_def.is_null() && !ds_eph.is_null());
        assert_eq!(msg_send0(ds_def, c"isPersistent") as usize, 1);
        assert_eq!(msg_send0(ds_eph, c"isPersistent") as usize, 0);
        let ds_id = msg_send1(
            ds_cls,
            sel_register_name(c"dataStoreForIdentifier:".as_ptr()),
            cf::create_cf_string_from_str("11111111-2222-3333-4444-555555555555"),
        );
        assert!(!ds_id.is_null());
        assert_eq!(msg_send0(ds_id, c"isPersistent") as usize, 1);

        // 2. WKWebViewConfiguration lazy sub-objects + scheme handler
        let cfg = msg_send0(
            (&raw const crate::objc_extra::OBJC_CLASS_WKWEBVIEWCONFIGURATION) as *mut c_void,
            c"new",
        );
        let ucc = msg_send0(cfg, c"userContentController");
        let ds = msg_send0(cfg, c"websiteDataStore");
        let prefs = msg_send0(cfg, c"preferences");
        let wprefs = msg_send0(cfg, c"defaultWebpagePreferences");
        assert!(!ucc.is_null() && !ds.is_null() && !prefs.is_null() && !wprefs.is_null());

        let svk: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        svk(
            prefs,
            sel_register_name(c"setValue:forKey:".as_ptr()),
            cf::K_CF_BOOLEAN_TRUE.0 as *mut c_void,
            cf::create_cf_string_from_str("developerExtrasEnabled"),
        );
        assert_eq!(
            msg_send1(
                prefs,
                sel_register_name(c"valueForKey:".as_ptr()),
                cf::create_cf_string_from_str("developerExtrasEnabled")
            ),
            cf::K_CF_BOOLEAN_TRUE.0 as *mut c_void
        );
        msg_send1(
            wprefs,
            sel_register_name(c"setAllowsContentJavaScript:".as_ptr()),
            0usize as *mut c_void,
        );
        assert_eq!(msg_send0(wprefs, c"allowsContentJavaScript") as usize, 0);

        let dummy_handler = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
        let set_scheme: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        set_scheme(
            cfg,
            sel_register_name(c"setURLSchemeHandler:forURLScheme:".as_ptr()),
            dummy_handler,
            cf::create_cf_string_from_str("tauri"),
        );
        assert_eq!(
            msg_send1(
                cfg,
                sel_register_name(c"urlSchemeHandlerForURLScheme:".as_ptr()),
                cf::create_cf_string_from_str("tauri")
            ),
            dummy_handler
        );

        // 3. WKUserScript + WKUserContentController
        let us_raw = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_WKUSERSCRIPT) as *mut c_void);
        let init_us: extern "C" fn(*mut c_void, *const c_char, *mut c_void, usize, usize) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let us = init_us(
            us_raw,
            sel_register_name(c"initWithSource:injectionTime:forMainFrameOnly:".as_ptr()),
            cf::create_cf_string_from_str("window.__test = 1;"),
            0,
            1,
        );
        msg_send1(ucc, sel_register_name(c"addUserScript:".as_ptr()), us);
        assert_eq!(cf::cf_array_get_count(msg_send0(ucc, c"userScripts")), 1);
        assert_eq!(
            cf::read_cf_string(msg_send0(us, c"source")).as_deref(),
            Some("window.__test = 1;")
        );
        assert_eq!(msg_send0(us, c"isForMainFrameOnly") as usize, 1);

        // 4. WKWebView inherits NSView + respondsToSelector:
        let wv_cls = (&raw const crate::objc_extra::OBJC_CLASS_WKWEBVIEW) as *mut c_void;
        let wv_raw = objc_alloc(wv_cls);
        assert_eq!(
            objc_opt_is_kind_of_class(wv_raw, (&raw const OBJC_CLASS_NSVIEW) as *const c_void),
            1
        );
        let init_wv: extern "C" fn(
            *mut c_void,
            *const c_char,
            darwin_gui::coregraphics::CGRect,
            *mut c_void,
        ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let wv = init_wv(
            wv_raw,
            sel_register_name(c"initWithFrame:configuration:".as_ptr()),
            darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                size: darwin_gui::coregraphics::CGSize {
                    width: 800.0,
                    height: 600.0,
                },
            },
            cfg,
        );
        assert_eq!(wv, wv_raw);
        assert_eq!(
            objc_opt_responds_to_selector(
                wv,
                sel_register_name(c"setInspectable:".as_ptr()) as *const c_void
            ),
            1
        );
        assert_eq!(msg_send0(wv, c"configuration"), cfg);

        // 5. NSHTTPURLResponse initWithURL:statusCode:HTTPVersion:headerFields: + WKURLSchemeTask
        let u = cf::cf_url_create_with_string(
            core::ptr::null(),
            cf::create_cf_string_from_str("tauri://localhost/index.html"),
            core::ptr::null(),
        );
        let hk = cf::create_cf_string_from_str("Content-Type") as *const c_void;
        let hv = cf::create_cf_string_from_str("text/html; charset=utf-8") as *const c_void;
        let hdrs = cf::cf_dictionary_create(
            core::ptr::null(),
            &raw const hk,
            &raw const hv,
            1,
            core::ptr::null(),
            core::ptr::null(),
        );
        let resp_raw = objc_alloc(
            (&raw const crate::objc_extra::OBJC_CLASS_NSHTTPURLRESPONSE) as *mut c_void,
        );
        let init_resp: extern "C" fn(
            *mut c_void,
            *const c_char,
            *mut c_void,
            isize,
            *mut c_void,
            *mut c_void,
        ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let resp = init_resp(
            resp_raw,
            sel_register_name(c"initWithURL:statusCode:HTTPVersion:headerFields:".as_ptr()),
            u,
            200,
            cf::create_cf_string_from_str("HTTP/1.1"),
            hdrs,
        );
        assert_eq!(msg_send0(resp, c"statusCode") as usize, 200);
        assert_eq!(
            cf::read_cf_string(msg_send0(resp, c"MIMEType")).as_deref(),
            Some("text/html")
        );

        let req = build_nsurl_request("tauri://localhost/index.html", "GET", &[], &[]);
        msg_send1(wv, sel_register_name(c"loadRequest:".as_ptr()), req);
        let wv_url = msg_send0(wv, c"URL");
        assert!(!wv_url.is_null());
        assert_eq!(
            cf::read_cf_string(msg_send0(wv_url, c"absoluteString")).as_deref(),
            Some("tauri://localhost/index.html")
        );
        let task = objc_alloc(
            (&raw const crate::objc_extra::OBJC_CLASS_WKURLSCHEMETASK) as *mut c_void,
        );
        WK_SCHEME_TASKS.lock().unwrap().insert(
            task as usize,
            SchemeTaskState {
                host_task_id: 42,
                request_obj: req as usize,
                status_code: 0,
                mime_type: String::new(),
                headers: Vec::new(),
                body: Vec::new(),
                finished: false,
            },
        );
        assert_eq!(msg_send0(task, c"request"), req);
        msg_send1(task, sel_register_name(c"didReceiveResponse:".as_ptr()), resp);
        let body = cf::cf_data_create(core::ptr::null(), b"<h1>hi</h1>".as_ptr(), 11);
        msg_send1(task, sel_register_name(c"didReceiveData:".as_ptr()), body);
        msg_send0(task, c"didFinish");
        let st = WK_SCHEME_TASKS.lock().unwrap().get(&(task as usize)).cloned().unwrap();
        assert!(st.finished);
        assert_eq!(st.status_code, 200);
        assert_eq!(st.mime_type, "text/html");

        // 6. WKScriptMessage JSON body conversion
        let json_obj = js_value_to_ns_object(WebKitJsValue::Json(r#"{"cmd":"ping"}"#.to_string()));
        assert_eq!(
            cf::read_cf_string(cf::cf_dictionary_get_value(
                json_obj,
                cf::create_cf_string_from_str("cmd")
            ))
            .as_deref(),
            Some("ping")
        );
    }
}
