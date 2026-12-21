use crate::objc::*;
use super::MsgArgs;
use std::path::{Path, PathBuf};

struct AvPcmBufferState {
    channels: Vec<Vec<f32>>,
    ptrs_raw: usize,
    frame_length: usize,
    frame_capacity: usize,
}

static AV_PCM_BUFFERS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<usize, AvPcmBufferState>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

static AV_ENGINE_FORMATS: std::sync::LazyLock<
    std::sync::Mutex<std::collections::HashMap<usize, usize>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashMap::new()));

static AV_LAST_SCHEDULED_BUF: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

static OP_DEPS: crate::StateMap<usize, Vec<usize>> = crate::StateMap::new();

#[derive(Default, Clone)]
struct NsTaskState {
    exe_path: String,
    args: Vec<String>,
    stdout_pipe: usize,
    exit_status: i32,
}

static NS_TASKS: crate::StateMap<usize, NsTaskState> = crate::StateMap::new();
static PIPE_BUFFERS: crate::StateMap<usize, Vec<u8>> = crate::StateMap::new();

#[derive(Clone, Copy)]
pub(super) struct NsInvocationState {
    pub(super) selector: usize,
    pub(super) args: [usize; 4],
    pub(super) ret: usize,
}

pub(super) static NS_INVOCATIONS: crate::StateMap<usize, NsInvocationState> =
    crate::StateMap::new();

#[allow(unused_variables)]
pub(super) fn dispatch(args: &MsgArgs, handled: &mut bool) -> *mut c_void {
    let MsgArgs {
        self_obj,
        sel,
        sname,
        a1,
        a2,
        a3,
        a4,
        xmm0,
        xmm1,
        xmm2,
        xmm3,
        stack_rect,
    } = *args;
    match sname {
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
            BITMAP_IMAGE_REPS.lock()
                .insert(self_obj as usize, (buf, w, h, bpr));
            self_obj
        }
        "bitmapData" => {
            let mut g = BITMAP_IMAGE_REPS.lock();
            let map = &mut *g;
            let entry = map.entry(self_obj as usize).or_insert_with(|| {
                let buf = unsafe { calloc(1, 256 * 256 * 4) } as usize;
                (buf, 256, 256, 256 * 4)
            });
            entry.0 as *mut c_void
        }
        "pixelsWide" => BITMAP_IMAGE_REPS.lock().get(&(self_obj as usize)).map(|e| e.1)
            .unwrap_or(1) as *mut c_void,
        "imageRepWithData:" => {
            let len = cf::cf_data_get_length(a1).max(0) as usize;
            let ptr = cf::cf_data_get_byte_ptr(a1);
            let bytes = if !ptr.is_null() && len > 0 {
                Some(unsafe { core::slice::from_raw_parts(ptr, len) })
            } else {
                None
            };
            if let Some(b) = bytes {
                let mut w = 0usize;
                let mut h = 0usize;
                // Little-endian TIFF ('II', 42)
                if b.len() >= 12 && b[0] == b'I' && b[1] == b'I' && u16::from_le_bytes([b[2], b[3]]) == 42 {
                    let ifd_off = u32::from_le_bytes([b[4], b[5], b[6], b[7]]) as usize;
                    if ifd_off + 2 <= b.len() {
                        let count = u16::from_le_bytes([b[ifd_off], b[ifd_off + 1]]) as usize;
                        for i in 0..count.min(64) {
                            let e = ifd_off + 2 + i * 12;
                            if e + 12 > b.len() { break; }
                            let tag = u16::from_le_bytes([b[e], b[e + 1]]);
                            let typ = u16::from_le_bytes([b[e + 2], b[e + 3]]);
                            let val = if typ == 3 {
                                u16::from_le_bytes([b[e + 8], b[e + 9]]) as usize
                            } else {
                                u32::from_le_bytes([b[e + 8], b[e + 9], b[e + 10], b[e + 11]]) as usize
                            };
                            if tag == 256 { w = val; }
                            if tag == 257 { h = val; }
                        }
                    }
                } else if b.len() >= 24 && &b[0..8] == b"\x89PNG\r\n\x1a\n" {
                    w = u32::from_be_bytes([b[16], b[17], b[18], b[19]]) as usize;
                    h = u32::from_be_bytes([b[20], b[21], b[22], b[23]]) as usize;
                }
                if w > 0 && h > 0 {
                    let rep = objc_alloc(if is_objc_class(self_obj) {
                        self_obj
                    } else {
                        (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void
                    });
                    if !rep.is_null() {
                        BITMAP_IMAGE_REPS.lock().insert(rep as usize, (0, w, h, w * 4));
                        return rep;
                    }
                }
            }
            core::ptr::null_mut()
        }
        "pixelsHigh" => BITMAP_IMAGE_REPS.lock().get(&(self_obj as usize)).map(|e| e.2)
            .unwrap_or(1) as *mut c_void,
        "bytesPerRow" => BITMAP_IMAGE_REPS.lock().get(&(self_obj as usize)).map(|e| e.3)
            .unwrap_or(4) as *mut c_void,
        "UUID" => {
            static NEXT_UUID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            let n = NEXT_UUID.fetch_add(1, Ordering::Relaxed);
            cf::create_cf_string_from_str(&format!("A1B2C3D4-E5F6-4000-8000-{n:012X}"))
        }
        "initWithUUIDString:" => {
            if let Some(s) = cf::read_cf_string(a1) {
                if s.len() == 36 && s.chars().filter(|&c| c == '-').count() == 4 {
                    return cf::create_cf_string_from_str(&s.to_ascii_uppercase());
                }
            }
            core::ptr::null_mut()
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
                    { let mut m = WINDOW_FIRST_RESPONDER.lock();
                        m.remove(&(self_obj as usize));
                    }
                } else {
                    WINDOW_FIRST_RESPONDER.lock()
                        .insert(self_obj as usize, a1 as usize);
                }
            }
            1usize as *mut c_void
        }
        "firstResponder" => WINDOW_FIRST_RESPONDER.lock().get(&(self_obj as usize)).copied()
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
        "addObserver:selector:name:object:"
        | "addObserver:selector:name:object:suspensionBehavior:" => {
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
        "postNotificationName:object:"
        | "postNotificationName:object:userInfo:"
        | "postNotificationName:object:userInfo:deliverImmediately:" => {
            if let Some(n) = cf::read_cf_string(a1) {
                let ui = if sname != "postNotificationName:object:" {
                    a3 as *mut c_void
                } else {
                    core::ptr::null_mut()
                };
                post_ns_notification_with_user_info(&n, a2 as *mut c_void, ui);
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
                    post_ns_notification_with_user_info(&name, n.object, n.user_info);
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
            if let Some(ui) = NS_ERRORS.lock().get(&(self_obj as usize)).map(|e| e.user_info) {
                return ui as *mut c_void;
            }
            if is_ns_notification(self_obj) {
                unsafe { (*(self_obj as *const NsNotificationObj)).user_info }
            } else {
                core::ptr::null_mut()
            }
        }
        "name" => {
            if let Some(gpu_name) = MTL_DEVICE_NAMES.lock().get(&(self_obj as usize)).cloned()
            {
                cf::create_cf_string_from_str(&gpu_name)
            } else if let Some(xml_name) = XML_NODES
                .lock()
                .get(&(self_obj as usize))
                .filter(|n| !n.name.is_empty())
                .map(|n| n.name.clone())
            {
                cf::create_cf_string_from_str(&xml_name)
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
            let mut effective_sender = a3;
            let mut popup_table_to_reload: Option<usize> = None;
            if a3 != 0 && is_ns_menu_item(a3 as *mut c_void) {
                let pmenu = menubar::item_parent_menu(a3);
                if pmenu != 0 {
                    let pop_view = VIEW_MENUS.lock().iter().find(|(_, mp)| **mp == pmenu).map(|(v, _)| *v);
                    if let Some(pv) = pop_view {
                        let idx = menubar::menu_index_of_item(pmenu, a3);
                        if idx >= 0 {
                            POPUP_SELECTED.lock()
                                .insert(pv, idx as usize);
                        }
                        let t = menubar::item_title(a3);
                        if !t.is_empty() {
                            if let Some(meta) = NIB_VIEW_META.lock().get_mut(&pv) {
                                meta.title = t;
                            }
                        }
                        popup_table_to_reload = TABLE_CELL_POPUPS.lock().iter().find(|(_, v)| **v == pv).map(|((tv, _, _), _)| *tv);
                        if sel_str(action) == "setPatchDevice:" {
                            effective_sender = pv;
                        }
                    }
                }
            }
            if sel_str(action) == "setPatchDevice:" && a3 != 0 {
                let title = menubar::item_title(a3);
                if title.starts_with("System Output") || title.contains("No selected device") {
                    crate::video_player::set_selected_audio_sink(String::new());
                } else if let Some(node_name) = match_host_audio_sink(&title) {
                    crate::video_player::set_selected_audio_sink(node_name);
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
                    let pop_view = VIEW_MENUS.lock().iter().find(|(_, mp)| **mp == pmenu).map(|(v, _)| *v);
                    if let Some(pv) = pop_view {
                        if let Some(meta) = NIB_VIEW_META.lock().get_mut(&pv) {
                            meta.title = title;
                        }
                        if let Some(w) = VIEW_TO_WINDOW.lock().get(&pv).copied() {
                            mark_window_dirty(w);
                        }
                    }
                }
            }
            let act_name = sel_str(action);
            if matches!(act_name, "delete:" | "cut:") {
                if let Some((live_tv, _)) = active_cue_list_outline() {
                    let cue_ptr = active_selected_cue_ptr(live_tv);
                    if cue_ptr != 0 {
                        crate::video_player::stop_cue(cue_ptr);
                    }
                }
            }
            let recv = resolve_action_target(a2, action);
            let send_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
                unsafe { core::mem::transmute(objc_msg_send as *const ()) };
            send_fn(recv, action, effective_sender as *mut c_void);
            if let Some(tv) = popup_table_to_reload {
                let _ = msg_send0(tv as *mut c_void, c"reloadData");
            }
            if matches!(act_name, "delete:" | "cut:" | "paste:" | "undo:" | "redo:") {
                if let Some((live_tv, _)) = active_cue_list_outline() {
                    let _ = reload_outline_view_rows(live_tv);
                }
            }
            1usize as *mut c_void
        }
        "stop:" => {
            APP_STOPPED.store(true, Ordering::Release);
            core::ptr::null_mut()
        }
        "finishLaunching" => {
            if is_nsapp(self_obj) {
                app_finish_launching();
            }
            core::ptr::null_mut()
        }
        "terminate:" => {
            if is_nsapp(self_obj) && !app_should_terminate() {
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
            if is_nsapp(self_obj) {
                // Block in the standard AppKit event loop until `stop:` / `terminate:`.
                run_app_main_loop(self_obj);
                return core::ptr::null_mut();
            }
            APP_IS_RUNNING.store(true, Ordering::Relaxed);
            // Pump one pass for non-NSApplication receivers.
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
                let target_cls = if is_objc_class(self_obj) {
                    self_obj as *const ObjcClass
                } else {
                    object_get_class(self_obj as *const *const ObjcClass)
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
                    BLOCK_OP_BLOCKS.lock()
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
                    BLOCK_OP_BLOCKS.lock()
                        .entry(self_obj as usize)
                        .or_default()
                        .push(copied as usize);
                }
            }
            core::ptr::null_mut()
        }
        "addDependency:" => {
            if !self_obj.is_null() && !a1.is_null() {
                OP_DEPS
                    .lock()
                    .entry(self_obj as usize)
                    .or_default()
                    .push(a1 as usize);
            }
            core::ptr::null_mut()
        }
        "addOperations:waitUntilFinished:" => {
            let n = cf::cf_array_get_count(a1).max(0) as usize;
            let mut ops = Vec::with_capacity(n);
            for i in 0..n {
                let op = cf::cf_array_get_value_at_index(a1, i as isize) as usize;
                if op != 0 {
                    ops.push(op);
                }
            }
            // Topological sort respecting OP_DEPS (dependencies run first)
            let deps_map = OP_DEPS.lock().clone();
            let batch_set: std::collections::HashSet<usize> = ops.iter().copied().collect();
            let mut executed: Vec<usize> = Vec::with_capacity(ops.len());
            let mut remaining = ops;
            for _ in 0..=remaining.len() {
                if remaining.is_empty() {
                    break;
                }
                let mut progressed = false;
                let mut next_rem = Vec::new();
                for op in remaining {
                    let deps = deps_map.get(&op).map(|v| v.as_slice()).unwrap_or(&[]);
                    let ready = deps
                        .iter()
                        .all(|d| executed.contains(d) || !batch_set.contains(d));
                    if ready {
                        if let Some(blocks) = BLOCK_OP_BLOCKS.lock().get(&op).cloned() {
                            for blk in blocks {
                                let inv = unsafe { *((blk + 16) as *const usize) };
                                if inv != 0 {
                                    let f: extern "C" fn(*mut c_void) =
                                        unsafe { core::mem::transmute(inv) };
                                    f(blk as *mut c_void);
                                }
                            }
                        }
                        executed.push(op);
                        progressed = true;
                    } else {
                        next_rem.push(op);
                    }
                }
                if !progressed {
                    // Break any cycle by running remaining in order
                    for op in next_rem {
                        if let Some(blocks) = BLOCK_OP_BLOCKS.lock().get(&op).cloned() {
                            for blk in blocks {
                                let inv = unsafe { *((blk + 16) as *const usize) };
                                if inv != 0 {
                                    let f: extern "C" fn(*mut c_void) =
                                        unsafe { core::mem::transmute(inv) };
                                    f(blk as *mut c_void);
                                }
                            }
                        }
                        executed.push(op);
                    }
                    break;
                }
                remaining = next_rem;
            }
            core::ptr::null_mut()
        }
        // --- NSTask / NSPipe / NSFileHandle ---
        "pipe" => {
            let p = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            PIPE_BUFFERS.lock().insert(p as usize, Vec::new());
            p
        }
        "fileHandleForReading" => self_obj,
        "readDataToEndOfFile" => {
            let bytes = PIPE_BUFFERS
                .lock()
                .get(&(self_obj as usize))
                .cloned()
                .unwrap_or_default();
            cf::cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize)
        }
        "setExecutableURL:" => {
            let path = cf::read_cf_string(cf::cf_url_copy_file_system_path(a1, 0))
                .or_else(|| cf::read_cf_url_path(a1))
                .or_else(|| cf::read_cf_string(a1))
                .unwrap_or_default();
            NS_TASKS
                .lock()
                .entry(self_obj as usize)
                .or_default()
                .exe_path = path;
            core::ptr::null_mut()
        }
        "setArguments:" => {
            let n = cf::cf_array_get_count(a1).max(0) as usize;
            let mut args = Vec::with_capacity(n);
            for i in 0..n {
                let item = cf::cf_array_get_value_at_index(a1, i as isize);
                if let Some(s) = cf::read_cf_string(item) {
                    args.push(s);
                }
            }
            NS_TASKS
                .lock()
                .entry(self_obj as usize)
                .or_default()
                .args = args;
            core::ptr::null_mut()
        }
        "setStandardOutput:" => {
            NS_TASKS
                .lock()
                .entry(self_obj as usize)
                .or_default()
                .stdout_pipe = a1 as usize;
            core::ptr::null_mut()
        }
        "launchAndReturnError:" => {
            if !a1.is_null() && is_valid_ptr(a1 as usize) {
                unsafe { *(a1 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            let st = NS_TASKS
                .lock()
                .get(&(self_obj as usize))
                .cloned()
                .unwrap_or_default();
            if st.exe_path.is_empty() {
                return 0usize as *mut c_void;
            }
            let host_exe = darwin_sys::vfs::translate_path_str(&st.exe_path);
            let cmd_exe = if std::path::Path::new(&host_exe).exists() {
                host_exe
            } else {
                st.exe_path.clone()
            };
            match std::process::Command::new(&cmd_exe).args(&st.args).output() {
                Ok(out) => {
                    if st.stdout_pipe != 0 {
                        PIPE_BUFFERS.lock().insert(st.stdout_pipe, out.stdout);
                    }
                    let code = out.status.code().unwrap_or(0);
                    NS_TASKS
                        .lock()
                        .entry(self_obj as usize)
                        .or_default()
                        .exit_status = code;
                    1usize as *mut c_void
                }
                Err(_) => 0usize as *mut c_void,
            }
        }
        "waitUntilExit" => core::ptr::null_mut(),
        "terminationStatus" => {
            NS_TASKS
                .lock()
                .get(&(self_obj as usize))
                .map(|s| s.exit_status as isize as usize)
                .unwrap_or(0) as *mut c_void
        }
        // --- NSFileManager extended operations ---
        "copyItemAtPath:toPath:error:" => {
            if a3 != 0 && is_valid_ptr(a3) {
                unsafe { *(a3 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            let ok = match (cf::read_cf_string(a1), cf::read_cf_string(a2 as *const c_void)) {
                (Some(src), Some(dst)) => {
                    let hs = darwin_sys::vfs::translate_path_str(&src);
                    let hd = darwin_sys::vfs::translate_path_str(&dst);
                    std::fs::copy(&hs, &hd).is_ok()
                }
                _ => false,
            };
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "createSymbolicLinkAtPath:withDestinationPath:error:" => {
            if a3 != 0 && is_valid_ptr(a3) {
                unsafe { *(a3 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            let ok = match (cf::read_cf_string(a1), cf::read_cf_string(a2 as *const c_void)) {
                (Some(path), Some(dest)) => {
                    let hp = darwin_sys::vfs::translate_path_str(&path);
                    let _ = std::fs::remove_file(&hp);
                    std::os::unix::fs::symlink(&dest, &hp).is_ok()
                }
                _ => false,
            };
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "contentsEqualAtPath:andPath:" => {
            let eq = match (cf::read_cf_string(a1), cf::read_cf_string(a2 as *const c_void)) {
                (Some(p1), Some(p2)) => {
                    let h1 = darwin_sys::vfs::translate_path_str(&p1);
                    let h2 = darwin_sys::vfs::translate_path_str(&p2);
                    match (std::fs::read(&h1), std::fs::read(&h2)) {
                        (Ok(b1), Ok(b2)) => b1 == b2,
                        _ => false,
                    }
                }
                _ => false,
            };
            (if eq { 1usize } else { 0usize }) as *mut c_void
        }
        "destinationOfSymbolicLinkAtPath:error:" => {
            if a2 != 0 && is_valid_ptr(a2) {
                unsafe { *(a2 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            if let Some(p) = cf::read_cf_string(a1) {
                let hp = darwin_sys::vfs::translate_path_str(&p);
                if let Ok(target) = std::fs::read_link(&hp) {
                    return cf::create_cf_string_from_str(&target.to_string_lossy());
                }
            }
            core::ptr::null_mut()
        }
        "contentsOfDirectoryAtPath:error:" => {
            if a2 != 0 && is_valid_ptr(a2) {
                unsafe { *(a2 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            let arr = cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null());
            if let Some(p) = cf::read_cf_string(a1) {
                let hp = darwin_sys::vfs::translate_path_str(&p);
                if let Ok(rd) = std::fs::read_dir(&hp) {
                    for entry in rd.flatten() {
                        if let Some(name) = entry.file_name().to_str() {
                            let s = cf::create_cf_string_from_str(name);
                            cf::cf_array_append_value(arr, s);
                        }
                    }
                }
            }
            arr
        }
        "attributesOfItemAtPath:error:" => {
            if a2 != 0 && is_valid_ptr(a2) {
                unsafe { *(a2 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            let Some(p) = cf::read_cf_string(a1) else {
                return core::ptr::null_mut();
            };
            let hp = darwin_sys::vfs::translate_path_str(&p);
            let Ok(meta) = std::fs::metadata(&hp) else {
                return core::ptr::null_mut();
            };
            let dict = cf::cf_dictionary_create_mutable(
                core::ptr::null(),
                0,
                core::ptr::null(),
                core::ptr::null(),
            );
            let sz_val = meta.len() as i64;
            let sz_num = cf::cf_number_create(core::ptr::null(), 4, (&raw const sz_val) as *const c_void);
            cf::cf_dictionary_set_value(
                dict,
                cf::create_cf_string_from_str("NSFileSize"),
                sz_num,
            );
            let ftype = if meta.is_dir() {
                "NSFileTypeDirectory"
            } else {
                "NSFileTypeRegular"
            };
            cf::cf_dictionary_set_value(
                dict,
                cf::create_cf_string_from_str("NSFileType"),
                cf::create_cf_string_from_str(ftype),
            );
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = (meta.permissions().mode() & 0o7777) as i64;
                let mode_num =
                    cf::cf_number_create(core::ptr::null(), 4, (&raw const mode) as *const c_void);
                cf::cf_dictionary_set_value(
                    dict,
                    cf::create_cf_string_from_str("NSFilePosixPermissions"),
                    mode_num,
                );
            }
            if let Ok(mtime) = meta.modified() {
                if let Ok(dur) = mtime.duration_since(std::time::UNIX_EPOCH) {
                    let abs_time = dur.as_secs_f64() - NSDATE_EPOCH_OFFSET;
                    let dt = alloc_ns_date_with_abs_time(core::ptr::null_mut(), abs_time);
                    cf::cf_dictionary_set_value(
                        dict,
                        cf::create_cf_string_from_str("NSFileModificationDate"),
                        dt,
                    );
                }
            }
            dict
        }
        "enumeratorAtPath:" => {
            let mut pending: Vec<(PathBuf, String)> = Vec::new();
            if let Some(root_v) = cf::read_cf_string(a1) {
                let root_h = darwin_sys::vfs::translate_path_str(&root_v);
                if let Ok(rd) = std::fs::read_dir(&root_h) {
                    for entry in rd.flatten().take(4096) {
                        if let Some(name_s) = entry.file_name().to_str() {
                            pending.push((entry.path(), name_s.to_string()));
                        }
                    }
                    pending.reverse();
                }
            }
            let en = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            if !en.is_null() {
                DIR_ENUMERATORS.lock().insert(
                    en as usize,
                    DirEnumeratorState {
                        pending,
                        last_dir: None,
                    },
                );
            }
            en
        }
        "getResourceValue:forKey:error:" => {
            if a3 != 0 && is_valid_ptr(a3) {
                unsafe { *(a3 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            let path = cf::read_cf_string(cf::cf_url_copy_file_system_path(self_obj, 0))
                .or_else(|| cf::read_cf_url_path(self_obj))
                .unwrap_or_default();
            if path.is_empty() {
                return core::ptr::null_mut();
            }
            let hp = darwin_sys::vfs::translate_path_str(&path);
            let Ok(meta) = std::fs::symlink_metadata(&hp) else {
                return core::ptr::null_mut();
            };
            if !a1.is_null() {
                let key = cf::read_cf_string(a2 as *const c_void).unwrap_or_default();
                let val: *mut c_void = match key.as_str() {
                    "NSURLIsHiddenKey" => {
                        let hidden = Path::new(&hp)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .is_some_and(|n| n.starts_with('.'));
                        (if hidden {
                            cf::K_CF_BOOLEAN_TRUE.0
                        } else {
                            cf::K_CF_BOOLEAN_FALSE.0
                        }) as *mut c_void
                    }
                    "NSURLIsDirectoryKey" => (if meta.is_dir() {
                        cf::K_CF_BOOLEAN_TRUE.0
                    } else {
                        cf::K_CF_BOOLEAN_FALSE.0
                    }) as *mut c_void,
                    "NSURLIsRegularFileKey" => (if meta.is_file() {
                        cf::K_CF_BOOLEAN_TRUE.0
                    } else {
                        cf::K_CF_BOOLEAN_FALSE.0
                    }) as *mut c_void,
                    "NSURLIsSymbolicLinkKey" => (if meta.file_type().is_symlink() {
                        cf::K_CF_BOOLEAN_TRUE.0
                    } else {
                        cf::K_CF_BOOLEAN_FALSE.0
                    }) as *mut c_void,
                    "NSURLFileSizeKey" => {
                        let sz = meta.len() as i64;
                        cf::cf_number_create(core::ptr::null(), 4, (&raw const sz) as *const c_void)
                    }
                    "NSURLNameKey" => {
                        let name = Path::new(&hp)
                            .file_name()
                            .map(|n| n.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        cf::create_cf_string_from_str(&name)
                    }
                    "NSURLPathKey" => cf::create_cf_string_from_str(&path),
                    "NSURLContentModificationDateKey" => meta
                        .modified()
                        .ok()
                        .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| {
                            alloc_ns_date_with_abs_time(
                                core::ptr::null_mut(),
                                d.as_secs_f64() - NSDATE_EPOCH_OFFSET,
                            )
                        })
                        .unwrap_or(core::ptr::null_mut()),
                    _ => core::ptr::null_mut(),
                };
                unsafe { *(a1 as *mut *mut c_void) = val };
            }
            1usize as *mut c_void
        }
        "checkResourceIsReachableAndReturnError:" => {
            if !a1.is_null() && is_valid_ptr(a1 as usize) {
                unsafe { *(a1 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            let path = cf::read_cf_string(cf::cf_url_copy_file_system_path(self_obj, 0))
                .or_else(|| cf::read_cf_url_path(self_obj))
                .unwrap_or_default();
            if path.is_empty() {
                return core::ptr::null_mut();
            }
            let hp = darwin_sys::vfs::translate_path_str(&path);
            (if Path::new(&hp).exists() { 1usize } else { 0usize }) as *mut c_void
        }
        "fileHFSTypeCode" | "isSupersetOfSet:" => core::ptr::null_mut(),
        "setEventHandler:andSelector:forEventClass:andEventID:" => core::ptr::null_mut(),
        "discoverySessionWithDeviceTypes:mediaType:position:" => objc_alloc(if is_objc_class(self_obj) {
            self_obj
        } else {
            (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void
        }),
        "devices" => cf::cf_array_create(
            core::ptr::null(),
            core::ptr::null(),
            0,
            core::ptr::null(),
        ),
        "sharedAppleEventManager" => {
            static APPLE_EVENT_MGR: std::sync::atomic::AtomicUsize =
                std::sync::atomic::AtomicUsize::new(0);
            let mut p = APPLE_EVENT_MGR.load(Ordering::Acquire);
            if p == 0 {
                p = objc_alloc((&raw const OBJC_CLASS_NSAPPLEEVENTMANAGER) as *mut c_void) as usize;
                APPLE_EVENT_MGR.store(p, Ordering::Release);
            }
            p as *mut c_void
        }
        "URLByAppendingPathComponent:" => {
            let base = cf::read_cf_string(cf::cf_url_copy_file_system_path(self_obj, 0))
                .or_else(|| cf::read_cf_url_path(self_obj))
                .unwrap_or_default();
            let comp = cf::read_cf_string(a1).unwrap_or_default();
            let joined = if base.is_empty() {
                comp
            } else if comp.is_empty() {
                base
            } else {
                format!("{}/{}", base.trim_end_matches('/'), comp.trim_start_matches('/'))
            };
            let s = cf::create_cf_string_from_str(&joined);
            cf::cf_url_create_with_file_system_path(core::ptr::null(), s, 0, 0)
        }
        "dictionaryWithContentsOfURL:error:" => {
            if a2 != 0 && is_valid_ptr(a2) {
                unsafe { *(a2 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            if a1.is_null() {
                return core::ptr::null_mut();
            }
            let path = cf::read_cf_string(cf::cf_url_copy_file_system_path(a1, 0))
                .or_else(|| cf::read_cf_url_path(a1))
                .unwrap_or_default();
            if path.is_empty() {
                return core::ptr::null_mut();
            }
            let hp = darwin_sys::vfs::translate_path_str(&path);
            let Ok(bytes) = std::fs::read(&hp) else {
                return core::ptr::null_mut();
            };
            let data = cf::cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize);
            cf::cf_property_list_create_with_data(
                core::ptr::null(),
                data,
                0,
                core::ptr::null_mut(),
                core::ptr::null_mut(),
            )
        }
        "windowNumber" => {
            if !self_obj.is_null() && is_valid_ptr(self_obj as usize) {
                let win_ptr = unsafe { (*(self_obj as *const NsEventObj)).window } as usize;
                if win_ptr != 0 {
                    if let Some(&wid) = WINDOW_IDS.lock().get(&win_ptr) {
                        return wid as usize as *mut c_void;
                    }
                    return win_ptr as *mut c_void;
                }
            }
            1usize as *mut c_void
        }
        "setName:" => core::ptr::null_mut(),
        "cancelPerformSelectorsWithTarget:" => {
            let tgt = a1 as usize;
            if tgt != 0 {
                DELAYED_PERFORMS.lock().unwrap().retain(|d| d.target != tgt);
            }
            core::ptr::null_mut()
        }
        "whitespaceAndNewlineCharacterSet" => {
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            if !obj.is_null() {
                CHARSET_STRINGS.lock().insert(obj as usize, " \t\n\r\x0b\x0c".to_string());
            }
            obj
        }
        "characterSetWithCharactersInString:" => {
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            if !obj.is_null() {
                let chars = cf::read_cf_string(a1).unwrap_or_default();
                CHARSET_STRINGS.lock().insert(obj as usize, chars);
            }
            obj
        }
        "stringByTrimmingCharactersInSet:" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            let cs = CHARSET_STRINGS
                .lock()
                .get(&(a1 as usize))
                .cloned()
                .or_else(|| cf::read_cf_string(a1))
                .unwrap_or_else(|| " \t\n\r\x0b\x0c".to_string());
            let trimmed = s.trim_matches(|c| cs.contains(c));
            cf::create_cf_string_from_str(trimmed)
        }
        "URLQueryAllowedCharacterSet" | "URLFragmentAllowedCharacterSet" => {
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            if !obj.is_null() {
                CHARSET_STRINGS.lock().insert(
                    obj as usize,
                    "!$&'()*+,-./0123456789:;=?@ABCDEFGHIJKLMNOPQRSTUVWXYZ_abcdefghijklmnopqrstuvwxyz~"
                        .to_string(),
                );
            }
            obj
        }
        "URLPathAllowedCharacterSet" => {
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            if !obj.is_null() {
                CHARSET_STRINGS.lock().insert(
                    obj as usize,
                    "!$&'()*+,-./0123456789:=@ABCDEFGHIJKLMNOPQRSTUVWXYZ_abcdefghijklmnopqrstuvwxyz~"
                        .to_string(),
                );
            }
            obj
        }
        "URLHostAllowedCharacterSet" => {
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            if !obj.is_null() {
                CHARSET_STRINGS.lock().insert(
                    obj as usize,
                    "!$&'()*+,-.0123456789:;=[]ABCDEFGHIJKLMNOPQRSTUVWXYZ_abcdefghijklmnopqrstuvwxyz~"
                        .to_string(),
                );
            }
            obj
        }
        "URLUserAllowedCharacterSet" | "URLPasswordAllowedCharacterSet" => {
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            if !obj.is_null() {
                CHARSET_STRINGS.lock().insert(
                    obj as usize,
                    "!$&'()*+,-.0123456789;=ABCDEFGHIJKLMNOPQRSTUVWXYZ_abcdefghijklmnopqrstuvwxyz~"
                        .to_string(),
                );
            }
            obj
        }
        "stringByAddingPercentEncodingWithAllowedCharacters:" => {
            let Some(s) = cf::read_cf_string(self_obj) else {
                return core::ptr::null_mut();
            };
            const DEFAULT_QUERY_ALLOWED: &str =
                "!$&'()*+,-./0123456789:;=?@ABCDEFGHIJKLMNOPQRSTUVWXYZ_abcdefghijklmnopqrstuvwxyz~";
            let allowed = CHARSET_STRINGS
                .lock()
                .get(&(a1 as usize))
                .cloned()
                .unwrap_or_else(|| DEFAULT_QUERY_ALLOWED.to_string());
            let allowed_bytes = allowed.as_bytes();
            let mut out = String::with_capacity(s.len());
            for b in s.bytes() {
                if b < 0x80 && allowed_bytes.contains(&b) {
                    out.push(b as char);
                } else {
                    out.push('%');
                    const HEX: &[u8; 16] = b"0123456789ABCDEF";
                    out.push(HEX[(b >> 4) as usize] as char);
                    out.push(HEX[(b & 0x0f) as usize] as char);
                }
            }
            cf::create_cf_string_from_str(&out)
        }
        "stringByAddingPercentEscapesUsingEncoding:" => {
            let Some(s) = cf::read_cf_string(self_obj) else {
                return core::ptr::null_mut();
            };
            const RFC3986_URL: &[u8] =
                b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-._~:/?#[]@!$&'()*+,;=%";
            let mut out = String::with_capacity(s.len());
            for b in s.bytes() {
                if b < 0x80 && RFC3986_URL.contains(&b) {
                    out.push(b as char);
                } else {
                    out.push('%');
                    const HEX: &[u8; 16] = b"0123456789ABCDEF";
                    out.push(HEX[(b >> 4) as usize] as char);
                    out.push(HEX[(b & 0x0f) as usize] as char);
                }
            }
            cf::create_cf_string_from_str(&out)
        }
        "stringByRemovingPercentEncoding" => {
            let Some(s) = cf::read_cf_string(self_obj) else {
                return core::ptr::null_mut();
            };
            let bytes = s.as_bytes();
            let mut out = Vec::with_capacity(bytes.len());
            let mut i = 0usize;
            let hex_val = |c: u8| -> Option<u8> {
                match c {
                    b'0'..=b'9' => Some(c - b'0'),
                    b'a'..=b'f' => Some(c - b'a' + 10),
                    b'A'..=b'F' => Some(c - b'A' + 10),
                    _ => None,
                }
            };
            while i < bytes.len() {
                if bytes[i] == b'%' && i + 2 < bytes.len() {
                    if let (Some(hi), Some(lo)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                        out.push((hi << 4) | lo);
                        i += 3;
                        continue;
                    }
                }
                out.push(bytes[i]);
                i += 1;
            }
            cf::create_cf_string_from_str(&String::from_utf8_lossy(&out))
        }
        "initWithBase64EncodedString:options:" => {
            let s = cf::read_cf_string(a1).unwrap_or_default();
            let mut decoded = Vec::new();
            let mut buf = 0u32;
            let mut bits = 0u32;
            for b in s.bytes() {
                let val = match b {
                    b'A'..=b'Z' => (b - b'A') as u32,
                    b'a'..=b'z' => (b - b'a' + 26) as u32,
                    b'0'..=b'9' => (b - b'0' + 52) as u32,
                    b'+' => 62,
                    b'/' => 63,
                    b'=' => break,
                    b' ' | b'\t' | b'\r' | b'\n' => continue,
                    _ => return core::ptr::null_mut(),
                };
                buf = (buf << 6) | val;
                bits += 6;
                if bits >= 8 {
                    bits -= 8;
                    decoded.push(((buf >> bits) & 0xff) as u8);
                }
            }
            cf::cf_data_create(core::ptr::null(), decoded.as_ptr(), decoded.len() as isize)
        }
        "initWithLocaleIdentifier:" => self_obj,
        "timeZoneForSecondsFromGMT:" => objc_alloc((&raw const OBJC_CLASS_NSTIMEZONE) as *mut c_void),
        // --- NSProcessInfo ---
        "physicalMemory" => {
            unsafe extern "C" {
                fn sysconf(name: c_int) -> isize;
            }
            const SC_PAGESIZE: c_int = 30;
            const SC_PHYS_PAGES: c_int = 85;
            let pages = unsafe { sysconf(SC_PHYS_PAGES) }.max(1) as u64;
            let page_sz = unsafe { sysconf(SC_PAGESIZE) }.max(4096) as u64;
            (pages.saturating_mul(page_sz)) as usize as *mut c_void
        }
        "processorCount" | "activeProcessorCount" => {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1) as *mut c_void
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
                let blocks = BLOCK_OP_BLOCKS.lock().remove(&(a1 as usize))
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
            if sname == "load" {
                if let Some(ok) = super::foundation_io::nsbundle_try_load(self_obj as usize) {
                    return (if ok { 1usize } else { 0usize }) as *mut c_void;
                }
            }
            core::ptr::null_mut()
        }
        "forwardingTargetForSelector:" => core::ptr::null_mut(),
        "copyWithZone:" => {
            if is_objc_block(self_obj) {
                crate::dispatch::block_copy(self_obj)
            } else {
                objc_retain(self_obj)
            }
        }
        "replacementObjectForCoder:"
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
                let target_imp = resolve_macho_imp(self_obj, a1 as *const c_char);
                let in_builtin = super::SELECTOR_TABLE.contains_key(sel_str(a1 as *const c_char));
                if target_imp == 0 && !in_builtin {
                    return core::ptr::null_mut();
                }
                let sig_cls = objc_look_up_class(c"NSMethodSignature".as_ptr());
                let cls_ptr = if sig_cls.is_null() {
                    (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void
                } else {
                    sig_cls as *mut c_void
                };
                objc_alloc(cls_ptr)
            }
        }
        "selector" => NS_INVOCATIONS
            .lock()
            .get(&(self_obj as usize))
            .map(|st| st.selector as *mut c_void)
            .unwrap_or(core::ptr::null_mut()),
        "invokeWithTarget:" => {
            let st_opt = NS_INVOCATIONS.lock().get(&(self_obj as usize)).copied();
            if let Some(st) = st_opt {
                if !a1.is_null() && st.selector != 0 {
                    let sel_ptr = st.selector as *const c_char;
                    let imp = resolve_macho_imp(a1, sel_ptr);
                    if imp != 0 {
                        let f: extern "C" fn(
                            *mut c_void,
                            *const c_char,
                            usize,
                            usize,
                            usize,
                            usize,
                        ) -> *mut c_void = unsafe { core::mem::transmute(imp) };
                        let ret = f(a1, sel_ptr, st.args[0], st.args[1], st.args[2], st.args[3]);
                        if let Some(entry) = NS_INVOCATIONS.lock().get_mut(&(self_obj as usize)) {
                            entry.ret = ret as usize;
                        }
                    }
                }
            }
            core::ptr::null_mut()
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
                let nv = {
                    let g = NONRETAINED_VALUES.lock();
                    match (g.get(&(self_obj as usize)), g.get(&(a1 as usize))) {
                        (Some(&va), Some(&vb)) => Some(va == vb),
                        _ => None,
                    }
                };
                if let Some(same_ptr) = nv {
                    usize::from(same_ptr)
                } else {
                    cf::cf_equal(self_obj, a1) as usize
                }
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
        "activateFileViewerSelectingURLs:" => {
            if !cfg!(test) && !a1.is_null() {
                let n = cf::cf_array_get_count(a1);
                if n > 0 {
                    let first = cf::cf_array_get_value_at_index(a1, 0);
                    if let Some(p) = url_to_host_path(first) {
                        let parent = std::path::Path::new(&p)
                            .parent()
                            .and_then(|d| d.to_str())
                            .unwrap_or(&p);
                        let _ = std::process::Command::new("xdg-open").arg(parent).spawn();
                    }
                }
            }
            core::ptr::null_mut()
        }
        "selectFile:inFileViewerRootedAtPath:" => {
            if !cfg!(test) {
                if let Some(p) = cf::read_cf_string(a1).filter(|s| !s.is_empty()) {
                    let host = darwin_sys::vfs::translate_path_str(&p);
                    let parent = std::path::Path::new(&host)
                        .parent()
                        .and_then(|d| d.to_str())
                        .unwrap_or(&host);
                    let _ = std::process::Command::new("xdg-open").arg(parent).spawn();
                }
            }
            1usize as *mut c_void
        }
        "currentApplication" => (&raw const NSRUNNINGAPP_SINGLETON) as *mut c_void,
        "runningApplications" => {
            let cur = (&raw const NSRUNNINGAPP_SINGLETON) as *const c_void;
            cf::cf_array_create(core::ptr::null(), &raw const cur, 1, core::ptr::null())
        }
        "frontmostApplication" => (&raw const NSRUNNINGAPP_SINGLETON) as *mut c_void,
        "runningApplicationsWithBundleIdentifier:" => {
            let want = cf::read_cf_string(a1).unwrap_or_default();
            let root = main_bundle_root();
            let info = bundle_info_plist_for(&root)
                .and_then(|p| std::fs::read_to_string(p).ok())
                .unwrap_or_default();
            let cur_id = info_plist_string(&info, "CFBundleIdentifier")
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "dev.macrun.app".to_string());
            if !want.is_empty() && want == cur_id {
                let cur = (&raw const NSRUNNINGAPP_SINGLETON) as *const c_void;
                cf::cf_array_create(core::ptr::null(), &raw const cur, 1, core::ptr::null())
            } else {
                cf::cf_array_create(core::ptr::null(), core::ptr::null(), 0, core::ptr::null())
            }
        }
        "runningApplicationWithProcessIdentifier:" => {
            let pid = a1 as usize as i32;
            if pid == unsafe { crate::getpid() } {
                (&raw const NSRUNNINGAPP_SINGLETON) as *mut c_void
            } else {
                core::ptr::null_mut()
            }
        }
        "processIdentifier" => (unsafe { crate::getpid() }) as usize as *mut c_void,
        "activateWithOptions:" | "isFinishedLaunching" | "ownsMenuBar" | "hide" | "unhide" => {
            1usize as *mut c_void
        }
        "isTerminated" => core::ptr::null_mut(),
        "iconForFile:" | "iconForContentType:" => {
            if sname == "iconForFile:" {
                if let Some(path) = cf::read_cf_string(a1) {
                    let main_str = main_bundle_root().to_string_lossy().into_owned();
                    if path.ends_with(".app") || path == main_str {
                        let img = objc_alloc((&raw const OBJC_CLASS_NSIMAGE) as *mut c_void);
                        if !img.is_null() {
                            NSIMAGE_NAMES
                                .lock()
                                .insert(img as usize, "NSApplicationIcon".to_string());
                            if let Some((iw, ih, ibgra)) = cached_app_icon_bgra() {
                                let cg = darwin_gui::coregraphics::cg_image_create_from_bgra(
                                    *iw, *ih, ibgra,
                                );
                                if !cg.is_null() {
                                    NSIMAGE_CGIMAGES.lock().insert(img as usize, cg as usize);
                                }
                                IMAGE_SIZES.lock().insert(
                                    img as usize,
                                    darwin_gui::coregraphics::CGSize {
                                        width: *iw as f64,
                                        height: *ih as f64,
                                    },
                                );
                            }
                            return img;
                        }
                    }
                }
            }
            ns_image_system_symbol(cf::create_cf_string_from_str("doc"))
        }
        "currentNotificationCenter" => {
            static UN_CENTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
            let cur = UN_CENTER.load(Ordering::Acquire);
            if cur != 0 {
                cur as *mut c_void
            } else {
                let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
                UN_CENTER.store(obj as usize, Ordering::Release);
                obj
            }
        }
        "requestAuthorizationWithOptions:completionHandler:" => {
            if a2 != 0 && is_valid_ptr(a2) {
                let inv = unsafe { *((a2 + 16) as *const usize) };
                if inv != 0 {
                    let f: extern "C" fn(*mut c_void, u8, *mut c_void) =
                        unsafe { core::mem::transmute(inv) };
                    f(a2 as *mut c_void, 1, core::ptr::null_mut());
                }
            }
            core::ptr::null_mut()
        }
        "setBody:" => {
            let body = cf::read_cf_string(a1).unwrap_or_default();
            USER_NOTIFICATION_BODIES.lock().insert(self_obj as usize, body);
            core::ptr::null_mut()
        }
        "body" => {
            let body = USER_NOTIFICATION_BODIES
                .lock()
                .get(&(self_obj as usize))
                .cloned()
                .unwrap_or_default();
            cf::create_cf_string_from_str(&body)
        }
        "requestWithIdentifier:content:trigger:" => {
            let req = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            if !req.is_null() {
                let id = cf::read_cf_string(a1).unwrap_or_default();
                VIEW_IDENTIFIERS.lock().insert(req as usize, id.clone());
                USER_NOTIFICATION_REQUESTS
                    .lock()
                    .insert(req as usize, (id, a2));
            }
            req
        }
        "setBadge:" => {
            USER_NOTIFICATION_BADGES.lock().insert(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "badge" => {
            USER_NOTIFICATION_BADGES
                .lock()
                .get(&(self_obj as usize))
                .copied()
                .unwrap_or(0) as *mut c_void
        }
        "typeWithFilenameExtension:" => {
            let ext = cf::read_cf_string(a1).unwrap_or_default();
            let uti = crate::frameworks::net_sec_real::uti_for_extension_or_mime(&ext);
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            if !obj.is_null() {
                VIEW_IDENTIFIERS.lock().insert(obj as usize, uti);
            }
            obj
        }
        "typeWithIdentifier:" => {
            let uti = cf::read_cf_string(a1).unwrap_or_default();
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            if !obj.is_null() {
                VIEW_IDENTIFIERS.lock().insert(obj as usize, uti);
            }
            obj
        }
        "conformsToType:" => {
            let my_id = VIEW_IDENTIFIERS
                .lock()
                .get(&(self_obj as usize))
                .cloned()
                .or_else(|| cf::read_cf_string(self_obj))
                .unwrap_or_default();
            let other_id = VIEW_IDENTIFIERS
                .lock()
                .get(&(a1 as usize))
                .cloned()
                .or_else(|| cf::read_cf_string(a1))
                .unwrap_or_else(|| {
                    // Check well-known UTType singleton pointers (e.g. UTTypeImage)
                    if a1 == (&raw const crate::objc_extra::UTTYPE_APPLICATION_CELL) as *mut c_void {
                        "com.apple.application".to_string()
                    } else {
                        "public.image".to_string()
                    }
                });
            let ok = crate::frameworks::net_sec_real::uti_conforms_to(&my_id, &other_id);
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        // --- AVFAudio: AVAudioFormat / AVAudioPCMBuffer / AVAudioEngine offline rendering ---
        "channelCount" => {
            let ch = crate::objc::AVAUDIO_FORMATS
                .lock()
                .unwrap()
                .get(&(self_obj as usize))
                .map(|&(_, c)| c as usize)
                .unwrap_or(2);
            ch as *mut c_void
        }
        "initWithPCMFormat:frameCapacity:" => {
            let fmt_ptr = a1 as usize;
            let cap = (a2 as usize).max(1);
            let channels = crate::objc::AVAUDIO_FORMATS
                .lock()
                .unwrap()
                .get(&fmt_ptr)
                .map(|&(_, c)| c as usize)
                .unwrap_or(2);
            let mut ch_vecs: Vec<Vec<f32>> = (0..channels).map(|_| vec![0.0f32; cap]).collect();
            let ptrs: Vec<*mut f32> = ch_vecs.iter_mut().map(|v| v.as_mut_ptr()).collect();
            let ptrs_box = ptrs.into_boxed_slice();
            let ptrs_raw = Box::into_raw(ptrs_box) as *mut *mut f32;
            AV_PCM_BUFFERS.lock().unwrap().insert(
                self_obj as usize,
                AvPcmBufferState {
                    channels: ch_vecs,
                    ptrs_raw: ptrs_raw as usize,
                    frame_length: 0,
                    frame_capacity: cap,
                },
            );
            self_obj
        }
        "frameLength" => {
            AV_PCM_BUFFERS
                .lock()
                .unwrap()
                .get(&(self_obj as usize))
                .map(|b| b.frame_length)
                .unwrap_or(0) as *mut c_void
        }
        "setFrameLength:" => {
            if let Some(b) = AV_PCM_BUFFERS.lock().unwrap().get_mut(&(self_obj as usize)) {
                b.frame_length = (a1 as usize).min(b.frame_capacity);
            }
            core::ptr::null_mut()
        }
        "floatChannelData" => {
            AV_PCM_BUFFERS
                .lock()
                .unwrap()
                .get(&(self_obj as usize))
                .map(|b| b.ptrs_raw)
                .unwrap_or(0) as *mut c_void
        }
        "attachNode:" | "connect:to:format:" | "prepare" => core::ptr::null_mut(),
        "mainMixerNode" | "outputNode" => {
            // Return a valid non-null node handle scoped to the engine
            let h = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            h
        }
        "enableManualRenderingMode:format:maximumFrameCount:error:" => {
            if a4 != 0 && is_valid_ptr(a4) {
                unsafe { *(a4 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            AV_ENGINE_FORMATS.lock().unwrap().insert(self_obj as usize, a2 as usize);
            1usize as *mut c_void
        }
        "manualRenderingFormat" => {
            AV_ENGINE_FORMATS
                .lock()
                .unwrap()
                .get(&(self_obj as usize))
                .copied()
                .unwrap_or(0) as *mut c_void
        }
        "startAndReturnError:" => {
            if !a1.is_null() && is_valid_ptr(a1 as usize) {
                unsafe { *(a1 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            1usize as *mut c_void
        }
        "scheduleBuffer:atTime:options:completionHandler:" => {
            AV_LAST_SCHEDULED_BUF.store(a1 as usize, std::sync::atomic::Ordering::Release);
            core::ptr::null_mut()
        }
        "renderOffline:toBuffer:error:" => {
            if a3 != 0 && is_valid_ptr(a3) {
                unsafe { *(a3 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            let req_frames = a1 as usize;
            let dst_ptr = a2 as usize;
            let src_ptr = AV_LAST_SCHEDULED_BUF.load(std::sync::atomic::Ordering::Acquire);
            let mut map = AV_PCM_BUFFERS.lock().unwrap();
            let src_copy = map.get(&src_ptr).map(|s| {
                let n = req_frames.min(s.frame_length);
                let chs: Vec<Vec<f32>> = s.channels.iter().map(|c| c[..n].to_vec()).collect();
                (n, chs)
            });
            if let (Some((n, chs)), Some(dst)) = (src_copy, map.get_mut(&dst_ptr)) {
                let copy_n = n.min(dst.frame_capacity);
                for (ci, src_ch) in chs.iter().enumerate() {
                    if let Some(dst_ch) = dst.channels.get_mut(ci) {
                        dst_ch[..copy_n].copy_from_slice(&src_ch[..copy_n]);
                    }
                }
                dst.frame_length = copy_n;
            }
            0usize as *mut c_void // AVAudioEngineManualRenderingStatusSuccess = 0
        }
        "addNotificationRequest:withCompletionHandler:" => {
            if let Some((_id, content_ptr)) = USER_NOTIFICATION_REQUESTS.lock().get(&(a1 as usize)).cloned() {
                let title = NIB_VIEW_META
                    .lock()
                    .get(&content_ptr)
                    .map(|m| m.title.clone())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "macrun".to_string());
                let body = USER_NOTIFICATION_BODIES
                    .lock()
                    .get(&content_ptr)
                    .cloned()
                    .unwrap_or_default();
                if !cfg!(test) && std::env::var_os("MACRUN_NO_NOTIFY").is_none() {
                    let _ = std::process::Command::new("notify-send")
                        .arg(&title)
                        .arg(&body)
                        .spawn();
                }
            }
            if a2 != 0 && is_valid_ptr(a2) {
                let inv = unsafe { *((a2 + 16) as *const usize) };
                if inv != 0 {
                    let f: extern "C" fn(*mut c_void, *mut c_void) =
                        unsafe { core::mem::transmute(inv) };
                    f(a2 as *mut c_void, core::ptr::null_mut());
                }
            }
            core::ptr::null_mut()
        }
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
        "isFilePackageAtPath:" => {
            let is_pkg = cf::read_cf_string(a1).is_some_and(|p| {
                let hp = darwin_sys::vfs::translate_path_str(&p);
                let path = std::path::Path::new(&hp);
                let ext = path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                path.is_dir()
                    && matches!(
                        ext.as_str(),
                        "app" | "bundle" | "framework" | "plugin" | "pkg" | "kext"
                            | "xpc" | "appex" | "rtfd" | "xcodeproj" | "xcworkspace"
                    )
            });
            (if is_pkg { 1usize } else { 0usize }) as *mut c_void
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
        _ => {
            *handled = false;
            core::ptr::null_mut()
        }
    }
}

pub(super) const SELECTORS: &[&str] = &[
    "raise:format:",
    "exceptionWithName:reason:userInfo:",
    "initWithBitmapDataPlanes:pixelsWide:pixelsHigh:bitsPerSample:samplesPerPixel:hasAlpha:isPlanar:colorSpaceName:bytesPerRow:bitsPerPixel:",
    "initWithBitmapDataPlanes:pixelsWide:pixelsHigh:bitsPerSample:samplesPerPixel:hasAlpha:isPlanar:colorSpaceName:bitmapFormat:bytesPerRow:bitsPerPixel:",
    "bitmapData",
    "pixelsWide",
    "imageRepWithData:",
    "pixelsHigh",
    "bytesPerRow",
    "UUID",
    "initWithUUIDString:",
    "UUIDString",
    "makeFirstResponder:",
    "firstResponder",
    "addObserverForName:object:queue:usingBlock:",
    "addObserver:selector:name:object:",
    "addObserver:selector:name:object:suspensionBehavior:",
    "removeObserver:",
    "removeObserver:name:object:",
    "postNotificationName:object:",
    "postNotificationName:object:userInfo:",
    "postNotificationName:object:userInfo:deliverImmediately:",
    "notificationWithName:object:",
    "notificationWithName:object:userInfo:",
    "postNotification:",
    "defaultQueue",
    "enqueueNotification:postingStyle:",
    "enqueueNotification:postingStyle:coalesceMask:forModes:",
    "userInfo",
    "name",
    "object",
    "validateMenuItem:",
    "sendAction:to:from:",
    "stop:",
    "finishLaunching",
    "terminate:",
    "isRunning",
    "run",
    "distantFuture",
    "distantPast",
    "date",
    "mainRunLoop",
    "currentRunLoop",
    "getCFRunLoop",
    "currentMode",
    "runMode:beforeDate:",
    "runUntilDate:",
    "addTimer:forMode:",
    "performBlock:",
    "performInModes:block:",
    "addPort:forMode:",
    "removePort:forMode:",
    "nextEventMatchingMask:untilDate:inMode:dequeue:",
    "hash",
    "superclass",
    "isSubclassOfClass:",
    "performSelector:",
    "performSelector:withObject:",
    "performSelector:withObject:withObject:",
    "performSelectorOnMainThread:withObject:waitUntilDone:",
    "performSelectorOnMainThread:withObject:waitUntilDone:modes:",
    "performSelectorInBackground:withObject:",
    "mainQueue",
    "blockOperationWithBlock:",
    "addExecutionBlock:",
    "addDependency:",
    "addOperations:waitUntilFinished:",
    "pipe",
    "fileHandleForReading",
    "readDataToEndOfFile",
    "setExecutableURL:",
    "setArguments:",
    "setStandardOutput:",
    "launchAndReturnError:",
    "waitUntilExit",
    "terminationStatus",
    "copyItemAtPath:toPath:error:",
    "createSymbolicLinkAtPath:withDestinationPath:error:",
    "contentsEqualAtPath:andPath:",
    "destinationOfSymbolicLinkAtPath:error:",
    "contentsOfDirectoryAtPath:error:",
    "attributesOfItemAtPath:error:",
    "enumeratorAtPath:",
    "getResourceValue:forKey:error:",
    "checkResourceIsReachableAndReturnError:",
    "fileHFSTypeCode",
    "isSupersetOfSet:",
    "sharedAppleEventManager",
    "URLByAppendingPathComponent:",
    "dictionaryWithContentsOfURL:error:",
    "windowNumber",
    "setName:",
    "cancelPerformSelectorsWithTarget:",
    "whitespaceAndNewlineCharacterSet",
    "characterSetWithCharactersInString:",
    "stringByTrimmingCharactersInSet:",
    "URLQueryAllowedCharacterSet",
    "URLFragmentAllowedCharacterSet",
    "URLPathAllowedCharacterSet",
    "URLHostAllowedCharacterSet",
    "URLUserAllowedCharacterSet",
    "URLPasswordAllowedCharacterSet",
    "stringByAddingPercentEncodingWithAllowedCharacters:",
    "stringByAddingPercentEscapesUsingEncoding:",
    "stringByRemovingPercentEncoding",
    "initWithBase64EncodedString:options:",
    "initWithLocaleIdentifier:",
    "timeZoneForSecondsFromGMT:",
    "physicalMemory",
    "processorCount",
    "activeProcessorCount",
    "addOperationWithBlock:",
    "addOperation:",
    "cancelAllOperations",
    "waitUntilAllOperationsAreFinished",
    "setMaxConcurrentOperationCount:",
    "setSuspended:",
    "operationCount",
    "detachNewThreadSelector:toTarget:withObject:",
    "sleepForTimeInterval:",
    "sleepUntilDate:",
    "setThreadPriority:",
    "threadPriority",
    "performSelector:onThread:withObject:waitUntilDone:",
    "performSelector:onThread:withObject:waitUntilDone:modes:",
    "isProxy",
    "resolveClassMethod:",
    "resolveInstanceMethod:",
    "retainCount",
    "allowsWeakReference",
    "retainWeakReference",
    "zone",
    "debugDescription",
    "load",
    "initialize",
    "finalize",
    "doesNotRecognizeSelector:",
    "forwardInvocation:",
    "forwardingTargetForSelector:",
    "copyWithZone:",
    "replacementObjectForCoder:",
    "replacementObjectForKeyedArchiver:",
    "awakeAfterUsingCoder:",
    "autoContentAccessingProxy",
    "classForCoder",
    "classForKeyedArchiver",
    "classForArchiver",
    "instancesRespondToSelector:",
    "instanceMethodForSelector:",
    "methodSignatureForSelector:",
    "selector",
    "invokeWithTarget:",
    "instanceMethodSignatureForSelector:",
    "version",
    "setVersion:",
    "isNSObject__",
    "isNSString__",
    "isNSArray__",
    "isNSDictionary__",
    "isNSData__",
    "isNSDate__",
    "isNSTimeZone__",
    "isNSNumber__",
    "isNSValue__",
    "isNSSet__",
    "isNSOrderedSet__",
    "isCFType__",
    "isKindOfClass:",
    "isMemberOfClass:",
    "class",
    "respondsToSelector:",
    "isOperatingSystemAtLeastVersion:",
    "isMainThread",
    "mainThread",
    "currentThread",
    "isEqual:",
    "isEqualTo:",
    "isEqualToData:",
    "isEqualToURL:",
    "interpretKeyEvents:",
    "sharedWorkspace",
    "activateFileViewerSelectingURLs:",
    "selectFile:inFileViewerRootedAtPath:",
    "currentApplication",
    "runningApplications",
    "frontmostApplication",
    "runningApplicationsWithBundleIdentifier:",
    "runningApplicationWithProcessIdentifier:",
    "processIdentifier",
    "activateWithOptions:",
    "isFinishedLaunching",
    "ownsMenuBar",
    "hide",
    "unhide",
    "isTerminated",
    "iconForFile:",
    "iconForContentType:",
    "currentNotificationCenter",
    "requestAuthorizationWithOptions:completionHandler:",
    "setBody:",
    "body",
    "requestWithIdentifier:content:trigger:",
    "setBadge:",
    "badge",
    "typeWithFilenameExtension:",
    "typeWithIdentifier:",
    "conformsToType:",
    "channelCount",
    "initWithPCMFormat:frameCapacity:",
    "frameLength",
    "setFrameLength:",
    "floatChannelData",
    "attachNode:",
    "connect:to:format:",
    "prepare",
    "mainMixerNode",
    "outputNode",
    "enableManualRenderingMode:format:maximumFrameCount:error:",
    "manualRenderingFormat",
    "startAndReturnError:",
    "scheduleBuffer:atTime:options:completionHandler:",
    "renderOffline:toBuffer:error:",
    "addNotificationRequest:withCompletionHandler:",
    "fileURLWithPath:",
    "initFileURLWithPath:",
    "bookmarkDataWithOptions:includingResourceValuesForKeys:relativeToURL:error:",
    "URLByResolvingBookmarkData:options:relativeToURL:bookmarkDataIsStale:error:",
    "startAccessingSecurityScopedResource",
    "stopAccessingSecurityScopedResource",
    "isFilePackageAtPath:",
    "openURL:",
    "launchApplication:",
    "openFile:",
    "setEventHandler:andSelector:forEventClass:andEventID:",
    "discoverySessionWithDeviceTypes:mediaType:position:",
    "devices",
];
