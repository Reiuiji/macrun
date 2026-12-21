use super::*;


pub(super) static SELECTORS: crate::StateMap<String, usize> = crate::StateMap::new();
pub(super) static CLASSES: crate::StateMap<String, usize> = crate::StateMap::new();
pub(crate) static DYNAMIC_METHODS: crate::StateMap<(usize, String), usize> = crate::StateMap::new();
pub(super) static ASSOC_OBJECTS: crate::StateMap<(usize, usize), usize> = crate::StateMap::new();
pub(super) static WINDOW_IDS: crate::StateMap<usize, u64> = crate::StateMap::new();
pub(super) static WINDOW_TITLES: crate::StateMap<usize, String> = crate::StateMap::new();
pub(super) static STATUS_ITEM_BUTTONS: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static WINDOW_FRAMES: crate::StateMap<usize, darwin_gui::coregraphics::CGRect> = crate::StateMap::new();
pub(super) static WINDOW_STYLE_MASKS: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static WINDOW_LEVELS: crate::StateMap<usize, isize> = crate::StateMap::new();
pub(super) static MUTABLE_SETS: crate::StateMap<usize, Vec<usize>> = crate::StateMap::new();
/// `NSEnumerator` backing store: enumerator_ptr -> (items, next_index).
pub(super) static ENUMERATORS: crate::StateMap<usize, (Vec<usize>, usize)> = crate::StateMap::new();
/// `NSValue +valueWithNonretainedObject:` backing store: value_ptr -> wrapped_ptr.
pub(super) static NONRETAINED_VALUES: crate::StateMap<usize, usize> = crate::StateMap::new();
/// `NSIndexSet` / `NSMutableIndexSet` backing store: ptr -> sorted unique indices.
pub(super) static INDEX_SETS: crate::StateMap<usize, Vec<usize>> = crate::StateMap::new();
/// `NSTableView`/`NSOutlineView` selected row index sets: table_ptr -> index_set_ptr.
pub(super) static TABLE_SELECTED_INDEX_SETS: crate::StateMap<usize, usize> = crate::StateMap::new();
/// `NSTextField` placeholder strings: view_ptr -> placeholder text.
pub(super) static TEXT_PLACEHOLDERS: crate::StateMap<usize, String> = crate::StateMap::new();
/// `NSPopUpButton` items: popup_ptr -> Vec<(title, tag)>.
pub(super) static POPUP_ITEMS: crate::StateMap<usize, Vec<(String, isize)>> = crate::StateMap::new();
/// `NSPopUpButton` selected index: popup_ptr -> index.
pub(super) static POPUP_SELECTED: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static VIEW_MENUS: crate::StateMap<usize, usize> = crate::StateMap::new();
/// Per-window first responder (focused NSTextField / NSTextView / NSTableView).
pub(super) static WINDOW_FIRST_RESPONDER: crate::StateMap<usize, usize> = crate::StateMap::new();
/// `NSButton` state (0 = Off, 1 = On, -1 = Mixed).
pub(super) static BUTTON_STATES: crate::StateMap<usize, isize> = crate::StateMap::new();
/// `NSSegmentedControl` selected segment index.
pub(super) static SEGMENTED_SELECTED: crate::StateMap<usize, isize> = crate::StateMap::new();


#[derive(Clone)]
pub(super) struct KvoObserver {
    pub(super) observer: usize,
    pub(super) key_path: String,
    pub(super) context: usize,
}
/// KVO observer table: observed_object_ptr -> Vec<KvoObserver>.
pub(super) static KVO_OBSERVERS: crate::StateMap<usize, Vec<KvoObserver>> = crate::StateMap::new();
/// `NSPredicate +predicateWithBlock:` backing store: predicate_ptr -> block_ptr.
pub(super) static PREDICATE_BLOCKS: crate::StateMap<usize, usize> = crate::StateMap::new();

#[derive(Clone)]
pub(super) struct UndoAction {
    pub(super) target: usize,
    pub(super) selector: usize,
    pub(super) arg: usize,
    pub(super) name: String,
}
#[derive(Default)]
pub(super) struct UndoManagerState {
    pub(super) undo_stack: Vec<UndoAction>,
    pub(super) redo_stack: Vec<UndoAction>,
    pub(super) grouping_level: usize,
    pub(super) groups_by_event: bool,
    pub(super) pending_name: String,
    pub(super) undoing: bool,
    pub(super) redoing: bool,
}
pub(super) static UNDO_MANAGERS: crate::StateMap<usize, UndoManagerState> = crate::StateMap::new();
pub(super) static UNDO_PROXIES: crate::StateMap<usize, (usize, usize)> = crate::StateMap::new();

#[derive(Clone)]
pub(super) struct CaLayerState {
    pub(super) bg_rgba: Option<[u8; 4]>,
    pub(super) border_rgba: Option<[u8; 4]>,
    pub(super) border_width: f64,
    pub(super) corner_radius: f64,
    pub(super) opacity: f64,
    pub(super) sublayers: Vec<usize>,
    pub(super) superlayer: usize,
    pub(super) bounds: darwin_gui::coregraphics::CGRect,
    pub(super) position: darwin_gui::coregraphics::CGPoint,
    pub(super) anchor_point: darwin_gui::coregraphics::CGPoint,
    pub(super) masks_to_bounds: bool,
    pub(super) shadow_rgba: Option<[u8; 4]>,
    pub(super) shadow_opacity: f64,
    pub(super) shadow_radius: f64,
    pub(super) contents_cgimage: usize,
}

impl Default for CaLayerState {
    fn default() -> Self {
        Self {
            bg_rgba: None,
            border_rgba: None,
            border_width: 0.0,
            corner_radius: 0.0,
            opacity: 1.0,
            sublayers: Vec::new(),
            superlayer: 0,
            bounds: darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                size: darwin_gui::coregraphics::CGSize { width: 0.0, height: 0.0 },
            },
            position: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
            anchor_point: darwin_gui::coregraphics::CGPoint { x: 0.5, y: 0.5 },
            masks_to_bounds: false,
            shadow_rgba: None,
            shadow_opacity: 0.0,
            shadow_radius: 3.0,
            contents_cgimage: 0,
        }
    }
}
pub(super) static CA_LAYERS: crate::StateMap<usize, CaLayerState> = crate::StateMap::new();

#[derive(Clone, Copy)]
pub(super) struct LayoutConstraintSpec {
    pub(super) first_item: usize,
    pub(super) first_attr: isize,
    pub(super) relation: isize,
    pub(super) second_item: usize,
    pub(super) second_attr: isize,
    pub(super) multiplier: f64,
    pub(super) constant: f64,
    pub(super) active: bool,
}
pub(super) static LAYOUT_CONSTRAINTS: crate::StateMap<usize, LayoutConstraintSpec> = crate::StateMap::new();

#[derive(Clone)]
pub(super) struct UrlRequestState {
    pub(super) url: String,
    pub(super) method: String,
    pub(super) headers: Vec<(String, String)>,
    pub(super) body: Vec<u8>,
    pub(super) timeout_secs: f64,
    pub(super) cache_policy: usize,
}

#[derive(Clone)]
pub(super) struct UrlSessionConfigState {
    pub(super) additional_headers: Vec<(String, String)>,
    pub(super) timeout_secs: f64,
}

#[derive(Clone)]
pub(super) struct UrlSessionState {
    pub(super) delegate: usize,
    pub(super) delegate_queue: usize,
    pub(super) additional_headers: Vec<(String, String)>,
    pub(super) timeout_secs: f64,
    pub(super) invalidated: bool,
    pub(super) active_tasks: usize,
    pub(super) finish_pending: bool,
}

#[derive(Clone)]
pub(super) struct HttpUrlResponseState {
    pub(super) status_code: i64,
    pub(super) url: String,
    pub(super) headers: Vec<(String, String)>,
    pub(super) expected_content_length: i64,
    pub(super) mime_type: String,
}

#[derive(Clone)]
pub(super) struct UrlSessionTaskSpec {
    pub(super) session: usize,
    pub(super) request: usize,
    pub(super) url: String,
    pub(super) method: String,
    pub(super) headers: Vec<(String, String)>,
    pub(super) body: Vec<u8>,
    pub(super) timeout_secs: f64,
    pub(super) is_download: bool,
    pub(super) completion_block: usize,
    pub(super) delegate: usize,
    pub(super) delegate_queue: usize,
    pub(super) response: usize,
    pub(super) cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    pub(super) started: bool,
}

pub(super) static URL_REQUESTS: crate::StateMap<usize, UrlRequestState> = crate::StateMap::new();
pub(super) static URL_SESSION_CONFIGS: crate::StateMap<usize, UrlSessionConfigState> =
    crate::StateMap::new();
pub(super) static URL_SESSIONS: crate::StateMap<usize, UrlSessionState> = crate::StateMap::new();
pub(super) static HTTP_URL_RESPONSES: crate::StateMap<usize, HttpUrlResponseState> =
    crate::StateMap::new();
pub(super) static URL_SESSION_TASKS: crate::StateMap<usize, UrlSessionTaskSpec> =
    crate::StateMap::new();
#[derive(Clone, Copy)]
pub(super) struct StackViewProps {
    pub(super) is_vertical: bool,
    pub(super) spacing: f64,
    pub(super) detaches_hidden: bool,
}
pub(super) static STACK_VIEW_PROPS: crate::StateMap<usize, StackViewProps> =
    crate::StateMap::new();
pub(super) static NSBUNDLE_PATHS: crate::StateMap<usize, String> = crate::StateMap::new();
pub(super) static NSBUNDLE_CLASS_CACHE: crate::StateMap<String, usize> = crate::StateMap::new();
pub(super) static NSIMAGE_CGIMAGES: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static TAB_VIEW_ITEMS: crate::StateMap<usize, Vec<usize>> = crate::StateMap::new();
pub(super) static TAB_VIEW_SELECTED: crate::StateMap<usize, usize> = crate::StateMap::new();
// AVFoundation state is managed in crate::avfoundation.
pub(super) static MTL_DEVICE_NAMES: crate::StateMap<usize, String> = crate::StateMap::new();

/// Create a Vulkan-backed `MTLDevice` ObjC object exposing the real host GPU name.
pub fn create_vulkan_mtl_device(gpu_name: &str) -> *mut c_void {
    let dev = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    MTL_DEVICE_NAMES.lock()
        .insert(dev as usize, gpu_name.to_string());
    dev
}
#[derive(Clone, Default)]
pub(in crate::objc) struct XpcConnectionState {
    #[allow(dead_code)]
    pub service_name: String,
    pub invalidation_handler: usize,
    pub interruption_handler: usize,
    pub proxy_obj: usize,
    pub resumed: bool,
    pub invalidated: bool,
}

pub(in crate::objc) static XPC_CONNECTIONS: crate::StateMap<usize, XpcConnectionState> =
    crate::StateMap::new();

pub(super) static WK_WEBVIEW_HTML: crate::StateMap<usize, String> = crate::StateMap::new();


/// Apply active `NSLayoutConstraint`s to `WINDOW_FRAMES` (iterative relaxation solver).
pub(super) fn apply_active_layout_constraints(constraint_ptrs: &[usize]) {
    let specs: Vec<LayoutConstraintSpec> = {
        let g = LAYOUT_CONSTRAINTS.lock();
        let map = &*g;
        constraint_ptrs.iter().filter_map(|p| map.get(p).copied()).filter(|c| c.active).collect()
    };
    if specs.is_empty() {
        return;
    }
    let mut frames = WINDOW_FRAMES.lock();
    let map = &mut *frames;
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
    pub(super) static KVO_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

pub(super) fn dispatch_kvo_notify(target: *mut c_void, key_path: &str, observers: &[KvoObserver]) {
    let depth = KVO_DEPTH.with(|d| d.get());
    if depth >= 8 || observers.is_empty() {
        return;
    }
    KVO_DEPTH.with(|d| d.set(depth + 1));
    let obs_sel = sel_register_name(c"observeValueForKeyPath:ofObject:change:context:".as_ptr());
    let kp_cf = cf::create_cf_string_from_str(key_path);
    let change = cf::cf_dictionary_create_mutable(core::ptr::null(), 0, core::ptr::null(), core::ptr::null());
    let new_val = kvc_value_for_key(target, kp_cf);
    if !new_val.is_null() {
        let new_key = cf::create_cf_string_from_str("new");
        cf::cf_dictionary_set_value(change, new_key, new_val);
        cf::cf_release(new_key);
    }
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


pub(super) static WINDOW_VIEWS: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static WINDOW_FRAME_VIEWS: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static FRAME_VIEW_TO_WINDOW: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static VIEW_TO_WINDOW: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static VIEW_TO_SUPER: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static VIEW_SUBVIEWS: crate::StateMap<usize, Vec<usize>> = crate::StateMap::new();
pub(super) static VIEW_BEST_RES_GL: crate::StateMap<usize, bool> = crate::StateMap::new();
pub(super) static VIEW_GL_CONTEXTS: crate::StateMap<usize, Vec<usize>> = crate::StateMap::new();
pub(super) static NSOPENGLVIEW_CONTEXTS: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static NSOPENGLVIEW_PIXFMTS: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) struct DirEnumeratorState {
    pub(super) pending: Vec<(std::path::PathBuf, String)>,
    pub(super) last_dir: Option<(std::path::PathBuf, String)>,
}

pub(super) static DIR_ENUMERATORS: crate::StateMap<usize, DirEnumeratorState> = crate::StateMap::new();
pub(super) static CHARSET_STRINGS: crate::StateMap<usize, String> = crate::StateMap::new();
pub(super) static VIEW_LAYERS: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static LAYER_TO_VIEW: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static LAYER_DELEGATES: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static VIEW_HIDDEN: crate::StateMap<usize, bool> = crate::StateMap::new();

#[derive(Clone, Copy)]
pub(super) struct OpenGLPixelFormatState {
    pub(super) cgl_pixfmt: usize,
    pub(super) objc_refcount: usize,
}

#[derive(Clone, Copy)]
pub(super) struct OpenGLContextState {
    pub(super) cgl_ctx: usize,
    pub(super) pixel_format_obj: usize,
    pub(super) view_obj: usize,
    pub(super) objc_refcount: usize,
}

pub(super) static OPENGL_PIXEL_FORMATS: crate::StateMap<usize, OpenGLPixelFormatState> = crate::StateMap::new();
pub(super) static OPENGL_CONTEXTS: crate::StateMap<usize, OpenGLContextState> = crate::StateMap::new();
pub(super) static ACTIVE_NSGL_OBJECTS: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    pub(super) static CURRENT_NSGL_CONTEXT: Cell<usize> = const { Cell::new(0) };
    pub(super) static THREAD_NSRUNLOOP: Cell<usize> = const { Cell::new(0) };
}
pub(super) const NSDATE_EPOCH_OFFSET: f64 = 978_307_200.0;
pub(super) const NSDATE_DISTANT_FUTURE: f64 = 63_113_904_000.0;
pub(super) const NSDATE_DISTANT_PAST: f64 = -63_114_076_800.0;
pub(super) static NSDATE_DISTANT_FUTURE_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSDATE,
};
pub(super) static NSDATE_DISTANT_PAST_SINGLETON: SingletonInstance = SingletonInstance {
    isa: &raw const OBJC_CLASS_NSDATE,
};
pub(super) static NSDATES: crate::StateMap<usize, f64> = crate::StateMap::new();
pub(super) static NSRUNLOOPS: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static MAIN_NSRUNLOOP: AtomicUsize = AtomicUsize::new(0);
pub(super) static WINDOW_VISIBLE: crate::StateMap<usize, bool> = crate::StateMap::new();
pub(super) static WINDOW_ALPHA: crate::StateMap<usize, f64> = crate::StateMap::new();
pub(super) static WINDOW_DELEGATES: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static DIRTY_LAYERS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
pub(super) static FLUSHING_LAYERS: AtomicBool = AtomicBool::new(false);
pub(super) static MODAL_SESSIONS: Mutex<Vec<(usize, usize)>> = Mutex::new(Vec::new());
pub(super) static NEXT_MODAL_SESSION: AtomicUsize = AtomicUsize::new(0x100);
pub(super) static MODAL_STOPPED: AtomicBool = AtomicBool::new(false);
pub(super) static MODAL_STOP_CODE: AtomicIsize = AtomicIsize::new(0);
pub(super) static APP_IS_RUNNING: AtomicBool = AtomicBool::new(false);
pub(super) static APP_ACTIVATED: AtomicBool = AtomicBool::new(false);
pub(super) static APP_STOPPED: AtomicBool = AtomicBool::new(false);
/// Set once `NSApplicationMain` takes over the process (native AppKit apps, as opposed to Qt/SDL apps
/// that drive `NSApp` through their own event dispatchers).
pub(super) static APP_MAIN_MODE: AtomicBool = AtomicBool::new(false);
pub(super) static APP_LAUNCHED: AtomicBool = AtomicBool::new(false);
pub(super) static KEY_WINDOW: AtomicUsize = AtomicUsize::new(0);
pub(super) static IMAGE_SIZES: crate::StateMap<usize, darwin_gui::coregraphics::CGSize> = crate::StateMap::new();
pub(super) static NEXT_DRAG_SEQ: AtomicUsize = AtomicUsize::new(1);

#[derive(Clone)]
pub(super) struct ActiveDragState {
    pub(super) source_view: usize,
    pub(super) session_obj: usize,
    pub(super) pasteboard: usize,
    pub(super) source_op_mask: usize,
    pub(super) current_dest_view: usize,
    pub(super) current_dest_win: usize,
    pub(super) last_op: usize,
    pub(super) location_in_window: darwin_gui::coregraphics::CGPoint,
    pub(super) last_screen_pt: darwin_gui::coregraphics::CGPoint,
    pub(super) sequence_number: usize,
}

pub(super) static ACTIVE_DRAG: Mutex<Option<ActiveDragState>> = Mutex::new(None);
pub(in crate::objc) static DRAG_DROP_FILES: std::sync::LazyLock<std::sync::Mutex<Vec<String>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(Vec::new()));
// (win_id, button, x, y, timestamp_secs, click_count)
pub(super) static LAST_CLICK: Mutex<Option<(u64, u32, i32, i32, f64, isize)>> = Mutex::new(None);

pub(super) fn next_click_count(win_id: u64, button: u32, x: i32, y: i32, now: f64) -> isize {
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

pub(super) fn current_click_count(win_id: u64, button: u32) -> isize {
    match *LAST_CLICK.lock().unwrap() {
        Some((prev_win, prev_btn, _, _, _, cnt)) if prev_win == win_id && prev_btn == button => cnt,
        _ => 1,
    }
}

#[repr(C)]
pub(super) struct NsNotificationObj {
    pub(super) isa: *const ObjcClass,
    pub(super) name: *mut c_void,
    pub(super) object: *mut c_void,
    pub(super) user_info: *mut c_void,
}

#[derive(Clone)]
pub(super) struct NotificationObserver {
    pub(super) token: usize,
    pub(super) name: Option<String>,
    pub(super) object: usize,
    pub(super) block: usize,
    pub(super) target: usize,
    pub(super) selector: usize,
}

pub(super) static NOTIFICATION_OBSERVERS: Mutex<Vec<NotificationObserver>> = Mutex::new(Vec::new());
pub(super) static NEXT_OBSERVER_TOKEN: AtomicUsize = AtomicUsize::new(0x1000);

pub(super) fn is_ns_notification(obj: *const c_void) -> bool {
    if !is_valid_ptr(obj as usize) {
        return false;
    }
    let cls = unsafe { *(obj as *const *const ObjcClass) };
    cls == (&raw const OBJC_CLASS_NSNOTIFICATION) as *const ObjcClass
}

pub(super) fn post_ns_notification(name_str: &str, object: *mut c_void) {
    post_ns_notification_with_user_info(name_str, object, core::ptr::null_mut());
}

pub(super) fn post_ns_notification_with_user_info(
    name_str: &str,
    object: *mut c_void,
    user_info: *mut c_void,
) {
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
        user_info,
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

pub(super) fn activate_app_if_needed() {
    if APP_ACTIVATED.swap(true, Ordering::AcqRel) {
        return;
    }
    let app_ptr = nsapp_ptr();
    post_ns_notification("NSApplicationWillBecomeActiveNotification", app_ptr);
    let del = WINDOW_DELEGATES.lock().get(&(app_ptr as usize)).copied();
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

pub(super) fn notify_window_delegate(nswin: usize, sel_name: &CStr, notif_name: &str) {
    let del = WINDOW_DELEGATES.lock().get(&nswin).copied()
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

pub(super) fn set_key_window(nswin: usize) {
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
pub(super) static LAST_SCREEN_MOUSE: Mutex<darwin_gui::coregraphics::CGPoint> =
    Mutex::new(darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 });
pub(super) static CURRENT_EVENT: AtomicUsize = AtomicUsize::new(0);
pub(super) static CURRENT_MODIFIER_FLAGS: AtomicUsize = AtomicUsize::new(0);
pub(super) static CURRENT_PRESSED_BUTTONS: AtomicUsize = AtomicUsize::new(0);

#[repr(C)]
#[derive(Clone, Copy)]
pub(super) struct NsEventObj {
    pub(super) isa: *const ObjcClass,
    pub(super) event_type: usize,
    pub(super) window: *mut c_void,
    pub(super) location_in_window: darwin_gui::coregraphics::CGPoint,
    pub(super) button_number: isize,
    pub(super) click_count: isize,
    pub(super) modifier_flags: usize,
    pub(super) key_code: u16,
    pub(super) chars_cf: *mut c_void,
    pub(super) delta_y: f64,
    pub(super) timestamp: f64,
}

unsafe impl Send for NsEventObj {}

pub(super) struct EventPool {
    pub(super) slots: Vec<usize>,
    pub(super) cursor: usize,
}

pub(super) static EVENT_POOL: Mutex<Option<EventPool>> = Mutex::new(None);
pub(super) static EMPTY_CF_STR: AtomicUsize = AtomicUsize::new(0);

pub(super) fn empty_cf_string() -> *mut c_void {
    let cached = EMPTY_CF_STR.load(Ordering::Acquire);
    if cached != 0 {
        return cached as *mut c_void;
    }
    let s = cf::create_cf_string_from_str("");
    EMPTY_CF_STR.store(s as usize, Ordering::Release);
    s
}

pub(super) fn alloc_ns_event(ev: NsEventObj) -> *mut c_void {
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
pub(super) fn is_ns_event(obj: *const c_void) -> bool {
    if !is_valid_ptr(obj as usize) {
        return false;
    }
    let cls = unsafe { *(obj as *const *const ObjcClass) };
    cls == &raw const OBJC_CLASS_NSEVENT
}

pub(super) fn event_timestamp_secs() -> f64 {
    pub(super) static START: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    let mut g = START.lock().unwrap();
    let t0 = *g.get_or_insert_with(std::time::Instant::now);
    t0.elapsed().as_secs_f64()
}

pub(super) fn map_x11_modifiers(state: u32) -> usize {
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

pub(super) fn mac_ansi_keycode(ch: char) -> Option<u16> {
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

pub(super) fn map_x11_keycode_and_chars(keycode: u32, keysym: u64, raw_chars: &str) -> (u16, String) {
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

pub(super) fn sanitize_rect(r: darwin_gui::coregraphics::CGRect) -> darwin_gui::coregraphics::CGRect {
    let ok = r.origin.x.is_finite()
        && r.origin.y.is_finite()
        && r.origin.x.abs() <= 100_000.0
        && r.origin.y.abs() <= 100_000.0
        && r.size.width.is_finite()
        && r.size.height.is_finite()
        && r.size.width >= 0.0
        && r.size.width <= 7680.0
        && r.size.height >= 0.0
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

pub(super) fn sanitize_view_rect(r: darwin_gui::coregraphics::CGRect) -> darwin_gui::coregraphics::CGRect {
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
pub(super) fn is_valid_ptr(addr: usize) -> bool {
    addr >= 0x10000 && addr < 0x0000_7fff_ffff_ffff && (addr & 7) == 0
}

/// Purge all per-instance ObjC/AppKit/Foundation side-table entries when `obj` is deallocated.
pub(in crate::objc) fn cleanup_deallocated_objc_object(ptr: usize) {
    if ptr == 0 {
        return;
    }
    clear_mouse_down_view_if(ptr);
    clear_mouse_down_view_for_window(ptr);
    remove_from_superview_impl(ptr);
    if let Some(children) = VIEW_SUBVIEWS.lock().remove(&ptr) {
        let mut sup = VIEW_TO_SUPER.lock();
        for c in children {
            sup.remove(&c);
        }
    }
    VIEW_TO_WINDOW.lock().remove(&ptr);
    VIEW_HIDDEN.lock().remove(&ptr);
    VIEW_DISABLED.lock().remove(&ptr);
    VIEW_BEST_RES_GL.lock().remove(&ptr);
    VIEW_GL_CONTEXTS.lock().remove(&ptr);
    NSOPENGLVIEW_CONTEXTS.lock().remove(&ptr);
    NSOPENGLVIEW_PIXFMTS.lock().remove(&ptr);
    DIR_ENUMERATORS.lock().remove(&ptr);
    CHARSET_STRINGS.lock().remove(&ptr);
    if let Some(layer) = VIEW_LAYERS.lock().remove(&ptr) {
        LAYER_TO_VIEW.lock().remove(&layer);
    }
    LAYER_TO_VIEW.lock().remove(&ptr);
    LAYER_DELEGATES.lock().remove(&ptr);
    CA_LAYERS.lock().remove(&ptr);

    WINDOW_FRAMES.lock().remove(&ptr);
    WINDOW_STYLE_MASKS.lock().remove(&ptr);
    WINDOW_LEVELS.lock().remove(&ptr);
    WINDOW_VISIBLE.lock().remove(&ptr);
    WINDOW_ALPHA.lock().remove(&ptr);
    WINDOW_DELEGATES.lock().remove(&ptr);
    WINDOW_FIRST_RESPONDER.lock().remove(&ptr);
    WINDOW_VIEWS.lock().remove(&ptr);
    if let Some(fv) = WINDOW_FRAME_VIEWS.lock().remove(&ptr) {
        FRAME_VIEW_TO_WINDOW.lock().remove(&fv);
        VIEW_TO_WINDOW.lock().remove(&fv);
        WINDOW_FRAMES.lock().remove(&fv);
    }
    FRAME_VIEW_TO_WINDOW.lock().remove(&ptr);
    NIB_WINDOW_CONTROLS.lock().remove(&ptr);
    NIB_WINDOWS_DIRTY.lock().remove(&ptr);
    WINDOW_BACKING_PIXELS.lock().remove(&ptr);
    WINDOW_DIRTY_RECTS.lock().remove(&ptr);

    NIB_VIEW_META.lock().remove(&ptr);
    VIEW_TAGS.lock().remove(&ptr);
    VIEW_MENUS.lock().remove(&ptr);
    VIEW_IDENTIFIERS.lock().remove(&ptr);
    VIEW_TOOLTIPS.lock().remove(&ptr);
    TEXT_PLACEHOLDERS.lock().remove(&ptr);
    BUTTON_STATES.lock().remove(&ptr);
    SEGMENTED_SELECTED.lock().remove(&ptr);
    POPUP_ITEMS.lock().remove(&ptr);
    POPUP_SELECTED.lock().remove(&ptr);
    if let Some(cell) = CONTROL_CELLS.lock().remove(&ptr) {
        CELL_TO_CONTROL.lock().remove(&cell);
    }
    CELL_TO_CONTROL.lock().remove(&ptr);
    CELL_TEXT_FIELDS.lock().remove(&ptr);
    CELL_SMALL_LABELS.lock().remove(&ptr);
    CELL_IMAGE_VIEWS.lock().remove(&ptr);
    crate::objc::runtime_ext::cleanup_dynamic_obj_ivars(ptr);

    TABLE_DATASOURCES.lock().remove(&ptr);
    TABLE_ROW_COUNT.lock().remove(&ptr);
    TABLE_ROW_TEXTS.lock().remove(&ptr);
    TABLE_SELECTED_ROW.lock().remove(&ptr);
    TABLE_SELECTED_INDEX_SETS.lock().remove(&ptr);
    TABLE_COLUMN_OBJS.lock().remove(&ptr);
    TABLE_CELL_ROWS.lock().remove(&ptr);
    TABLE_CELL_POPUPS
        .lock()
        .retain(|&(tv, _, _), &mut popup| tv != ptr && popup != ptr);
    SPLIT_DIVIDER_POS.lock().retain(|&(sv, _), _| sv != ptr);
    TABLE_CLICKED_ROW.lock().remove(&ptr);
    VIEW_TABLE_ROW.lock().remove(&ptr);
    OUTLINE_ROW_ITEMS.lock().remove(&ptr);
    OUTLINE_ROW_DISPLAY.lock().remove(&ptr);
    OUTLINE_EXPANDED_ITEMS.lock().remove(&ptr);
    TAB_VIEW_ITEMS.lock().remove(&ptr);
    TAB_VIEW_SELECTED.lock().remove(&ptr);
    SCROLL_VIEW_FLAGS.lock().remove(&ptr);
    SCROLL_VIEW_SCROLLERS.lock().remove(&ptr);
    SCROLL_DOCUMENT_VIEWS.lock().remove(&ptr);
    SCROLL_CLIP_VIEWS.lock().remove(&ptr);
    SCROLL_ORIGINS.lock().remove(&ptr);
    SCROLL_MAGNIFICATION.lock().remove(&ptr);
    SCROLL_AUTOHIDES_SCROLLERS.lock().remove(&ptr);
    CELL_OBJECT_VALUES.lock().remove(&ptr);
    CELL_BACKGROUND_STYLE.lock().remove(&ptr);
    ROW_VIEW_SELECTED.lock().remove(&ptr);
    ROW_VIEW_EMPHASIZED.lock().remove(&ptr);
    ROW_VIEW_GROUP_STYLE.lock().remove(&ptr);
    CONTROL_NUMERIC_VALUES.lock().remove(&ptr);
    USER_NOTIFICATION_BODIES.lock().remove(&ptr);
    USER_NOTIFICATION_REQUESTS.lock().remove(&ptr);
    crate::objc_extra::zero_weak_refs_for(ptr);

    ASSOC_OBJECTS.lock().retain(|&(obj, _), _| obj != ptr);
    KVO_OBSERVERS.lock().remove(&ptr);
    UNDO_MANAGERS.lock().remove(&ptr);
    MUTABLE_SETS.lock().remove(&ptr);
    ENUMERATORS.lock().remove(&ptr);
    NONRETAINED_VALUES.lock().remove(&ptr);
    INDEX_SETS.lock().remove(&ptr);
    PREDICATE_BLOCKS.lock().remove(&ptr);
    LAYOUT_CONSTRAINTS.lock().remove(&ptr);
    URL_REQUESTS.lock().remove(&ptr);
    URL_SESSION_CONFIGS.lock().remove(&ptr);
    URL_SESSIONS.lock().remove(&ptr);
    HTTP_URL_RESPONSES.lock().remove(&ptr);
    URL_SESSION_TASKS.lock().remove(&ptr);
    XPC_CONNECTIONS.lock().remove(&ptr);
    XML_NODES.lock().remove(&ptr);
    STACK_VIEW_PROPS.lock().remove(&ptr);
    NSBUNDLE_PATHS.lock().remove(&ptr);
    NSDATES.lock().remove(&ptr);
    NSRUNLOOPS.lock().remove(&ptr);
    ATTRIBUTED_STRINGS.lock().remove(&ptr);
    NSIMAGE_CGIMAGES.lock().remove(&ptr);
    NSIMAGE_NAMES.lock().remove(&ptr);
    IMAGE_SIZES.lock().remove(&ptr);
    NSCOLOR_RGBA.lock().remove(&ptr);
    BEZIER_PATH_RECTS.lock().remove(&ptr);
    NS_GRADIENTS.lock().remove(&ptr);
    WK_WEBVIEW_HTML.lock().remove(&ptr);
    WINDOW_TITLES.lock().remove(&ptr);
    STATUS_ITEM_BUTTONS.lock().remove(&ptr);
    crate::objc::webkit::purge_object(ptr);
    MTL_DEVICE_NAMES.lock().remove(&ptr);
    BLOCK_OP_BLOCKS.lock().remove(&ptr);
    cleanup_bindings_for_object(ptr);
    cleanup_doc_and_error(ptr);
    cleanup_drawing_ext(ptr);
    cleanup_calayer_state(ptr);
    cleanup_metal_state(ptr);
    cleanup_appkit_core_ext(ptr);
    crate::avfoundation::cleanup_objc_object(ptr);
}
