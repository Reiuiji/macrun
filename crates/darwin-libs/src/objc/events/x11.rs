use crate::objc::*;

/// Drain X11 events, synthesize Cocoa `NSEvent` objects, and forward them into AppKit/Qt views.
/// Debug hook: `MACRUN_AUTOCLICK="x,y;x,y"` (window content coords, top-left origin) injects
/// synthetic left clicks into the key window after `MACRUN_AUTOCLICK_DELAY_MS` (default 2500ms).
pub(in crate::objc) static AUTOCLICK_STATE: Mutex<Option<(std::time::Instant, Vec<(i32, i32)>)>> = Mutex::new(None);

pub(in crate::objc) fn take_autoclick_events() -> Vec<darwin_gui::x11_backend::X11Event> {
    let mut g = AUTOCLICK_STATE.lock().unwrap();
    if g.is_none() {
        let Ok(spec) = std::env::var("MACRUN_AUTOCLICK") else {
            *g = Some((std::time::Instant::now(), Vec::new()));
            return Vec::new();
        };
        let delay = std::env::var("MACRUN_AUTOCLICK_DELAY_MS")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(2500);
        let pts: Vec<(i32, i32)> = spec
            .split(';')
            .filter_map(|p| {
                let mut it = p.split(',');
                Some((it.next()?.trim().parse().ok()?, it.next()?.trim().parse().ok()?))
            })
            .collect();
        *g = Some((std::time::Instant::now() + std::time::Duration::from_millis(delay), pts));
    }
    let Some((when, pts)) = g.as_mut() else {
        return Vec::new();
    };
    if pts.is_empty() || std::time::Instant::now() < *when {
        return Vec::new();
    }
    let (x, y) = pts.remove(0);
    *when = std::time::Instant::now() + std::time::Duration::from_millis(600);
    drop(g);
    let kw = if std::env::var_os("MACRUN_AUTOCLICK_MAIN").is_some() {
        let frames = WINDOW_FRAMES.lock();
        let vis = WINDOW_VISIBLE.lock();
        vis.iter()
            .filter(|&(&w, &is_vis)| is_vis && win_id_for_window(w).is_some())
            .map(|(&w, _)| {
                let area = frames
                    .get(&w)
                    .map(|r| (r.size.width.max(0.0) * r.size.height.max(0.0)) as u64)
                    .unwrap_or(0);
                (area, w)
            })
            .max_by_key(|&(area, _)| area)
            .map(|(_, w)| w)
            .unwrap_or_else(|| KEY_WINDOW.load(Ordering::Acquire))
    } else {
        KEY_WINDOW.load(Ordering::Acquire)
    };
    let (win_id, yy) = if let Some(dd_wid) = menubar::active_dropdown_win_id() {
        (dd_wid, y)
    } else {
        let Some(wid) = win_id_for_window(kw) else {
            return Vec::new();
        };
        let adj = if menubar::has_menubar(wid) { y + menubar::MENU_BAR_HEIGHT as i32 } else { y };
        (wid, adj)
    };
    eprintln!("[macrun-autoclick] click win=0x{kw:x} (wid={win_id}) at ({x},{y})");
    vec![
        darwin_gui::x11_backend::X11Event::MouseDown { win_id, button: 1, x, y: yy, state: 0 },
        darwin_gui::x11_backend::X11Event::MouseUp { win_id, button: 1, x, y: yy, state: 0 },
    ]
}

pub(in crate::objc) type MainSelectorJob = (
    usize,
    usize,
    usize,
    Option<std::sync::Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>>,
);
pub(in crate::objc) static MAIN_THREAD_SELECTOR_QUEUE: Mutex<std::collections::VecDeque<MainSelectorJob>> =
    Mutex::new(std::collections::VecDeque::new());
pub(in crate::objc) static MAIN_THREAD_HOOK_ONCE: std::sync::Once = std::sync::Once::new();
/// Active generic `NSSplitView` divider drag: `(nswin, split_view_ptr, divider_idx, is_vertical)`.
static ACTIVE_GENERIC_SPLIT_DRAG: Mutex<Option<(usize, usize, isize, bool)>> = Mutex::new(None);

fn try_begin_generic_split_view_drag(nswin: usize, x: i32, y: i32) -> bool {
    let Some(cv) = view_for_window(nswin) else {
        return false;
    };
    let fx = x as f64;
    let fy = y as f64;
    for sv in collect_view_subtree(cv).into_iter().rev() {
        if is_view_or_ancestor_hidden(sv) {
            continue;
        }
        let is_split = objc_opt_is_kind_of_class(
            sv as *const c_void,
            (&raw const crate::objc_extra::OBJC_CLASS_NSSPLITVIEW) as *const c_void,
        ) != 0
            || NIB_VIEW_META.lock().get(&sv).is_some_and(|m| {
                m.class_name == "NSSplitView" || m.class_name.ends_with("SplitView")
            });
        if !is_split {
            continue;
        }
        let Some((ow, rx, ry, rw, rh)) = view_content_top_down_rect(sv) else {
            continue;
        };
        if ow != nswin || rw <= 8.0 || rh <= 8.0 {
            continue;
        }
        if fx < rx || fx > rx + rw || fy < ry || fy > ry + rh {
            continue;
        }
        let is_vert = NIB_VIEW_META
            .lock()
            .get(&sv)
            .is_some_and(|m| m.is_vertical);
        let visible: Vec<usize> = {
            let kids = VIEW_SUBVIEWS.lock().get(&sv).cloned().unwrap_or_default();
            let hid = VIEW_HIDDEN.lock();
            kids.into_iter()
                .filter(|k| !hid.get(k).copied().unwrap_or(false))
                .collect()
        };
        if visible.len() < 2 {
            continue;
        }
        let max_dim = if is_vert { rw } else { rh };
        let local_coord = if is_vert { fx - rx } else { fy - ry };
        for i in 0..(visible.len() - 1) {
            let c0 = visible[i];
            let r0 = WINDOW_FRAMES.lock().get(&c0).copied().unwrap_or_default();
            if r0.size.width <= 0.0 || r0.size.height <= 0.0 {
                continue;
            }
            let div_pos = SPLIT_DIVIDER_POS
                .lock()
                .get(&(sv, i as isize))
                .copied()
                .unwrap_or_else(|| {
                    if is_vert {
                        r0.origin.x + r0.size.width
                    } else {
                        r0.origin.y + r0.size.height
                    }
                });
            if div_pos > 2.0 && div_pos < max_dim - 2.0 && (local_coord - div_pos).abs() <= 4.0 {
                *ACTIVE_GENERIC_SPLIT_DRAG.lock().unwrap() =
                    Some((nswin, sv, i as isize, is_vert));
                return true;
            }
        }
    }
    false
}

pub fn drain_main_thread_selectors() -> usize {
    let mut fired = 0usize;
    loop {
        let job = MAIN_THREAD_SELECTOR_QUEUE.lock().unwrap().pop_front();
        let Some((target, sel_ptr, arg, done_pair)) = job else {
            break;
        };
        if target != 0 && sel_ptr != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
                unsafe { core::mem::transmute(objc_msg_send as *const ()) };
            let _ = f(target as *mut c_void, sel_ptr as *const c_char, arg as *mut c_void);
            fired += 1;
        }
        if target != 0 && is_valid_ptr(target) {
            objc_release(target as *mut c_void);
        }
        if arg != 0 && is_valid_ptr(arg) {
            objc_release(arg as *mut c_void);
        }
        if let Some(pair) = done_pair {
            let (lock, cv) = &*pair;
            let mut g = lock.lock().unwrap();
            *g = true;
            cv.notify_all();
        }
    }
    fired
}

pub fn ensure_main_thread_selector_hook() {
    MAIN_THREAD_HOOK_ONCE.call_once(|| {
        cf::register_main_thread_drain_hook(drain_main_thread_selectors);
    });
}

pub fn pump_x11_events() -> usize {
    ensure_main_thread_selector_hook();
    darwin_gui::webkit::pump_events();
    let _ = drain_main_thread_selectors();
    let mut events = darwin_gui::x11_backend::pump_events();
    events.extend(take_autoclick_events());
    let count = events.len();
    for ev in events {
        if ACTIVE_DRAG.lock().unwrap().is_some() {
            match ev {
                darwin_gui::x11_backend::X11Event::MouseMove {
                    win_id,
                    x,
                    y,
                    state,
                } => {
                    if let Some(nswin) = find_nswin_by_win_id(win_id) {
                        let adj_y = if menubar::has_menubar(win_id) {
                            y - menubar::MENU_BAR_HEIGHT as i32
                        } else {
                            y
                        };
                        handle_drag_mouse_move(nswin, x, adj_y, map_x11_modifiers(state));
                    }
                    continue;
                }
                darwin_gui::x11_backend::X11Event::MouseUp {
                    win_id,
                    button,
                    x,
                    y,
                    state,
                } => {
                    let btn_bit = 1usize << (button.saturating_sub(1).min(7));
                    CURRENT_PRESSED_BUTTONS.fetch_and(!btn_bit, Ordering::Relaxed);
                    let mods = map_x11_modifiers(state);
                    let target = find_nswin_by_win_id(win_id).map(|nswin| {
                        let adj_y = if menubar::has_menubar(win_id) {
                            y - menubar::MENU_BAR_HEIGHT as i32
                        } else {
                            y
                        };
                        (nswin, x, adj_y, mods)
                    });
                    finish_active_drag(target, false);
                    continue;
                }
                darwin_gui::x11_backend::X11Event::KeyDown { keysym: 0xff1b, .. } => {
                    finish_active_drag(None, true);
                    continue;
                }
                _ => {}
            }
        }
        let effective_ev = match menubar::handle_x11_event(
            &ev,
            find_nswin_by_win_id,
            notify_menu_will_open,
            notify_menu_did_close,
        ) {
            menubar::MenuEventAction::Consumed => continue,
            menubar::MenuEventAction::InvokeItem {
                item_ptr,
                target,
                action,
            } => {
                invoke_menu_action(item_ptr, target, action);
                continue;
            }
            menubar::MenuEventAction::PassThrough => ev,
            menubar::MenuEventAction::ForwardAdjustedY { y: adj_y } => match ev {
                darwin_gui::x11_backend::X11Event::MouseDown {
                    win_id,
                    button,
                    x,
                    state,
                    ..
                } => darwin_gui::x11_backend::X11Event::MouseDown {
                    win_id,
                    button,
                    x,
                    y: adj_y,
                    state,
                },
                darwin_gui::x11_backend::X11Event::MouseUp {
                    win_id,
                    button,
                    x,
                    state,
                    ..
                } => darwin_gui::x11_backend::X11Event::MouseUp {
                    win_id,
                    button,
                    x,
                    y: adj_y,
                    state,
                },
                darwin_gui::x11_backend::X11Event::MouseMove {
                    win_id, x, state, ..
                } => darwin_gui::x11_backend::X11Event::MouseMove {
                    win_id,
                    x,
                    y: adj_y,
                    state,
                },
                darwin_gui::x11_backend::X11Event::Scroll {
                    win_id,
                    x,
                    delta_y,
                    state,
                    ..
                } => darwin_gui::x11_backend::X11Event::Scroll {
                    win_id,
                    x,
                    y: adj_y,
                    delta_y,
                    state,
                },
                other => other,
            },
        };
        match effective_ev {
            darwin_gui::x11_backend::X11Event::Expose { win_id } => {
                if let Some(nswin) = find_nswin_by_win_id(win_id) {
                    mark_window_dirty(nswin);
                }
            }
            darwin_gui::x11_backend::X11Event::Moved { win_id, x, y } => {
                if let Some(nswin) = find_nswin_by_win_id(win_id) {
                    let inset = darwin_gui::x11_backend::window_top_inset(win_id);
                    let (_sw, sh) = darwin_gui::x11_backend::screen_dimensions();
                    {
                        let mut guard = WINDOW_FRAMES.lock();
                        let map = &mut *guard;
                        if let Some(frame) = map.get_mut(&nswin) {
                            frame.origin.x = x as f64;
                            frame.origin.y = sh - (y as f64 + inset as f64 + frame.size.height);
                        }
                    }
                    post_ns_notification("NSWindowDidMoveNotification", nswin as *mut c_void);
                    invoke_window_delegate_sel(nswin, c"windowDidMove:");
                }
            }
            darwin_gui::x11_backend::X11Event::Resize {
                win_id,
                width,
                height,
            } => {
                if let Some(nswin) = find_nswin_by_win_id(win_id) {
                    let view = WINDOW_VIEWS.lock().get(&nswin).copied();
                    let old_cv_size = {
                        let mut guard = WINDOW_FRAMES.lock();
                        let map = &mut *guard;
                        let prev_cv = view.and_then(|v| map.get(&v).map(|r| r.size));
                        let entry = map.entry(nswin).or_insert(darwin_gui::coregraphics::CGRect {
                            origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                            size: darwin_gui::coregraphics::CGSize {
                                width: width as f64,
                                height: height as f64,
                            },
                        });
                        let old_h = entry.size.height;
                        entry.size.width = width as f64;
                        entry.size.height = height as f64;
                        entry.origin.y += old_h - entry.size.height;
                        if let Some(v) = view {
                            map.insert(
                                v,
                                darwin_gui::coregraphics::CGRect {
                                    origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                                    size: darwin_gui::coregraphics::CGSize {
                                        width: width as f64,
                                        height: height as f64,
                                    },
                                },
                            );
                        }
                        prev_cv
                    };
                    if let Some(v) = view {
                        if let Some(old_sz) = old_cv_size {
                            propagate_view_resize(
                                v,
                                old_sz,
                                darwin_gui::coregraphics::CGSize {
                                    width: width as f64,
                                    height: height as f64,
                                },
                            );
                        }
                        sync_view_subtree_gl_rects(v);
                        invoke_window_delegate_sel(nswin, c"windowDidResize:");
                    }
                    { let mut m = WORKSPACE_SPLIT_Y.lock();
                        m.remove(&nswin);
                    }
                    { let mut s = WORKSPACE_SPLIT_USER_DRAGGED.lock();
                        s.remove(&nswin);
                    }
                    post_ns_notification("NSWindowDidResizeNotification", nswin as *mut c_void);
                    if let Some(v) = view {
                        post_ns_notification("NSViewFrameDidChangeNotification", v as *mut c_void);
                    }
                    mark_window_dirty(nswin);
                }
            }
            darwin_gui::x11_backend::X11Event::MouseDown {
                win_id,
                button,
                x,
                y,
                state,
            } => {
                let Some(nswin) = find_nswin_by_win_id(win_id) else {
                    continue;
                };
                if window_can_become_key(nswin) {
                    set_key_window(nswin);
                }
                let mods = map_x11_modifiers(state);
                CURRENT_MODIFIER_FLAGS.store(mods, Ordering::Relaxed);
                let btn_bit = 1usize << (button.saturating_sub(1).min(7));
                CURRENT_PRESSED_BUTTONS.fetch_or(btn_bit, Ordering::Relaxed);

                let frame = window_frame_or_default(nswin);
                let cocoa_y = (frame.size.height - y as f64).max(0.0);
                *LAST_SCREEN_MOUSE.lock().unwrap() = darwin_gui::coregraphics::CGPoint {
                    x: frame.origin.x + x as f64,
                    y: frame.origin.y + cocoa_y,
                };
                let now = event_timestamp_secs();
                let click_cnt = next_click_count(win_id, button, x, y, now);
                let (ev_type, btn_num, sel): (usize, isize, &CStr) = match button {
                    3 => (3, 1, c"rightMouseDown:"),
                    2 => (25, 2, c"otherMouseDown:"),
                    _ => (1, 0, c"mouseDown:"),
                };
                let ev_ptr = alloc_ns_event(NsEventObj {
                    isa: &raw const OBJC_CLASS_NSEVENT,
                    event_type: ev_type,
                    window: nswin as *mut c_void,
                    location_in_window: darwin_gui::coregraphics::CGPoint {
                        x: x as f64,
                        y: cocoa_y,
                    },
                    button_number: btn_num,
                    click_count: click_cnt,
                    modifier_flags: mods,
                    key_code: 0,
                    chars_cf: empty_cf_string(),
                    delta_y: 0.0,
                    timestamp: now,
                });
                CURRENT_EVENT.store(ev_ptr as usize, Ordering::Release);
                if button == 1 && try_begin_generic_split_view_drag(nswin, x, y) {
                    continue;
                }
                if button == 1 && try_handle_qlab_workspace_left_click(nswin, frame, x, y) {
                    continue;
                }
                let mut target = hit_test_guest_view(nswin, x as f64, cocoa_y, sel).or_else(|| view_for_window(nswin));
                if button == 3 {
                    try_handle_qlab_workspace_right_click(nswin, frame, y, &mut target);
                }
                MOUSE_DOWN_VIEW.store(target.unwrap_or(0), Ordering::Release);
                if let Some(view) = target {
                    if {
                        static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                        *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
                    } {
                        eprintln!(
                            "[macrun-gui] mouseDown(win_id={win_id}, btn={button}, x11=({x},{y}), cocoa_y={cocoa_y:.1}, view=0x{view:x})"
                        );
                    }
                    dispatch_view_event(view, sel, ev_ptr);
                    if button == 3 && !menubar::has_active_dropdown() {
                        let mfe_sel = sel_register_name(c"menuForEvent:".as_ptr());
                        let mfe_imp = resolve_macho_imp(view as *mut c_void, mfe_sel);
                        let menu_ptr = if mfe_imp != 0 {
                            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
                                unsafe { core::mem::transmute(mfe_imp) };
                            f(view as *mut c_void, mfe_sel, ev_ptr) as usize
                        } else {
                            msg_send0(view as *mut c_void, c"menu") as usize
                        };
                        if menu_ptr != 0 {
                            menubar::open_context_menu(
                                nswin,
                                win_id,
                                menu_ptr,
                                x,
                                y,
                                notify_menu_will_open,
                                notify_menu_did_close,
                            );
                        }
                    }
                    mark_window_dirty(nswin);
                }
            }
            darwin_gui::x11_backend::X11Event::MouseUp {
                win_id,
                button,
                x,
                y,
                state,
            } => {
                let Some(nswin) = find_nswin_by_win_id(win_id) else {
                    continue;
                };
                let mods = map_x11_modifiers(state);
                CURRENT_MODIFIER_FLAGS.store(mods, Ordering::Relaxed);
                let btn_bit = 1usize << (button.saturating_sub(1).min(7));
                CURRENT_PRESSED_BUTTONS.fetch_and(!btn_bit, Ordering::Relaxed);

                let frame = window_frame_or_default(nswin);
                let cocoa_y = (frame.size.height - y as f64).max(0.0);
                *LAST_SCREEN_MOUSE.lock().unwrap() = darwin_gui::coregraphics::CGPoint {
                    x: frame.origin.x + x as f64,
                    y: frame.origin.y + cocoa_y,
                };
                let (ev_type, btn_num, sel): (usize, isize, &CStr) = match button {
                    3 => (4, 1, c"rightMouseUp:"),
                    2 => (26, 2, c"otherMouseUp:"),
                    _ => (2, 0, c"mouseUp:"),
                };
                let ev_ptr = alloc_ns_event(NsEventObj {
                    isa: &raw const OBJC_CLASS_NSEVENT,
                    event_type: ev_type,
                    window: nswin as *mut c_void,
                    location_in_window: darwin_gui::coregraphics::CGPoint {
                        x: x as f64,
                        y: cocoa_y,
                    },
                    button_number: btn_num,
                    click_count: current_click_count(win_id, button),
                    modifier_flags: mods,
                    key_code: 0,
                    chars_cf: empty_cf_string(),
                    delta_y: 0.0,
                    timestamp: event_timestamp_secs(),
                });
                CURRENT_EVENT.store(ev_ptr as usize, Ordering::Release);
                let raw_down = MOUSE_DOWN_VIEW.swap(0, Ordering::AcqRel);
                let down_view = if is_live_mouse_view(raw_down) {
                    raw_down
                } else {
                    0
                };
                let guest_up = (down_view != 0 && Some(down_view) != view_for_window(nswin)).then(|| {
                    let cls = unsafe { *(down_view as *const *const MachOObjcClass) };
                    lookup_imp_from_class(cls, sel_str(sel_register_name(sel.as_ptr()))) != 0
                }) == Some(true);
                if button == 1 {
                    let mut gen_drag = ACTIVE_GENERIC_SPLIT_DRAG.lock().unwrap();
                    if gen_drag.is_some_and(|(w, _, _, _)| w == nswin) {
                        *gen_drag = None;
                        drop(gen_drag);
                        mark_window_dirty(nswin);
                        continue;
                    }
                    drop(gen_drag);
                    let mut drag = ACTIVE_SPLIT_DRAG.lock().unwrap();
                    if *drag == Some(nswin) {
                        *drag = None;
                        drop(drag);
                        mark_window_dirty(nswin);
                        continue;
                    }
                }
                if raw_down != 0 && down_view == 0 {
                    continue;
                }
                if button == 1 && hit_test_and_dispatch_nib_click(nswin, x as f64, cocoa_y) {
                    continue;
                }
                if guest_up {
                    if {
                        static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                        *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
                    } {
                        eprintln!("[macrun-gui] mouseUp -> guest view 0x{down_view:x}");
                    }
                    let before_rows: usize = Some(TABLE_ROW_COUNT.with(|m| m.values().sum()))
                        .unwrap_or(0);
                    dispatch_view_event(down_view, sel, ev_ptr);
                    let mut all_tvs: Vec<usize> = Some(TABLE_DATASOURCES.with(|m| m.keys().copied().collect()))
                        .unwrap_or_default();
                    {
                        let m = NIB_VIEW_META.lock();
                        for (&v, md) in m.iter() {
                            if md.class_name == "CueListOutlineView" && !all_tvs.contains(&v) {
                                all_tvs.push(v);
                            }
                        }
                    }
                    let tvs: Vec<usize> = all_tvs
                        .into_iter()
                        .filter(|&tv| is_cue_list_outline_view(tv))
                        .collect();
                    for tv in tvs {
                        let _ = reload_outline_view_rows(tv);
                    }
                    let after_rows: usize = Some(TABLE_ROW_COUNT.with(|m| m.values().sum()))
                        .unwrap_or(0);
                    if button == 1 && after_rows == before_rows {
                        let is_cue_bar_icon = NIB_VIEW_META.lock().get(&down_view)
                            .is_some_and(|md| md.class_name == "CueBarIcon");
                        if is_cue_bar_icon {
                            let ctrl = msg_send0(down_view as *mut c_void, c"cueBarController");
                            let ccls = msg_send0(down_view as *mut c_void, c"cueClass");
                            if !ctrl.is_null() && !ccls.is_null() {
                                let bsel = sel_register_name(c"buildCueOfType:".as_ptr());
                                let bimp = resolve_macho_imp(ctrl, bsel);
                                if bimp != 0 {
                                    let bf: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
                                        unsafe { core::mem::transmute(bimp) };
                                    let _ = bf(ctrl, bsel, ccls);
                                }
                            }
                        }
                    }
                    mark_window_dirty(nswin);
                    continue;
                }
                if let Some(view) = view_for_window(nswin) {
                    if {
                        static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                        *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
                    } {
                        eprintln!(
                            "[macrun-gui] mouseUp(win_id={win_id}, btn={button}, x11=({x},{y}), cocoa_y={cocoa_y:.1}, view=0x{view:x})"
                        );
                    }
                    dispatch_view_event(view, sel, ev_ptr);
                    mark_window_dirty(nswin);
                    if !window_can_become_key(nswin) {
                        let kw = KEY_WINDOW.load(Ordering::Acquire);
                        if kw != 0 {
                            mark_window_dirty(kw);
                        }
                    }
                }
            }
            darwin_gui::x11_backend::X11Event::MouseMove {
                win_id,
                x,
                y,
                state,
            } => {
                let Some(nswin) = find_nswin_by_win_id(win_id) else {
                    continue;
                };
                let mods = map_x11_modifiers(state);
                CURRENT_MODIFIER_FLAGS.store(mods, Ordering::Relaxed);
                let pressed = CURRENT_PRESSED_BUTTONS.load(Ordering::Relaxed);
                if (pressed & 1) != 0 {
                    let gen_drag = *ACTIVE_GENERIC_SPLIT_DRAG.lock().unwrap();
                    if let Some((drag_win, sv, div_idx, is_vert)) = gen_drag {
                        if drag_win == nswin {
                            if let Some((_, rx, ry, _rw, _rh)) = view_content_top_down_rect(sv) {
                                let raw_pos = if is_vert {
                                    (x as f64 - rx).max(0.0)
                                } else {
                                    (y as f64 - ry).max(0.0)
                                };
                                let set_pos_fn: extern "C" fn(
                                    *mut c_void,
                                    *const c_char,
                                    f64,
                                    isize,
                                ) = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                                set_pos_fn(
                                    sv as *mut c_void,
                                    sel_register_name(c"setPosition:ofDividerAtIndex:".as_ptr()),
                                    raw_pos,
                                    div_idx,
                                );
                            }
                            continue;
                        }
                    }
                }
                if (pressed & 1) != 0 && *ACTIVE_SPLIT_DRAG.lock().unwrap() == Some(nswin) {
                    let frame = window_frame_or_default(nswin);
                    let max_y = (frame.size.height as i32 - 90).max(190);
                    let clamped = y.clamp(165, max_y);
                    WORKSPACE_SPLIT_Y.lock()
                        .insert(nswin, clamped);
                    WORKSPACE_SPLIT_USER_DRAGGED.lock()
                        .insert(nswin);
                    mark_window_dirty(nswin);
                    continue;
                }
                let (ev_type, btn_num, sel): (usize, isize, &CStr) = if (pressed & 1) != 0 {
                    (6, 0, c"mouseDragged:")
                } else if (pressed & 4) != 0 {
                    (7, 1, c"rightMouseDragged:")
                } else if (pressed & 2) != 0 {
                    (27, 2, c"otherMouseDragged:")
                } else {
                    (5, 0, c"mouseMoved:")
                };
                let frame = window_frame_or_default(nswin);
                let cocoa_y = (frame.size.height - y as f64).max(0.0);
                *LAST_SCREEN_MOUSE.lock().unwrap() = darwin_gui::coregraphics::CGPoint {
                    x: frame.origin.x + x as f64,
                    y: frame.origin.y + cocoa_y,
                };
                let ev_ptr = alloc_ns_event(NsEventObj {
                    isa: &raw const OBJC_CLASS_NSEVENT,
                    event_type: ev_type,
                    window: nswin as *mut c_void,
                    location_in_window: darwin_gui::coregraphics::CGPoint {
                        x: x as f64,
                        y: cocoa_y,
                    },
                    button_number: btn_num,
                    click_count: 1,
                    modifier_flags: mods,
                    key_code: 0,
                    chars_cf: empty_cf_string(),
                    delta_y: 0.0,
                    timestamp: event_timestamp_secs(),
                });
                CURRENT_EVENT.store(ev_ptr as usize, Ordering::Release);
                let target = if pressed != 0 {
                    live_mouse_down_view()
                } else {
                    view_for_window(nswin)
                };
                if let Some(view) = target {
                    dispatch_view_event(view, sel, ev_ptr);
                    if pressed != 0 {
                        mark_window_dirty(nswin);
                    }
                }
            }
            darwin_gui::x11_backend::X11Event::Scroll {
                win_id,
                x,
                y,
                delta_y,
                state,
            } => {
                let Some(nswin) = find_nswin_by_win_id(win_id) else {
                    continue;
                };
                let mods = map_x11_modifiers(state);
                CURRENT_MODIFIER_FLAGS.store(mods, Ordering::Relaxed);
                let frame = window_frame_or_default(nswin);
                let cocoa_y = (frame.size.height - y as f64).max(0.0);
                *LAST_SCREEN_MOUSE.lock().unwrap() = darwin_gui::coregraphics::CGPoint {
                    x: frame.origin.x + x as f64,
                    y: frame.origin.y + cocoa_y,
                };
                let ev_ptr = alloc_ns_event(NsEventObj {
                    isa: &raw const OBJC_CLASS_NSEVENT,
                    event_type: 22,
                    window: nswin as *mut c_void,
                    location_in_window: darwin_gui::coregraphics::CGPoint {
                        x: x as f64,
                        y: cocoa_y,
                    },
                    button_number: 0,
                    click_count: 1,
                    modifier_flags: mods,
                    key_code: 0,
                    chars_cf: empty_cf_string(),
                    delta_y,
                    timestamp: event_timestamp_secs(),
                });
                CURRENT_EVENT.store(ev_ptr as usize, Ordering::Release);
                if let Some(view) = view_for_window(nswin) {
                    dispatch_view_event(view, c"scrollWheel:", ev_ptr);
                    mark_window_dirty(nswin);
                }
            }
            darwin_gui::x11_backend::X11Event::KeyDown {
                win_id,
                keycode,
                keysym,
                chars,
                state,
            } => {
                let Some(nswin) = find_nswin_by_win_id(win_id) else {
                    continue;
                };
                let mods = map_x11_modifiers(state);
                CURRENT_MODIFIER_FLAGS.store(mods, Ordering::Relaxed);
                let (mac_code, text) = map_x11_keycode_and_chars(keycode, keysym, &chars);
                let chars_cf = if text.is_empty() {
                    empty_cf_string()
                } else {
                    cf::create_cf_string_from_str(&text)
                };
                let ev_ptr = alloc_ns_event(NsEventObj {
                    isa: &raw const OBJC_CLASS_NSEVENT,
                    event_type: 10,
                    window: nswin as *mut c_void,
                    location_in_window: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                    button_number: 0,
                    click_count: 1,
                    modifier_flags: mods,
                    key_code: mac_code,
                    chars_cf,
                    delta_y: 0.0,
                    timestamp: event_timestamp_secs(),
                });
                CURRENT_EVENT.store(ev_ptr as usize, Ordering::Release);
                if try_handle_qlab_inspector_key(nswin, keysym, &text) {
                    continue;
                }
                let focused_tf = WINDOW_FIRST_RESPONDER.lock().get(&nswin).copied()
                    .filter(|&v| {
                        NIB_VIEW_META.lock().get(&v)
                            .is_some_and(|md| {
                                matches!(
                                    md.kind,
                                    crate::nib::NibViewKind::TextField
                                        | crate::nib::NibViewKind::TextView
                                )
                            })
                    });
                if let Some(tf_view) = focused_tf {
                    let has_cmd = (mods & (1 << 20)) != 0;
                    if !has_cmd {
                        let (mut edited, mut committed) = (false, false);
                        if keysym == 0xff1b {
                            { let mut m = WINDOW_FIRST_RESPONDER.lock();
                                m.remove(&nswin);
                            }
                            mark_window_dirty(nswin);
                            continue;
                        } else if keysym == 0xff08 {
                            if let Some(m) = NIB_VIEW_META.lock().get_mut(&tf_view) {
                                m.title.pop();
                                edited = true;
                            }
                        } else if keysym == 0xff0d || keysym == 0xff8d {
                            committed = true;
                        } else if !text.is_empty() && !text.chars().any(|ch| ch.is_control()) {
                            if let Some(m) = NIB_VIEW_META.lock().get_mut(&tf_view) {
                                m.title.push_str(&text);
                                edited = true;
                            }
                        }
                        if edited {
                            post_ns_notification("NSControlTextDidChangeNotification", tf_view as *mut c_void);
                            mark_window_dirty(nswin);
                            continue;
                        }
                        if committed {
                            let (act, tgt) = NIB_VIEW_META.lock().get(&tf_view)
                                .map(|m| (m.action, m.target))
                                .unwrap_or((0, 0));
                            dispatch_control_action(act, tgt, tf_view);
                            post_ns_notification("NSControlTextDidEndEditingNotification", tf_view as *mut c_void);
                            mark_window_dirty(nswin);
                            continue;
                        }
                    }
                }
                let responder = {
                    let fr = WINDOW_FIRST_RESPONDER.lock().get(&nswin).copied()
                        .unwrap_or(0);
                    let mut cur = fr;
                    let mut found = None;
                    let kd_sel = sel_register_name(c"keyDown:".as_ptr());
                    for _ in 0..24 {
                        if cur == 0 || !is_valid_ptr(cur) {
                            break;
                        }
                        if resolve_macho_imp(cur as *mut c_void, kd_sel) != 0 {
                            found = Some(cur);
                            break;
                        }
                        cur = VIEW_TO_SUPER.lock().get(&cur).copied()
                            .unwrap_or(0);
                    }
                    found.or_else(|| view_for_window(nswin))
                };
                if keysym == 0xff1b {
                    crate::video_player::panic_or_hard_stop(1.0);
                } else if keysym == 0x20 && active_cue_list_outline().is_some() {
                    trigger_selected_cue_media_playback();
                } else if (keysym == 0x70 || keysym == 0x50) && (mods & (1 << 20)) == 0 && active_cue_list_outline().is_some() {
                    crate::video_player::toggle_pause_all();
                } else if (keysym == 0xffff || keysym == 0xff08) && active_cue_list_outline().is_some() {
                    if let Some((live_tv, _)) = active_cue_list_outline() {
                        let cue_ptr = active_selected_cue_ptr(live_tv);
                        if cue_ptr != 0 {
                            crate::video_player::stop_cue(cue_ptr);
                        }
                        let del_sel = sel_register_name(c"delete:".as_ptr());
                        let recv = resolve_action_target(0, del_sel);
                        let send_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
                            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                        let _ = send_fn(recv, del_sel, live_tv as *mut c_void);
                        let _ = reload_outline_view_rows(live_tv);
                        mark_window_dirty(nswin);
                        continue;
                    }
                }
                if let Some(view) = responder {
                    if {
                        static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                        *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
                    } {
                        eprintln!(
                            "[macrun-gui] keyDown(win_id={win_id}, keycode={keycode}, keysym=0x{keysym:x}, mac=0x{mac_code:x}, text={text:?}, view=0x{view:x})"
                        );
                    }
                    dispatch_view_event(view, c"keyDown:", ev_ptr);
                    mark_window_dirty(nswin);
                }
            }
            darwin_gui::x11_backend::X11Event::KeyUp {
                win_id,
                keycode,
                keysym,
                chars,
                state,
            } => {
                let Some(nswin) = find_nswin_by_win_id(win_id) else {
                    continue;
                };
                let mods = map_x11_modifiers(state);
                CURRENT_MODIFIER_FLAGS.store(mods, Ordering::Relaxed);
                let (mac_code, text) = map_x11_keycode_and_chars(keycode, keysym, &chars);
                let chars_cf = if text.is_empty() {
                    empty_cf_string()
                } else {
                    cf::create_cf_string_from_str(&text)
                };
                let ev_ptr = alloc_ns_event(NsEventObj {
                    isa: &raw const OBJC_CLASS_NSEVENT,
                    event_type: 11,
                    window: nswin as *mut c_void,
                    location_in_window: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                    button_number: 0,
                    click_count: 1,
                    modifier_flags: mods,
                    key_code: mac_code,
                    chars_cf,
                    delta_y: 0.0,
                    timestamp: event_timestamp_secs(),
                });
                CURRENT_EVENT.store(ev_ptr as usize, Ordering::Release);
                let responder = {
                    let fr = WINDOW_FIRST_RESPONDER.lock().get(&nswin).copied()
                        .unwrap_or(0);
                    let mut cur = fr;
                    let mut found = None;
                    let ku_sel = sel_register_name(c"keyUp:".as_ptr());
                    for _ in 0..24 {
                        if cur == 0 || !is_valid_ptr(cur) {
                            break;
                        }
                        if resolve_macho_imp(cur as *mut c_void, ku_sel) != 0 {
                            found = Some(cur);
                            break;
                        }
                        cur = VIEW_TO_SUPER.lock().get(&cur).copied()
                            .unwrap_or(0);
                    }
                    found.or_else(|| view_for_window(nswin))
                };
                if let Some(view) = responder {
                    if {
                        static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                        *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
                    } {
                        eprintln!(
                            "[macrun-gui] keyUp(win_id={win_id}, keycode={keycode}, keysym=0x{keysym:x}, mac=0x{mac_code:x}, text={text:?}, view=0x{view:x})"
                        );
                    }
                    dispatch_view_event(view, c"keyUp:", ev_ptr);
                    mark_window_dirty(nswin);
                }
            }
            darwin_gui::x11_backend::X11Event::FileDrop {
                win_id,
                x,
                y,
                paths,
            } => {
                if let Some(nswin) = find_nswin_by_win_id(win_id) {
                    dispatch_external_file_drop(nswin, x, y, paths);
                }
            }
            darwin_gui::x11_backend::X11Event::CloseRequested { win_id } => {
                if crate::video_player::handle_stage_window_close(win_id) {
                    continue;
                }
                let Some(nswin) = find_nswin_by_win_id(win_id) else {
                    continue;
                };
                let is_modal = MODAL_SESSIONS
                    .lock()
                    .unwrap()
                    .iter()
                    .any(|&(_, w)| w == nswin);
                if is_modal {
                    clear_mouse_down_view_for_window(nswin);
                    MODAL_STOP_CODE.store(-1001, Ordering::Release); // NSModalResponseAbort
                    MODAL_STOPPED.store(true, Ordering::Release);
                    WINDOW_VISIBLE.lock()
                        .insert(nswin, false);
                    darwin_gui::x11_backend::hide_window(win_id);
                    continue;
                }
                let del = WINDOW_DELEGATES.lock().get(&nswin).copied();
                let should_close = if let Some(d) = del {
                    let sel = sel_register_name(c"windowShouldClose:".as_ptr());
                    let imp = resolve_macho_imp(d as *mut c_void, sel);
                    if imp != 0 {
                        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> u8 =
                            unsafe { core::mem::transmute(imp) };
                        f(d as *mut c_void, sel, nswin as *mut c_void) != 0
                    } else {
                        true
                    }
                } else {
                    true
                };
                if should_close {
                    clear_mouse_down_view_for_window(nswin);
                    post_ns_notification("NSWindowWillCloseNotification", nswin as *mut c_void);
                    invoke_window_delegate_sel(nswin, c"windowWillClose:");
                    WINDOW_VISIBLE.lock()
                        .insert(nswin, false);
                    sync_primary_menubar_on_hide(nswin);
                    let owned_by_ctrl = WINDOW_TO_CTRL.with(|m| m.contains_key(&nswin));
                    if owned_by_ctrl {
                        darwin_gui::x11_backend::hide_window(win_id);
                    } else {
                        Some(WINDOW_IDS.with_mut(|m| m.remove(&nswin)));
                        menubar::unmark_window_menubar(win_id);
                        darwin_gui::x11_backend::destroy_window(win_id);
                    }
                    restore_key_window_after_hide(nswin);
                    let any_visible = WINDOW_VISIBLE.with(|m| m.values().any(|&v| v));
                    let any_modal = !MODAL_SESSIONS.lock().unwrap().is_empty();
                    if !any_visible && !any_modal {
                        std::process::exit(0);
                    }
                }
            }
        }
    }
    count
}
