mod drag;
mod hit_test;
pub(super) mod x11;

pub(in crate::objc) use drag::*;
pub(in crate::objc) use hit_test::*;
pub(in crate::objc) use x11::*;

use crate::objc::*;

pub(in crate::objc) fn dispatch_control_action(action: usize, target: usize, sender: usize) {
    if action == 0 {
        return;
    }
    let send_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    send_fn(
        nsapp_ptr(),
        sel_register_name(c"sendAction:to:from:".as_ptr()),
        action as *mut c_void,
        target as *mut c_void,
        sender as *mut c_void,
    );
}

pub(in crate::objc) fn notify_table_selection_changed(table_ptr: usize, is_outline: bool) {
    let del = WINDOW_DELEGATES.lock().get(&table_ptr).copied()
        .or_else(|| {
            TABLE_DATASOURCES.lock().get(&table_ptr).copied()
        })
        .unwrap_or(0);
    let notif_name = if is_outline {
        "NSOutlineViewSelectionDidChangeNotification"
    } else {
        "NSTableViewSelectionDidChangeNotification"
    };
    let sel_cstr = if is_outline {
        c"outlineViewSelectionDidChange:"
    } else {
        c"tableViewSelectionDidChange:"
    };
    let mut candidates = Vec::new();
    if del != 0 {
        candidates.push(del);
    }
    if let Some(win) = VIEW_TO_WINDOW.lock().get(&table_ptr).copied() {
        if let Some(wdel) = WINDOW_DELEGATES.lock().get(&win).copied() {
            if wdel != 0 && !candidates.contains(&wdel) {
                candidates.push(wdel);
            }
        }
    }
    let sels = if is_outline {
        [sel_cstr, c"tableViewSelectionDidChange:"]
    } else {
        [sel_cstr, c"outlineViewSelectionDidChange:"]
    };
    'outer: for cand in candidates {
        for cand_sel in sels {
            let sel = sel_register_name(cand_sel.as_ptr());
            let imp = resolve_macho_imp(cand as *mut c_void, sel);
            if imp != 0 {
                let notif = NsNotificationObj {
                    isa: &raw const OBJC_CLASS_NSNOTIFICATION,
                    name: cf::create_cf_string_from_str(notif_name),
                    object: table_ptr as *mut c_void,
                    user_info: core::ptr::null_mut(),
                };
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                    unsafe { core::mem::transmute(imp) };
                f(cand as *mut c_void, sel, (&raw const notif) as *mut c_void);
                break 'outer;
            }
        }
    }
    post_ns_notification(notif_name, table_ptr as *mut c_void);
}

pub(in crate::objc) fn find_nswin_by_win_id(win_id: u64) -> Option<usize> {
    WINDOW_IDS.lock().iter().find_map(|(&ns, &id)| if id == win_id { Some(ns) } else { None })
}

pub(in crate::objc) fn view_for_window(nswin: usize) -> Option<usize> {
    WINDOW_VIEWS.lock().get(&nswin).copied()
}

pub(in crate::objc) fn win_id_for_window(nswin: usize) -> Option<u64> {
    WINDOW_IDS.lock().get(&nswin).copied()
}

/// View that received the last `mouseDown:` (AppKit routes drags/up to the same view).
pub(in crate::objc) static MOUSE_DOWN_VIEW: AtomicUsize = AtomicUsize::new(0);

pub(in crate::objc) fn clear_mouse_down_view_if(view: usize) {
    if view != 0 {
        let _ = MOUSE_DOWN_VIEW.compare_exchange(view, 0, Ordering::AcqRel, Ordering::Acquire);
    }
}

pub(in crate::objc) fn clear_mouse_down_view_for_window(nswin: usize) {
    if nswin == 0 {
        return;
    }
    let down = MOUSE_DOWN_VIEW.load(Ordering::Acquire);
    if down == 0 {
        return;
    }
    let belongs = down == nswin
        || VIEW_TO_WINDOW.lock().get(&down).copied() == Some(nswin)
        || view_for_window(nswin) == Some(down);
    if belongs {
        let _ = MOUSE_DOWN_VIEW.compare_exchange(down, 0, Ordering::AcqRel, Ordering::Acquire);
    }
}

pub(in crate::objc) fn is_live_mouse_view(view: usize) -> bool {
    if view == 0 || !is_valid_ptr(view) {
        return false;
    }
    let Some(win) = VIEW_TO_WINDOW.lock().get(&view).copied() else {
        return false;
    };
    WINDOW_VISIBLE.lock().get(&win).copied() == Some(true)
        && VIEW_HIDDEN.lock().get(&view).copied() != Some(true)
}

pub(in crate::objc) fn live_mouse_down_view() -> Option<usize> {
    let down = MOUSE_DOWN_VIEW.load(Ordering::Acquire);
    if down == 0 {
        return None;
    }
    if is_live_mouse_view(down) {
        Some(down)
    } else {
        let _ = MOUSE_DOWN_VIEW.compare_exchange(down, 0, Ordering::AcqRel, Ordering::Acquire);
        None
    }
}

#[allow(dead_code)]
pub(in crate::objc) fn take_live_mouse_down_view() -> Option<usize> {
    let down = MOUSE_DOWN_VIEW.swap(0, Ordering::AcqRel);
    is_live_mouse_view(down).then_some(down)
}

/// AppKit-style `hitTest:`: topmost live control under the point whose guest class
/// implements `sel` (e.g. QLab's `CueBarIcon -mouseDown:`/`-mouseUp:`).
pub(in crate::objc) fn hit_test_guest_view(nswin: usize, x: f64, cocoa_y: f64, sel_cstr: &CStr) -> Option<usize> {
    let frame = window_frame_or_default(nswin);
    let w = (frame.size.width.round() as usize).clamp(100, 4096) as f64;
    let h = (frame.size.height.round() as usize).clamp(60, 4096) as f64;
    let controls = collect_live_controls_for_window(nswin, w, h);
    let sel = sel_register_name(sel_cstr.as_ptr());
    controls
        .iter()
        .rev()
        .filter(|c| c.view != 0 && x >= c.x && x <= c.x + c.w && cocoa_y >= c.y && cocoa_y <= c.y + c.h)
        .find(|c| {
            let cls = unsafe { *(c.view as *const *const MachOObjcClass) };
            lookup_imp_from_class(cls, sel_str(sel)) != 0
        })
        .map(|c| c.view)
}

pub(in crate::objc) fn dispatch_view_event(view: usize, sel_cstr: &CStr, ev_ptr: *mut c_void) {
    let sel = sel_register_name(sel_cstr.as_ptr());
    let imp = resolve_macho_imp(view as *mut c_void, sel);
    if imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
            unsafe { core::mem::transmute(imp) };
        f(view as *mut c_void, sel, ev_ptr);
    }
}

pub(in crate::objc) fn window_frame_or_default(nswin: usize) -> darwin_gui::coregraphics::CGRect {
    WINDOW_FRAMES.lock().get(&nswin).copied()
        .unwrap_or(darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
            size: darwin_gui::coregraphics::CGSize {
                width: 1280.0,
                height: 800.0,
            },
        })
}

#[inline]
pub(in crate::objc) fn is_ns_menu(obj: *mut c_void) -> bool {
    let addr = obj as usize;
    menubar::is_menu(addr)
        || (!obj.is_null()
            && !is_objc_class(obj)
            && objc_opt_is_kind_of_class(obj, (&raw const OBJC_CLASS_NSMENU) as *const c_void) != 0)
}

#[inline]
pub(in crate::objc) fn is_ns_menu_item(obj: *mut c_void) -> bool {
    let addr = obj as usize;
    menubar::is_menu_item(addr)
        || (!obj.is_null()
            && !is_objc_class(obj)
            && objc_opt_is_kind_of_class(obj, (&raw const OBJC_CLASS_NSMENUITEM) as *const c_void)
                != 0)
}

#[inline]
pub(in crate::objc) fn window_style_mask(nswin: usize) -> usize {
    WINDOW_STYLE_MASKS.lock().get(&nswin).copied()
        .unwrap_or(0xf)
}

#[inline]
pub(in crate::objc) fn window_is_popup(nswin: usize) -> bool {
    (window_style_mask(nswin) & menubar::NS_WINDOW_STYLE_MASK_TITLED) == 0
}

pub(in crate::objc) fn window_can_become_key(nswin: usize) -> bool {
    if nswin == 0 {
        return false;
    }
    let mask = window_style_mask(nswin);
    if (mask & menubar::NS_WINDOW_STYLE_MASK_NONACTIVATING_PANEL) != 0
        || (mask & menubar::NS_WINDOW_STYLE_MASK_TITLED) == 0
    {
        return false;
    }
    let sel = sel_register_name(c"canBecomeKeyWindow".as_ptr());
    let imp = resolve_macho_imp(nswin as *mut c_void, sel);
    if imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char) -> u8 =
            unsafe { core::mem::transmute(imp) };
        return f(nswin as *mut c_void, sel) != 0;
    }
    true
}

#[inline]
pub(in crate::objc) fn cocoa_rect_to_x11_pos(r: darwin_gui::coregraphics::CGRect, top_inset: u32) -> (i32, i32) {
    let (_sw, sh) = darwin_gui::x11_backend::screen_dimensions();
    let x = r.origin.x.round() as i32;
    let content_y = (sh - (r.origin.y + r.size.height)).round() as i32;
    (x, content_y - top_inset as i32)
}

pub(in crate::objc) fn sync_window_origin_from_x11(nswin: usize) {
    let Some(wid) = win_id_for_window(nswin) else {
        return;
    };
    let Some((rx, ry)) = darwin_gui::x11_backend::get_window_root_pos(wid) else {
        return;
    };
    let inset = darwin_gui::x11_backend::window_top_inset(wid);
    let (_sw, sh) = darwin_gui::x11_backend::screen_dimensions();
    let mut guard = WINDOW_FRAMES.lock();
    let map = &mut *guard;
    if let Some(frame) = map.get_mut(&nswin) {
        frame.origin.x = rx as f64;
        frame.origin.y = sh - (ry as f64 + inset as f64 + frame.size.height);
    }
}

pub(in crate::objc) fn invoke_window_delegate_sel(nswin: usize, sel_cstr: &CStr) {
    let del = WINDOW_DELEGATES.lock().get(&nswin).copied();
    if let Some(d) = del {
        let sel = sel_register_name(sel_cstr.as_ptr());
        let imp = resolve_macho_imp(d as *mut c_void, sel);
        if imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                unsafe { core::mem::transmute(imp) };
            f(d as *mut c_void, sel, nswin as *mut c_void);
        }
    }
}

pub(in crate::objc) fn attach_transient_parent_if_dialog(nswin: usize) {
    if nswin == 0 || window_is_popup(nswin) {
        return;
    }
    let Some(wid) = win_id_for_window(nswin) else {
        return;
    };
    if menubar::has_menubar(wid) {
        return;
    }
    let parent = KEY_WINDOW.load(Ordering::Acquire);
    if parent == 0 || parent == nswin {
        return;
    }
    let Some(parent_wid) = win_id_for_window(parent) else {
        return;
    };
    let is_modal = MODAL_SESSIONS
        .lock()
        .unwrap()
        .iter()
        .any(|&(_, w)| w == nswin);
    let is_panel = objc_opt_is_kind_of_class(
        nswin as *const c_void,
        (&raw const OBJC_CLASS_NSPANEL) as *const c_void,
    ) != 0;
    if is_modal || is_panel || !menubar::has_menubar(wid) {
        darwin_gui::x11_backend::set_transient_for(wid, parent_wid);
    }
}

pub(in crate::objc) fn app_delegate() -> usize {
    WINDOW_DELEGATES.with(|m| {
            m.get(&(nsapp_ptr() as usize))
                .or_else(|| m.get(&((&raw const NSAPP_SINGLETON) as usize)))
                .copied()
        })
        .unwrap_or(0)
}

pub(in crate::objc) fn restore_key_window_after_hide(closed_win: usize) {
    if KEY_WINDOW.load(Ordering::Acquire) != closed_win {
        return;
    }
    let next_win = WINDOW_VISIBLE.with(|m| {
            m.iter()
                .filter(|&(&w, &vis)| vis && w != closed_win && window_can_become_key(w))
                .map(|(&w, _)| w)
                .next()
        })
        .unwrap_or(0);
    set_key_window(next_win);
}

/// Resolve an Objective-C menu/control target using AppKit's responder chain when `target == 0`.
pub fn resolve_action_target(target: usize, action: *const c_char) -> *mut c_void {
    if target != 0 {
        return target as *mut c_void;
    }
    if action.is_null() {
        return nsapp_ptr();
    }
    let key_win = KEY_WINDOW.load(Ordering::Acquire);
    let mut candidates: Vec<usize> = Vec::with_capacity(24);
    let mut push_uniq = |obj: usize| {
        if obj != 0 && is_valid_ptr(obj) && !candidates.contains(&obj) {
            candidates.push(obj);
        }
    };

    // 1. Key window's first responder and its superview chain (real AppKit responder chain)
    if key_win != 0 {
        let fr = WINDOW_FIRST_RESPONDER.lock().get(&key_win).copied()
            .unwrap_or(0);
        let mut cur = fr;
        for _ in 0..24 {
            if cur == 0 || !is_valid_ptr(cur) {
                break;
            }
            push_uniq(cur);
            if let Some(ds) = TABLE_DATASOURCES.lock().get(&cur).copied()
            {
                push_uniq(ds);
            }
            if let Some(del) = WINDOW_DELEGATES.lock().get(&cur).copied()
            {
                push_uniq(del);
            }
            cur = VIEW_TO_SUPER.lock().get(&cur).copied()
                .unwrap_or(0);
        }
        // Fallback to active CueListOutlineView belonging to the key window
        if let Some((live_tv, _)) = active_cue_list_outline() {
            let tv_win = VIEW_TO_WINDOW.lock().get(&live_tv).copied()
                .unwrap_or(0);
            if tv_win == 0 || tv_win == key_win {
                push_uniq(live_tv);
                if let Some(ds) = TABLE_DATASOURCES.lock().get(&live_tv).copied()
                {
                    push_uniq(ds);
                }
                if let Some(del) = WINDOW_DELEGATES.lock().get(&live_tv).copied()
                {
                    push_uniq(del);
                }
            }
        }
    }

    // 2. Key window, its windowController, delegate, and NSDocument
    push_uniq(key_win);
    let win_ctrl = if key_win != 0 {
        WINDOW_TO_CTRL.lock().get(&key_win).copied()
            .unwrap_or(0)
    } else {
        0
    };
    push_uniq(win_ctrl);
    let win_del = if key_win != 0 {
        WINDOW_DELEGATES.lock().get(&key_win).copied()
            .unwrap_or(0)
    } else {
        0
    };
    push_uniq(win_del);
    if win_ctrl != 0 {
        if let Some(doc) = WINDOW_CTRL_DOCS.lock().get(&win_ctrl).copied()
        {
            push_uniq(doc);
        }
    }
    if let Some(&doc) = OPEN_DOCUMENTS.lock().unwrap().first() {
        push_uniq(doc);
    }

    // 3. Application delegate and NSApplication
    let app_del = app_delegate();
    let app_ptr = nsapp_ptr() as usize;
    push_uniq(app_del);
    push_uniq(app_ptr);

    for &obj in &candidates {
        if resolve_macho_imp(obj as *mut c_void, action) != 0 {
            return obj as *mut c_void;
        }
    }
    for &obj in &candidates {
        if objc_opt_responds_to_selector(obj as *const c_void, action as *const c_void) != 0 {
            return obj as *mut c_void;
        }
    }
    app_ptr as *mut c_void
}

pub(in crate::objc) fn validate_nsapp_menu_item(item_ptr: usize) -> bool {
    let act = menubar::item_action(item_ptr);
    if act != 0 && sel_str(act as *const c_char) == "unhideAllApplications:" {
        // No windows are hidden individually in macrun; match macOS where "Show All" is disabled.
        return false;
    }
    act != 0 || menubar::item_submenu(item_ptr) != 0
}

pub(in crate::objc) fn validate_menu_items(menu_ptr: usize) {
    if !menubar::menu_autoenables_items(menu_ptr) {
        return;
    }
    let validate_sel = sel_register_name(c"validateMenuItem:".as_ptr());
    let app_del = app_delegate();
    let app_ptr = nsapp_ptr() as usize;
    let items = menubar::menu_items(menu_ptr);

    for item_ptr in items {
        if item_ptr == 0 || menubar::item_is_separator(item_ptr) || menubar::item_hidden(item_ptr) {
            continue;
        }
        let action = menubar::item_action(item_ptr);
        let target = menubar::item_target(item_ptr);
        let submenu = menubar::item_submenu(item_ptr);
        let act_name = if action != 0 {
            sel_str(action as *const c_char)
        } else {
            ""
        };

        if submenu != 0 && (action == 0 || act_name == "submenuAction:") {
            let validator = if target != 0 { target } else { app_del };
            let imp = if validator != 0 {
                resolve_macho_imp(validator as *mut c_void, validate_sel)
            } else {
                0
            };
            if imp != 0 {
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> u8 =
                    unsafe { core::mem::transmute(imp) };
                let ok = f(validator as *mut c_void, validate_sel, item_ptr as *mut c_void) != 0;
                menubar::set_item_enabled(item_ptr, ok);
            } else {
                menubar::set_item_enabled(item_ptr, true);
            }
            continue;
        }

        if action != 0 {
            let validator = resolve_action_target(target, action as *const c_char) as usize;
            let imp = resolve_macho_imp(validator as *mut c_void, validate_sel);
            if imp != 0 {
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> u8 =
                    unsafe { core::mem::transmute(imp) };
                let ok = f(validator as *mut c_void, validate_sel, item_ptr as *mut c_void) != 0;
                menubar::set_item_enabled(item_ptr, ok);
            } else if validator == app_ptr {
                menubar::set_item_enabled(item_ptr, validate_nsapp_menu_item(item_ptr));
            } else if resolve_macho_imp(validator as *mut c_void, action as *const c_char) != 0 {
                menubar::set_item_enabled(item_ptr, true);
            }
        }
    }
}

thread_local! {
    static ACTIVE_MENU_UPDATES: std::cell::RefCell<std::collections::HashSet<usize>> =
        std::cell::RefCell::new(std::collections::HashSet::new());
}

struct MenuUpdateGuard(usize);

impl Drop for MenuUpdateGuard {
    fn drop(&mut self) {
        ACTIVE_MENU_UPDATES.with(|s| {
            s.borrow_mut().remove(&self.0);
        });
    }
}

fn notify_menu_update_impl(menu_ptr: usize, include_will_open: bool) -> bool {
    let entered = ACTIVE_MENU_UPDATES.with(|s| s.borrow_mut().insert(menu_ptr));
    if !entered {
        return false;
    }
    let _guard = MenuUpdateGuard(menu_ptr);

    let del = menubar::menu_delegate(menu_ptr);
    if del != 0 {
        let sels: &[&std::ffi::CStr] = if include_will_open {
            &[c"menuNeedsUpdate:", c"menuWillOpen:"]
        } else {
            &[c"menuNeedsUpdate:"]
        };
        for sel_name in sels {
            let sel = sel_register_name(sel_name.as_ptr());
            let imp = resolve_macho_imp(del as *mut c_void, sel);
            if imp != 0 {
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                    unsafe { core::mem::transmute(imp) };
                f(del as *mut c_void, sel, menu_ptr as *mut c_void);
            }
        }
        let update_sel = sel_register_name(c"menu:updateItem:atIndex:shouldCancel:".as_ptr());
        let update_imp = resolve_macho_imp(del as *mut c_void, update_sel);
        if update_imp != 0 {
            let items = menubar::menu_items(menu_ptr);
            let f: extern "C" fn(
                *mut c_void,
                *const c_char,
                *mut c_void,
                *mut c_void,
                usize,
                u8,
            ) -> u8 = unsafe { core::mem::transmute(update_imp) };
            for (idx, item_ptr) in items.into_iter().enumerate() {
                if f(
                    del as *mut c_void,
                    update_sel,
                    menu_ptr as *mut c_void,
                    item_ptr as *mut c_void,
                    idx,
                    0,
                ) == 0
                {
                    break;
                }
            }
        }
    }
    validate_menu_items(menu_ptr);
    true
}

pub(in crate::objc) fn notify_menu_needs_update(menu_ptr: usize) {
    let _ = notify_menu_update_impl(menu_ptr, false);
}

pub(in crate::objc) fn notify_menu_will_open(menu_ptr: usize) {
    if !notify_menu_update_impl(menu_ptr, true) {
        return;
    }
    if {
        static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
    } {
        let mtitle = menubar::menu_title(menu_ptr);
        let items: Vec<String> = menubar::menu_items(menu_ptr)
            .into_iter()
            .map(|p| {
                if menubar::item_is_separator(p) {
                    "---".to_string()
                } else {
                    let act = menubar::item_action(p);
                    let act_s = if act != 0 {
                        sel_str(act as *const c_char)
                    } else {
                        "-"
                    };
                    format!(
                        "{:?}(en={},hid={},act={},sub=0x{:x})",
                        menubar::item_title(p),
                        menubar::item_enabled(p),
                        menubar::item_hidden(p),
                        act_s,
                        menubar::item_submenu(p)
                    )
                }
            })
            .collect();
        eprintln!("[macrun-gui] open menu {mtitle:?} (0x{menu_ptr:x}): {items:?}");
    }
}

pub(in crate::objc) fn notify_menu_did_close(menu_ptr: usize) {
    let del = menubar::menu_delegate(menu_ptr);
    if del == 0 {
        return;
    }
    let sel = sel_register_name(c"menuDidClose:".as_ptr());
    let imp = resolve_macho_imp(del as *mut c_void, sel);
    if imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
            unsafe { core::mem::transmute(imp) };
        f(del as *mut c_void, sel, menu_ptr as *mut c_void);
    }
}

pub(in crate::objc) fn invoke_menu_action(item_ptr: usize, target: usize, action: usize) {
    let mut eff_action = action;
    let mut eff_target = target;
    if item_ptr != 0 {
        let pmenu = menubar::item_parent_menu(item_ptr);
        if pmenu != 0 {
            let pop_view = VIEW_MENUS.lock().iter().find(|(_, mp)| **mp == pmenu).map(|(v, _)| *v);
            if let Some(pv) = pop_view {
                if eff_action == 0 {
                    if let Some(meta) = NIB_VIEW_META.lock().get(&pv) {
                        if meta.action != 0 {
                            eff_action = meta.action;
                            if eff_target == 0 {
                                eff_target = meta.target;
                            }
                        }
                    }
                }
                if eff_action == 0 {
                    let idx = menubar::menu_index_of_item(pmenu, item_ptr);
                    if idx >= 0 {
                        POPUP_SELECTED.lock()
                            .insert(pv, idx as usize);
                    }
                    let t = menubar::item_title(item_ptr);
                    if !t.is_empty() {
                        if let Some(meta) = NIB_VIEW_META.lock().get_mut(&pv) {
                            meta.title = t;
                        }
                    }
                    let kw = KEY_WINDOW.load(Ordering::Acquire);
                    if kw != 0 {
                        mark_window_dirty(kw);
                    }
                }
            }
        }
    }
    if eff_action == 0 {
        return;
    }
    let send_act_sel = sel_register_name(c"sendAction:to:from:".as_ptr());
    let f: extern "C" fn(*mut c_void, *const c_char, *const c_char, *mut c_void, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let _ = f(
        nsapp_ptr(),
        send_act_sel,
        eff_action as *const c_char,
        eff_target as *mut c_void,
        item_ptr as *mut c_void,
    );
    let kw = KEY_WINDOW.load(Ordering::Acquire);
    if kw != 0 {
        mark_window_dirty(kw);
    }
}

pub(in crate::objc) fn attach_menubar_to_eligible_windows() {
    if menubar::main_menu() == 0 {
        return;
    }
    if {
        static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
    } {
        let titles: Vec<String> = menubar::compute_top_bar_items()
            .into_iter()
            .map(|s| s.title)
            .collect();
        eprintln!("[macrun-gui] menubar slots: {titles:?}");
    }
    let win_list: Vec<(usize, u64)> = {
        let guard = WINDOW_IDS.lock();
        Some(guard.iter().map(|(&k, &v)| (k, v)).collect())
            .unwrap_or_default()
    };
    let visible_set: HashSet<usize> = Some(WINDOW_VISIBLE.with(|m| m.iter().filter(|(_, v)| **v).map(|(&k, _)| k).collect()))
        .unwrap_or_default();
    for (nswin, wid) in win_list {
        if !visible_set.contains(&nswin) {
            continue;
        }
        if is_primary_menubar_window(nswin) {
            if !menubar::has_menubar(wid) {
                menubar::mark_window_has_menubar(wid);
                darwin_gui::x11_backend::set_window_top_inset(wid, menubar::MENU_BAR_HEIGHT);
                mark_window_dirty(nswin);
            }
            if let Some((w, _)) = darwin_gui::x11_backend::window_content_size(wid) {
                menubar::draw_menubar_for_window(wid, w);
            }
        }
    }
}

pub(in crate::objc) fn is_secondary_controller_class(obj: usize) -> bool {
    if obj == 0 || !is_valid_ptr(obj) {
        return false;
    }
    let cptr = object_get_class_name(obj as *const *const ObjcClass);
    if cptr.is_null() {
        return false;
    }
    let cls = unsafe { CStr::from_ptr(cptr) }.to_string_lossy();
    cls.contains("Settings")
        || cls.contains("Prefs")
        || cls.contains("Preferences")
        || cls.contains("Inspector")
        || cls.contains("Warnings")
        || cls.contains("Audition")
        || cls.contains("Status")
        || cls.contains("Editor")
        || cls.contains("Patch")
}

pub(in crate::objc) fn is_primary_menubar_window(nswin: usize) -> bool {
    let mask = window_style_mask(nswin);
    let is_panel =
        objc_opt_is_kind_of_class(nswin as *const c_void, (&raw const OBJC_CLASS_NSPANEL) as *const c_void)
            != 0;
    if !menubar::window_eligible_for_menubar(mask, is_panel) {
        return false;
    }
    // Exclude utility/HUD windows (NSWindowStyleMaskUtilityWindow=1<<4, HUD=1<<13)
    if (mask & ((1 << 4) | (1 << 13))) != 0 {
        return false;
    }
    // Exclude secondary windows by delegate or NSWindowController class name
    let del = WINDOW_DELEGATES.lock().get(&nswin).copied()
        .unwrap_or(0);
    let ctrl = WINDOW_TO_CTRL.lock().get(&nswin).copied()
        .unwrap_or(0);
    if is_secondary_controller_class(del) || is_secondary_controller_class(ctrl) {
        return false;
    }
    // If another visible window already owns the menubar, only allow a new primary workspace
    // window (one containing a CueListOutlineView) to also get the menubar; secondary dialogs
    // like Settings/Preferences stay menubar-free (top_inset = 0).
    let other_visible_has_menubar = {
        let vis = WINDOW_VISIBLE.lock();
        let ids = WINDOW_IDS.lock();
        vis.iter().any(|(w, v)| {
            *v && *w != nswin && ids.get(w).is_some_and(|&id| menubar::has_menubar(id))
        })
    };
    if other_visible_has_menubar {
        let has_workspace_cuelist = NIB_WINDOW_CONTROLS.lock().get(&nswin)
            .is_some_and(|v| v.iter().any(|c| c.class_name == "CueListOutlineView"));
        if !has_workspace_cuelist {
            return false;
        }
    }
    true
}

pub(in crate::objc) fn sync_primary_menubar_on_show(nswin: usize) {
    if menubar::main_menu() == 0 {
        return;
    }
    let Some(wid) = win_id_for_window(nswin) else {
        return;
    };
    if !is_primary_menubar_window(nswin) {
        if menubar::has_menubar(wid) {
            menubar::unmark_window_menubar(wid);
            darwin_gui::x11_backend::set_window_top_inset(wid, 0);
        }
        return;
    }
    if !menubar::has_menubar(wid) {
        menubar::mark_window_has_menubar(wid);
        darwin_gui::x11_backend::set_window_top_inset(wid, menubar::MENU_BAR_HEIGHT);
    }
    if let Some((w, _)) = darwin_gui::x11_backend::window_content_size(wid) {
        menubar::draw_menubar_for_window(wid, w);
    }
}

pub(in crate::objc) fn sync_primary_menubar_on_hide(nswin: usize) {
    if let Some(wid) = win_id_for_window(nswin) {
        if menubar::has_menubar(wid) {
            menubar::unmark_window_menubar(wid);
            darwin_gui::x11_backend::set_window_top_inset(wid, 0);
            attach_menubar_to_eligible_windows();
        }
    }
}
