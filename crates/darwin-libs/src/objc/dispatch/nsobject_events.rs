use crate::objc::*;
use super::MsgArgs;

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
        "pixelsHigh" => BITMAP_IMAGE_REPS.lock().get(&(self_obj as usize)).map(|e| e.2)
            .unwrap_or(1) as *mut c_void,
        "bytesPerRow" => BITMAP_IMAGE_REPS.lock().get(&(self_obj as usize)).map(|e| e.3)
            .unwrap_or(4) as *mut c_void,
        "UUID" => {
            static NEXT_UUID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            let n = NEXT_UUID.fetch_add(1, Ordering::Relaxed);
            cf::create_cf_string_from_str(&format!("A1B2C3D4-E5F6-4000-8000-{n:012X}"))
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
                    post_ns_notification(&name, n.object);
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
            if APP_MAIN_MODE.load(Ordering::Acquire) && is_nsapp(self_obj) {
                app_finish_launching();
            }
            core::ptr::null_mut()
        }
        "terminate:" => {
            if APP_MAIN_MODE.load(Ordering::Acquire) && is_nsapp(self_obj) && !app_should_terminate() {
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
            if APP_MAIN_MODE.load(Ordering::Acquire) && is_nsapp(self_obj) {
                // `NSApplicationMain` owns the main thread: block in the AppKit event loop until `stop:`.
                run_app_main_loop(self_obj);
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
                let cls = object_get_class(self_obj as *const *const ObjcClass);
                let target_cls = if cls as usize == (&raw const OBJC_METACLASS_NSOBJECT) as usize
                    || unsafe { (*cls).vtable as usize == OBJC_CLASS_MAGIC }
                {
                    let self_mc = unsafe { &*(self_obj as *const MachOObjcClass) };
                    if self_mc.vtable as usize == OBJC_CLASS_MAGIC {
                        self_obj as *const ObjcClass
                    } else {
                        cls
                    }
                } else {
                    cls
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
            core::ptr::null_mut()
        }
        "forwardingTargetForSelector:" => core::ptr::null_mut(),
        "copyWithZone:"
        | "replacementObjectForCoder:"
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
                let sig_cls = objc_look_up_class(c"NSMethodSignature".as_ptr());
                let cls_ptr = if sig_cls.is_null() {
                    (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void
                } else {
                    sig_cls as *mut c_void
                };
                objc_alloc(cls_ptr)
            }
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
        "runningApplications" => {
            let cur = (&raw const NSAPP_SINGLETON) as *const c_void;
            cf::cf_array_create(core::ptr::null(), &raw const cur, 1, core::ptr::null())
        }
        "frontmostApplication" => (&raw const NSAPP_SINGLETON) as *mut c_void,
        "iconForFile:" | "iconForContentType:" => {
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
                USER_NOTIFICATION_REQUESTS
                    .lock()
                    .insert(req as usize, (id, a2));
            }
            req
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
    "pixelsHigh",
    "bytesPerRow",
    "UUID",
    "UUIDString",
    "makeFirstResponder:",
    "firstResponder",
    "addObserverForName:object:queue:usingBlock:",
    "addObserver:selector:name:object:",
    "removeObserver:",
    "removeObserver:name:object:",
    "postNotificationName:object:",
    "postNotificationName:object:userInfo:",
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
    "runningApplications",
    "frontmostApplication",
    "iconForFile:",
    "iconForContentType:",
    "currentNotificationCenter",
    "requestAuthorizationWithOptions:completionHandler:",
    "setBody:",
    "body",
    "requestWithIdentifier:content:trigger:",
    "addNotificationRequest:withCompletionHandler:",
    "fileURLWithPath:",
    "initFileURLWithPath:",
    "bookmarkDataWithOptions:includingResourceValuesForKeys:relativeToURL:error:",
    "URLByResolvingBookmarkData:options:relativeToURL:bookmarkDataIsStale:error:",
    "startAccessingSecurityScopedResource",
    "stopAccessingSecurityScopedResource",
    "openURL:",
    "launchApplication:",
    "openFile:",
];
