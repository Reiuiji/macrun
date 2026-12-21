use crate::objc::*;
use super::MsgArgs;

#[inline]
fn window_is_transparent(win: usize) -> bool {
    WINDOW_ALPHA.lock().get(&win).is_some_and(|&a| a <= 0.001)
}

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
        "initWithTitle:" => {
            let t = cf::read_cf_string(a1).unwrap_or_default();
            if is_ns_menu(self_obj) {
                menubar::register_menu(self_obj as usize, &t);
            } else if is_ns_menu_item(self_obj) {
                menubar::init_menu_item(self_obj as usize, &t, 0, "");
            }
            self_obj
        }
        "initWithTitle:action:keyEquivalent:" => {
            let t = cf::read_cf_string(a1).unwrap_or_default();
            let k = cf::read_cf_string(a3 as *const c_void).unwrap_or_default();
            menubar::init_menu_item(self_obj as usize, &t, a2, &k);
            self_obj
        }
        "separatorItem" => {
            let cls = if !self_obj.is_null() {
                self_obj
            } else {
                (&raw const OBJC_CLASS_NSMENUITEM) as *mut c_void
            };
            let item = objc_alloc(cls);
            if !item.is_null() {
                menubar::register_menu_item(item as usize, true);
            }
            item
        }
        "popUpContextMenu:withEvent:forView:" | "popUpContextMenu:withEvent:forView:withFont:" => {
            let menu_ptr = a1 as usize;
            let ev_ptr = a2 as *const NsEventObj;
            let view_ptr = a3 as usize;
            let nswin = if !ev_ptr.is_null() {
                unsafe { (*ev_ptr).window as usize }
            } else {
                0
            };
            let nswin = if nswin != 0 {
                nswin
            } else {
                VIEW_TO_WINDOW.lock().get(&view_ptr).copied()
                    .unwrap_or_else(|| KEY_WINDOW.load(Ordering::Acquire))
            };
            if menu_ptr != 0 && nswin != 0 {
                if let Some(wid) = win_id_for_window(nswin) {
                    let frame = window_frame_or_default(nswin);
                    let (wx, wy) = if !ev_ptr.is_null() {
                        let loc = unsafe { (*ev_ptr).location_in_window };
                        (loc.x.round() as i32, (frame.size.height - loc.y).round() as i32)
                    } else {
                        (120, 180)
                    };
                    menubar::open_context_menu(
                        nswin,
                        wid,
                        menu_ptr,
                        wx,
                        wy,
                        notify_menu_will_open,
                        notify_menu_did_close,
                    );
                }
            }
            core::ptr::null_mut()
        }
        "popUpMenuPositioningItem:atLocation:inView:" => {
            let menu_ptr = self_obj as usize;
            let view_ptr = a2 as usize;
            let nswin = VIEW_TO_WINDOW.lock().get(&view_ptr).copied()
                .unwrap_or_else(|| KEY_WINDOW.load(Ordering::Acquire));
            if menu_ptr != 0 && nswin != 0 {
                if let Some(wid) = win_id_for_window(nswin) {
                    let frame = window_frame_or_default(nswin);
                    let screen_pt = *LAST_SCREEN_MOUSE.lock().unwrap();
                    let wx = (screen_pt.x - frame.origin.x).round() as i32;
                    let wy = (frame.size.height - (screen_pt.y - frame.origin.y)).round() as i32;
                    menubar::open_context_menu(
                        nswin,
                        wid,
                        menu_ptr,
                        wx.max(0),
                        wy.max(0),
                        notify_menu_will_open,
                        notify_menu_did_close,
                    );
                }
            }
            1usize as *mut c_void
        }
        "isSeparatorItem" => (if menubar::item_is_separator(self_obj as usize) {
            1usize
        } else {
            0usize
        }) as *mut c_void,
        "addItem:" => {
            if std::env::var_os("MACRUN_TRACE_MENUS").is_some()
                || std::env::var_os("MACRUN_TRACE_OUTLINE").is_some()
            {
                let mt = menubar::menu_title(self_obj as usize);
                if mt == "Cues" {
                    eprintln!("[macrun-menus] addItem on Cues(0x{:x}): item={:?}", self_obj as usize, menubar::item_title(a1 as usize));
                }
            }
            menubar::menu_insert_item(self_obj as usize, a1 as usize, None);
            if menubar::main_menu() == self_obj as usize {
                attach_menubar_to_eligible_windows();
            }
            core::ptr::null_mut()
        }
        "addItemWithTitle:action:keyEquivalent:" => {
            let item = objc_alloc((&raw const OBJC_CLASS_NSMENUITEM) as *mut c_void);
            if !item.is_null() {
                let t = cf::read_cf_string(a1).unwrap_or_default();
                let k = cf::read_cf_string(a3 as *const c_void).unwrap_or_default();
                if std::env::var_os("MACRUN_TRACE_MENUS").is_some() {
                    let mt = menubar::menu_title(self_obj as usize);
                    if mt == "Cues" || t == "Group" || t == "Audio" {
                        eprintln!("[macrun-menus] addItemWithTitle on {mt:?}(0x{:x}): title={t:?} key={k:?}", self_obj as usize);
                    }
                }
                menubar::init_menu_item(item as usize, &t, a2, &k);
                menubar::menu_insert_item(self_obj as usize, item as usize, None);
                if menubar::main_menu() == self_obj as usize {
                    attach_menubar_to_eligible_windows();
                }
            }
            item
        }
        "insertItem:atIndex:" => {
            menubar::menu_insert_item(self_obj as usize, a1 as usize, Some(a2));
            if menubar::main_menu() == self_obj as usize {
                attach_menubar_to_eligible_windows();
            }
            core::ptr::null_mut()
        }
        "insertItemWithTitle:action:keyEquivalent:atIndex:" => {
            let item = objc_alloc((&raw const OBJC_CLASS_NSMENUITEM) as *mut c_void);
            if !item.is_null() {
                let t = cf::read_cf_string(a1).unwrap_or_default();
                let k = cf::read_cf_string(a3 as *const c_void).unwrap_or_default();
                menubar::init_menu_item(item as usize, &t, a2, &k);
                menubar::menu_insert_item(self_obj as usize, item as usize, Some(a4));
                if menubar::main_menu() == self_obj as usize {
                    attach_menubar_to_eligible_windows();
                }
            }
            item
        }
        "removeItem:" => {
            let m = if is_ns_menu(self_obj) { self_obj as usize } else { VIEW_MENUS.lock().get(&(self_obj as usize)).copied().unwrap_or(self_obj as usize) };
            menubar::menu_remove_item(m, a1 as usize);
            core::ptr::null_mut()
        }
        "removeItemAtIndex:" => {
            let m = if is_ns_menu(self_obj) { self_obj as usize } else { VIEW_MENUS.lock().get(&(self_obj as usize)).copied().unwrap_or(self_obj as usize) };
            menubar::menu_remove_item_at_index(m, a1 as usize);
            core::ptr::null_mut()
        }
        "removeAllItems" => {
            { let mut m = POPUP_ITEMS.lock();
                m.remove(&(self_obj as usize));
            }
            { let mut m = POPUP_SELECTED.lock();
                m.remove(&(self_obj as usize));
            }
            let m = if is_ns_menu(self_obj) {
                self_obj as usize
            } else {
                VIEW_MENUS.lock().get(&(self_obj as usize)).copied()
                    .unwrap_or(self_obj as usize)
            };
            if std::env::var_os("MACRUN_TRACE_MENUS").is_some()
                || std::env::var_os("MACRUN_TRACE_OUTLINE").is_some()
            {
                let mt = menubar::menu_title(m);
                if mt == "Cues" {
                    eprintln!("[macrun-menus] removeAllItems on Cues(0x{:x})", m);
                }
            }
            menubar::menu_remove_all_items(m);
            core::ptr::null_mut()
        }
        "itemArray" => {
            let m = if is_ns_menu(self_obj) { self_obj as usize } else { VIEW_MENUS.lock().get(&(self_obj as usize)).copied().unwrap_or(self_obj as usize) };
            let items = menubar::menu_items(m);
            let ptrs: Vec<*const c_void> = items.into_iter().map(|p| p as *const c_void).collect();
            cf::cf_array_create(core::ptr::null(), ptrs.as_ptr(), ptrs.len() as isize, core::ptr::null())
        }
        "numberOfItems" => {
            if let Some(items) = POPUP_ITEMS.lock().get(&(self_obj as usize)) {
                return items.len() as *mut c_void;
            }
            let m = if is_ns_menu(self_obj) { self_obj as usize } else { VIEW_MENUS.lock().get(&(self_obj as usize)).copied().unwrap_or(self_obj as usize) };
            menubar::menu_number_of_items(m) as *mut c_void
        }
        "itemAtIndex:" => {
            let m = if is_ns_menu(self_obj) { self_obj as usize } else { VIEW_MENUS.lock().get(&(self_obj as usize)).copied().unwrap_or(self_obj as usize) };
            menubar::menu_item_at_index(m, a1 as usize) as *mut c_void
        }
        "itemWithTag:" => {
            let m = if is_ns_menu(self_obj) { self_obj as usize } else { VIEW_MENUS.lock().get(&(self_obj as usize)).copied().unwrap_or(self_obj as usize) };
            menubar::menu_item_with_tag(m, a1 as isize) as *mut c_void
        }
        "itemWithTitle:" => {
            let t = cf::read_cf_string(a1).unwrap_or_default();
            let m = if is_ns_menu(self_obj) { self_obj as usize } else { VIEW_MENUS.lock().get(&(self_obj as usize)).copied().unwrap_or(self_obj as usize) };
            menubar::menu_item_with_title(m, &t) as *mut c_void
        }
        "indexOfItem:" => {
            let m = if is_ns_menu(self_obj) { self_obj as usize } else { VIEW_MENUS.lock().get(&(self_obj as usize)).copied().unwrap_or(self_obj as usize) };
            (menubar::menu_index_of_item(m, a1 as usize) as usize) as *mut c_void
        }
        "indexOfItemWithTitle:" => {
            let t = cf::read_cf_string(a1).unwrap_or_default();
            let m = if is_ns_menu(self_obj) { self_obj as usize } else { VIEW_MENUS.lock().get(&(self_obj as usize)).copied().unwrap_or(self_obj as usize) };
            (menubar::menu_index_of_item_with_title(m, &t) as usize) as *mut c_void
        }
        "indexOfItemWithRepresentedObject:" => {
            let m = if is_ns_menu(self_obj) { self_obj as usize } else { VIEW_MENUS.lock().get(&(self_obj as usize)).copied().unwrap_or(self_obj as usize) };
            let exact = menubar::menu_index_of_item_with_represented_object(m, a1 as usize);
            if exact >= 0 || a1.is_null() {
                return (exact as usize) as *mut c_void;
            }
            let eq_sel = sel_register_name(c"isEqual:".as_ptr());
            for (idx, item_ptr) in menubar::menu_items(m).into_iter().enumerate() {
                let rep = menubar::item_represented_object(item_ptr);
                if rep == 0 {
                    continue;
                }
                if cf::cf_equal(rep as *const c_void, a1 as *const c_void) != 0 {
                    return idx as *mut c_void;
                }
                if (msg_send1(rep as *mut c_void, eq_sel, a1) as usize & 0xff) != 0 {
                    return idx as *mut c_void;
                }
            }
            (-1isize as usize) as *mut c_void
        }
        "indexOfItemWithTag:" => {
            let m = if is_ns_menu(self_obj) { self_obj as usize } else { VIEW_MENUS.lock().get(&(self_obj as usize)).copied().unwrap_or(self_obj as usize) };
            (menubar::menu_index_of_item_with_tag(m, a1 as isize) as usize)
                as *mut c_void
        }
        "indexOfItemWithSubmenu:" => {
            (menubar::menu_index_of_item_with_submenu(self_obj as usize, a1 as usize) as usize)
                as *mut c_void
        }
        "indexOfItemWithTarget:andAction:" => {
            (menubar::menu_index_of_item_with_target_and_action(
                self_obj as usize,
                a1 as usize,
                a2,
            ) as usize) as *mut c_void
        }
        "setSubmenu:" => {
            menubar::set_item_submenu(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "setSubmenu:forItem:" => {
            menubar::set_item_submenu(a2, a1 as usize);
            core::ptr::null_mut()
        }
        "submenu" => menubar::item_submenu(self_obj as usize) as *mut c_void,
        "hasSubmenu" => (if menubar::item_submenu(self_obj as usize) != 0 {
            1usize
        } else {
            0usize
        }) as *mut c_void,
        "supermenu" => menubar::menu_supermenu(self_obj as usize) as *mut c_void,
        "menu" => {
            if is_ns_menu(self_obj) {
                self_obj
            } else if let Some(m) = VIEW_MENUS.lock().get(&(self_obj as usize)).copied()
                .filter(|&m| m != 0)
            {
                m as *mut c_void
            } else {
                let is_popup = NIB_VIEW_META.lock().get(&(self_obj as usize))
                    .is_some_and(|md| md.class_name.contains("PopUpButton"))
                    || objc_opt_is_kind_of_class(self_obj as *const c_void, (&raw const OBJC_CLASS_NSPOPUPBUTTON) as *const c_void) != 0;
                if is_popup && !self_obj.is_null() {
                    let menu = objc_alloc((&raw const OBJC_CLASS_NSMENU) as *mut c_void);
                    if !menu.is_null() {
                        menubar::register_menu(menu as usize, "");
                        VIEW_MENUS.lock()
                            .insert(self_obj as usize, menu as usize);
                        return menu;
                    }
                }
                menubar::item_parent_menu(self_obj as usize) as *mut c_void
            }
        }
        "setTarget:" => {
            if is_ns_menu_item(self_obj) {
                menubar::set_item_target(self_obj as usize, a1 as usize);
            } else if !self_obj.is_null() {
                if let Some(meta) = NIB_VIEW_META.lock().get_mut(&(self_obj as usize))
                {
                    meta.target = a1 as usize;
                }
            }
            core::ptr::null_mut()
        }
        "target" => menubar::item_target(self_obj as usize) as *mut c_void,
        "setAction:" => {
            if is_ns_menu_item(self_obj) {
                menubar::set_item_action(self_obj as usize, a1 as usize);
            } else if !self_obj.is_null() {
                if let Some(meta) = NIB_VIEW_META.lock().get_mut(&(self_obj as usize))
                {
                    meta.action = a1 as usize;
                }
            }
            core::ptr::null_mut()
        }
        "action" => menubar::item_action(self_obj as usize) as *mut c_void,
        "setTag:" => {
            if is_ns_menu_item(self_obj) {
                menubar::set_item_tag(self_obj as usize, a1 as isize);
            } else {
                VIEW_TAGS.lock()
                    .insert(self_obj as usize, a1 as isize);
            }
            core::ptr::null_mut()
        }
        "tag" => {
            let t = if is_ns_menu_item(self_obj) {
                menubar::item_tag(self_obj as usize)
            } else {
                VIEW_TAGS.lock().get(&(self_obj as usize)).copied()
                    .unwrap_or_else(|| menubar::item_tag(self_obj as usize))
            };
            (t as usize) as *mut c_void
        }
        "setEnabled:" => {
            let en = (a1 as usize & 0xff) != 0;
            if is_ns_menu_item(self_obj) {
                menubar::set_item_enabled(self_obj as usize, en);
            } else if !self_obj.is_null() {
                let mut g = VIEW_DISABLED.lock();
                let set = &mut *g;
                if en {
                    set.remove(&(self_obj as usize));
                } else {
                    set.insert(self_obj as usize);
                }
                drop(g);
                if let Some(win) = VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied()
                {
                    mark_window_dirty(win);
                }
            }
            core::ptr::null_mut()
        }
        "isEnabled" => {
            if is_ns_menu_item(self_obj) {
                (if menubar::item_enabled(self_obj as usize) {
                    1usize
                } else {
                    0usize
                }) as *mut c_void
            } else {
                let disabled = VIEW_DISABLED.with(|s| s.contains(&(self_obj as usize)));
                (if disabled { 0usize } else { 1usize }) as *mut c_void
            }
        }
        "setState:" => {
            if is_ns_menu_item(self_obj) {
                menubar::set_item_state(self_obj as usize, a1 as isize);
            } else {
                BUTTON_STATES.lock()
                    .insert(self_obj as usize, a1 as isize);
                let bool_obj = if (a1 as isize) != 0 {
                    cf::K_CF_BOOLEAN_TRUE.0
                } else {
                    cf::K_CF_BOOLEAN_FALSE.0
                } as *mut c_void;
                propagate_reverse_binding(self_obj, "value", bool_obj);
                if let Some(win) = VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied() {
                    mark_window_dirty(win);
                }
            }
            core::ptr::null_mut()
        }
        "state" => {
            if is_ns_menu_item(self_obj) {
                (menubar::item_state(self_obj as usize) as usize) as *mut c_void
            } else {
                BUTTON_STATES.lock().get(&(self_obj as usize)).copied()
                    .unwrap_or(0) as usize as *mut c_void
            }
        }
        "selectedSegment" => SEGMENTED_SELECTED.lock().get(&(self_obj as usize)).copied()
            .unwrap_or(0) as usize as *mut c_void,
        "setSelectedSegment:" => {
            SEGMENTED_SELECTED.lock()
                .insert(self_obj as usize, a1 as isize);
            core::ptr::null_mut()
        }
        "setKeyEquivalent:" => {
            let k = cf::read_cf_string(a1).unwrap_or_default();
            menubar::set_item_key_equivalent(self_obj as usize, &k);
            core::ptr::null_mut()
        }
        "keyEquivalent" => {
            let k = menubar::item_key_equivalent(self_obj as usize);
            cf::create_cf_string_from_str(&k)
        }
        "setKeyEquivalentModifierMask:" => {
            menubar::set_item_key_modifier_mask(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "keyEquivalentModifierMask" => {
            menubar::item_key_modifier_mask(self_obj as usize) as *mut c_void
        }
        "setRepresentedObject:" => {
            menubar::set_item_represented_object(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "representedObject" => menubar::item_represented_object(self_obj as usize) as *mut c_void,
        "setAutoenablesItems:" => {
            menubar::set_menu_autoenables_items(self_obj as usize, (a1 as usize & 0xff) != 0);
            core::ptr::null_mut()
        }
        "autoenablesItems" => (if menubar::menu_autoenables_items(self_obj as usize) {
            1usize
        } else {
            0usize
        }) as *mut c_void,
        "update" => {
            if is_ns_menu(self_obj) {
                notify_menu_needs_update(self_obj as usize);
            } else {
                let gl_info = OPENGL_CONTEXTS.lock().get(&(self_obj as usize)).copied().or_else(|| {
                    NSOPENGLVIEW_CONTEXTS
                        .lock()
                        .get(&(self_obj as usize))
                        .copied()
                        .and_then(|ctx| OPENGL_CONTEXTS.lock().get(&ctx).copied())
                });
                if let Some(st) = gl_info {
                    if st.cgl_ctx != 0 && st.view_obj != 0 {
                        if let Some((win_id, x, y, w, h)) = view_window_and_x11_rect(st.view_obj) {
                            darwin_gui::opengl::cgl_set_view_window(
                                st.cgl_ctx as *mut c_void,
                                win_id,
                                x,
                                y,
                                w,
                                h,
                            );
                            darwin_gui::opengl::cgl_set_view_hidden(
                                st.cgl_ctx as *mut c_void,
                                is_view_or_ancestor_hidden(st.view_obj),
                            );
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "setMainMenu:" | "setMenu:" => {
            if sname == "setMainMenu:" || is_nsapp(self_obj) {
                menubar::set_main_menu(a1 as usize);
                attach_menubar_to_eligible_windows();
            } else if !self_obj.is_null() {
                VIEW_MENUS.lock()
                    .insert(self_obj as usize, a1 as usize);
            }
            core::ptr::null_mut()
        }
        "mainMenu" => menubar::main_menu() as *mut c_void,
        "initWithCoder:" => self_obj,
        "initWithFrame:" => {
            let r = sanitize_view_rect(stack_rect);
            WINDOW_FRAMES.lock()
                .insert(self_obj as usize, r);
            self_obj
        }
        "initWithContentRect:styleMask:backing:defer:"
        | "initWithContentRect:styleMask:backing:defer:screen:" => {
            let mut r = sanitize_rect(stack_rect);
            if sname == "initWithContentRect:styleMask:backing:defer:screen:" && a4 != 0 {
                let _ = ensure_nsscreens();
                if let Some(sf) = WINDOW_FRAMES.lock().get(&a4).copied() {
                    r.origin.x += sf.origin.x;
                    r.origin.y += sf.origin.y;
                }
            }
            let style_mask = a1 as usize;
            WINDOW_STYLE_MASKS.lock()
                .insert(self_obj as usize, style_mask);
            WINDOW_FRAMES.lock()
                .insert(self_obj as usize, r);
            let is_popup = (style_mask & menubar::NS_WINDOW_STYLE_MASK_TITLED) == 0;
            let top_inset = 0u32;
            let (x11_x, x11_y) = cocoa_rect_to_x11_pos(r, top_inset);
            let win_id = darwin_gui::x11_backend::create_window_ex(
                x11_x,
                x11_y,
                r.size.width as u32,
                r.size.height as u32,
                "macrun",
                is_popup,
                top_inset,
            );
            if win_id != 0 {
                WINDOW_IDS.lock()
                    .insert(self_obj as usize, win_id);
                if let Some(did) = matching_fullscreen_display_id(r, style_mask) {
                    darwin_gui::x11_backend::set_window_fullscreen_on_display(win_id, did);
                }
            }
            self_obj
        }
        "styleMask" => window_style_mask(self_obj as usize) as *mut c_void,
        "setStyleMask:" => {
            WINDOW_STYLE_MASKS.lock()
                .insert(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "level" => {
            let lvl = WINDOW_LEVELS.lock().get(&(self_obj as usize)).copied()
                .unwrap_or(0);
            (lvl as usize) as *mut c_void
        }
        "setLevel:" => {
            WINDOW_LEVELS.lock()
                .insert(self_obj as usize, a1 as isize);
            core::ptr::null_mut()
        }
        "setFrame:" | "setFrame:display:" | "setFrame:display:animate:" => {
            let is_win = win_id_for_window(self_obj as usize).is_some()
                || objc_opt_is_kind_of_class(
                    self_obj as *const c_void,
                    (&raw const OBJC_CLASS_NSWINDOW) as *const c_void,
                ) != 0;
            if is_win {
                let r = sanitize_rect(stack_rect);
                let view = WINDOW_VIEWS.lock().get(&(self_obj as usize)).copied();
                {
                    let mut guard = WINDOW_FRAMES.lock();
                    let map = &mut *guard;
                    map.insert(self_obj as usize, r);
                    if let Some(v) = view {
                        map.insert(
                            v,
                            darwin_gui::coregraphics::CGRect {
                                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                                size: r.size,
                            },
                        );
                    }
                }
                if let Some(wid) = win_id_for_window(self_obj as usize) {
                    let inset = darwin_gui::x11_backend::window_top_inset(wid);
                    let (x11_x, x11_y) = cocoa_rect_to_x11_pos(r, inset);
                    if webkit::is_webkit_hosted_window(self_obj as usize) {
                        webkit::on_nswindow_set_size(
                            self_obj as usize,
                            r.size.width as i32,
                            r.size.height as i32,
                        );
                    } else {
                        darwin_gui::x11_backend::set_window_frame(
                            wid,
                            x11_x,
                            x11_y,
                            r.size.width as u32,
                            r.size.height as u32,
                        );
                        let style_mask = window_style_mask(self_obj as usize);
                        if let Some(did) = matching_fullscreen_display_id(r, style_mask) {
                            let visible = WINDOW_VISIBLE
                                .lock()
                                .get(&(self_obj as usize))
                                .copied()
                                .unwrap_or(false);
                            if visible {
                                darwin_gui::x11_backend::show_window_fullscreen_on_display(wid, did);
                            } else {
                                darwin_gui::x11_backend::set_window_fullscreen_on_display(wid, did);
                            }
                        } else {
                            darwin_gui::x11_backend::unset_window_fullscreen(wid);
                        }
                    }
                }
                if let Some(v) = view {
                    sync_view_subtree_gl_rects(v);
                }
            } else {
                let r = sanitize_view_rect(stack_rect);
                let old_sz = {
                    let mut guard = WINDOW_FRAMES.lock();
                    let map = &mut *guard;
                    let prev = map.get(&(self_obj as usize)).map(|pr| pr.size);
                    map.insert(self_obj as usize, r);
                    prev
                };
                if let Some(osz) = old_sz {
                    if (osz.width - r.size.width).abs() > 0.25 || (osz.height - r.size.height).abs() > 0.25 {
                        propagate_view_resize(self_obj as usize, osz, r.size);
                        post_ns_notification("NSViewFrameDidChangeNotification", self_obj);
                    }
                }
                sync_view_subtree_gl_rects(self_obj as usize);
            }
            core::ptr::null_mut()
        }
        "layer" => {
            if is_objc_class(self_obj) {
                return objc_alloc((&raw const OBJC_CLASS_CALAYER) as *mut c_void);
            }
            if let Some(d) = METAL_DRAWABLES.lock().get(&(self_obj as usize)) {
                return d.layer as *mut c_void;
            }
            VIEW_LAYERS
                .lock()
                .get(&(self_obj as usize))
                .copied()
                .unwrap_or(0) as *mut c_void
        }
        "makeBackingLayer" => {
            let layer = objc_alloc((&raw const OBJC_CLASS_CALAYER) as *mut c_void);
            if !layer.is_null() && !is_objc_class(self_obj) {
                VIEW_LAYERS.lock()
                    .insert(self_obj as usize, layer as usize);
                LAYER_TO_VIEW.lock()
                    .insert(layer as usize, self_obj as usize);
                LAYER_DELEGATES.lock()
                    .insert(layer as usize, self_obj as usize);
            }
            layer
        }
        "setLayer:" => {
            if !a1.is_null() && !is_objc_class(self_obj) {
                VIEW_LAYERS.lock()
                    .insert(self_obj as usize, a1 as usize);
                LAYER_TO_VIEW.lock()
                    .insert(a1 as usize, self_obj as usize);
            }
            core::ptr::null_mut()
        }
        "setDelegate:" => {
            if is_ns_menu(self_obj) {
                menubar::set_menu_delegate(self_obj as usize, a1 as usize);
                return core::ptr::null_mut();
            }
            WINDOW_DELEGATES.lock()
                .insert(self_obj as usize, a1 as usize);
            let is_layer = LAYER_TO_VIEW.with(|m| m.contains_key(&(self_obj as usize)));
            let is_view = VIEW_TO_WINDOW.with(|m| m.contains_key(&(a1 as usize)));
            if is_layer || is_view {
                LAYER_DELEGATES.lock()
                    .insert(self_obj as usize, a1 as usize);
                if !a1.is_null() {
                    LAYER_TO_VIEW.lock()
                        .insert(self_obj as usize, a1 as usize);
                }
            }
            core::ptr::null_mut()
        }
        "delegate" => {
            if is_ns_menu(self_obj) {
                return menubar::menu_delegate(self_obj as usize) as *mut c_void;
            }
            WINDOW_DELEGATES.lock().get(&(self_obj as usize)).copied()
                .or_else(|| {
                    LAYER_DELEGATES.lock().get(&(self_obj as usize)).copied()
                })
                .map(|p| p as *mut c_void)
                .unwrap_or(core::ptr::null_mut())
        }
        "setWantsLayer:" => {
            if (a1 as usize) != 0 {
                let layer = ensure_view_layer(self_obj);
                if !layer.is_null() {
                    mark_layer_dirty(layer as usize);
                }
            }
            core::ptr::null_mut()
        }
        "wantsLayer" => 1usize as *mut c_void,
        "setNeedsDisplay:" | "setNeedsDisplay" | "setNeedsDisplayInRect:" => {
            if sname == "setNeedsDisplay:" && a1.is_null() {
                return core::ptr::null_mut();
            }
            let dirty_opt = if sname == "setNeedsDisplayInRect:" {
                Some((self_obj as usize, stack_rect))
            } else {
                None
            };
            let display_layer_sel = sel_register_name(c"displayLayer:".as_ptr());
            let is_layer = LAYER_TO_VIEW.with(|m| m.contains_key(&(self_obj as usize)))
                || LAYER_DELEGATES.with(|m| m.contains_key(&(self_obj as usize)));
            if is_layer {
                mark_layer_dirty(self_obj as usize);
                if let Some(view) = LAYER_TO_VIEW.lock().get(&(self_obj as usize)).copied() {
                    if resolve_macho_imp(view as *mut c_void, display_layer_sel) == 0 {
                        if let Some(win) = VIEW_TO_WINDOW.lock().get(&view).copied() {
                            mark_window_dirty_rect(win, None);
                        }
                    }
                }
            } else if !is_objc_class(self_obj) {
                let is_view = VIEW_TO_WINDOW.with(|m| m.contains_key(&(self_obj as usize)))
                    || VIEW_LAYERS.with(|m| m.contains_key(&(self_obj as usize)));
                if is_view {
                    let layer = ensure_view_layer(self_obj);
                    if !layer.is_null() {
                        mark_layer_dirty(layer as usize);
                    }
                    if resolve_macho_imp(self_obj, display_layer_sel) == 0 {
                        if let Some(win) = VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied() {
                            mark_window_dirty_rect(win, dirty_opt);
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "displayIfNeeded" | "display" => {
            let is_win = WINDOW_IDS.with(|m| m.contains_key(&(self_obj as usize)));
            if is_win {
                mark_window_dirty(self_obj as usize);
                flush_dirty_layers();
            } else {
                let is_layer = LAYER_TO_VIEW.with(|m| m.contains_key(&(self_obj as usize)));
                let is_view = VIEW_TO_WINDOW.with(|m| m.contains_key(&(self_obj as usize)));
                if is_layer {
                    mark_layer_dirty(self_obj as usize);
                    flush_dirty_layers();
                } else if is_view {
                    let layer = ensure_view_layer(self_obj);
                    if !layer.is_null() {
                        mark_layer_dirty(layer as usize);
                    }
                    let display_layer_sel = sel_register_name(c"displayLayer:".as_ptr());
                    if resolve_macho_imp(self_obj, display_layer_sel) == 0 {
                        if let Some(win) = VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied() {
                            mark_window_dirty_rect(win, None);
                        }
                    }
                    flush_dirty_layers();
                }
            }
            core::ptr::null_mut()
        }
        "setContents:" => {
            if !a1.is_null() {
                let view_ptr = LAYER_TO_VIEW.lock().get(&(self_obj as usize)).copied()
                    .or_else(|| {
                        LAYER_DELEGATES.lock().get(&(self_obj as usize)).copied()
                    });
                let win_ptr = view_ptr.and_then(|v| {
                    VIEW_TO_WINDOW.lock().get(&v).copied()
                });
                let win_id = win_ptr.and_then(|w| {
                    WINDOW_IDS.lock().get(&w).copied()
                });
                if let Some(wid) = win_id {
                    darwin_gui::coregraphics::present_iosurface_to_window(a1, wid);
                    if menubar::has_menubar(wid) {
                        if let Some((w, _)) = darwin_gui::x11_backend::window_content_size(wid) {
                            menubar::draw_menubar_for_window(wid, w);
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "orderWindow:relativeTo:" => {
            let show = (a1 as isize) != 0;
            WINDOW_VISIBLE.lock()
                .insert(self_obj as usize, show);
            if show {
                sync_primary_menubar_on_show(self_obj as usize);
            } else {
                sync_primary_menubar_on_hide(self_obj as usize);
            }
            if let Some(wid) = win_id_for_window(self_obj as usize) {
                if show && !window_is_transparent(self_obj as usize) {
                    let r = window_frame_or_default(self_obj as usize);
                    let style_mask = window_style_mask(self_obj as usize);
                    if let Some(did) = matching_fullscreen_display_id(r, style_mask) {
                        darwin_gui::x11_backend::show_window_fullscreen_on_display(wid, did);
                    } else {
                        darwin_gui::x11_backend::show_window(wid);
                    }
                } else if !show {
                    darwin_gui::x11_backend::hide_window(wid);
                }
            }
            if show {
                if KEY_WINDOW.load(Ordering::Acquire) == 0 && window_can_become_key(self_obj as usize)
                {
                    set_key_window(self_obj as usize);
                }
                mark_window_dirty(self_obj as usize);
            } else {
                clear_mouse_down_view_for_window(self_obj as usize);
                if KEY_WINDOW.load(Ordering::Acquire) == self_obj as usize {
                    set_key_window(0);
                } else if !window_can_become_key(self_obj as usize) {
                    let kw = KEY_WINDOW.load(Ordering::Acquire);
                    if kw != 0 {
                        mark_window_dirty(kw);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "makeKeyAndOrderFront:" => {
            attach_transient_parent_if_dialog(self_obj as usize);
            WINDOW_VISIBLE.lock()
                .insert(self_obj as usize, true);
            sync_primary_menubar_on_show(self_obj as usize);
            if webkit::is_webkit_hosted_window(self_obj as usize) {
                webkit::on_nswindow_show(self_obj as usize);
            } else if !window_is_transparent(self_obj as usize) {
                if let Some(wid) = win_id_for_window(self_obj as usize) {
                    let r = window_frame_or_default(self_obj as usize);
                    let style_mask = window_style_mask(self_obj as usize);
                    if let Some(did) = matching_fullscreen_display_id(r, style_mask) {
                        darwin_gui::x11_backend::show_window_fullscreen_on_display(wid, did);
                    } else {
                        darwin_gui::x11_backend::show_window(wid);
                    }
                }
            }
            if window_can_become_key(self_obj as usize) {
                set_key_window(self_obj as usize);
            }
            mark_window_dirty(self_obj as usize);
            core::ptr::null_mut()
        }
        "orderFront:" | "orderFrontRegardless" => {
            attach_transient_parent_if_dialog(self_obj as usize);
            WINDOW_VISIBLE.lock()
                .insert(self_obj as usize, true);
            sync_primary_menubar_on_show(self_obj as usize);
            if webkit::is_webkit_hosted_window(self_obj as usize) {
                webkit::on_nswindow_show(self_obj as usize);
            } else if !window_is_transparent(self_obj as usize) {
                if let Some(wid) = win_id_for_window(self_obj as usize) {
                    let r = window_frame_or_default(self_obj as usize);
                    let style_mask = window_style_mask(self_obj as usize);
                    if let Some(did) = matching_fullscreen_display_id(r, style_mask) {
                        darwin_gui::x11_backend::show_window_fullscreen_on_display(wid, did);
                    } else {
                        darwin_gui::x11_backend::show_window(wid);
                    }
                }
            }
            if KEY_WINDOW.load(Ordering::Acquire) == 0 && window_can_become_key(self_obj as usize)
            {
                set_key_window(self_obj as usize);
            }
            mark_window_dirty(self_obj as usize);
            core::ptr::null_mut()
        }
        "orderOut:" => {
            clear_mouse_down_view_for_window(self_obj as usize);
            WINDOW_VISIBLE.lock()
                .insert(self_obj as usize, false);
            sync_primary_menubar_on_hide(self_obj as usize);
            if webkit::is_webkit_hosted_window(self_obj as usize) {
                webkit::on_nswindow_hide(self_obj as usize);
            } else if let Some(wid) = win_id_for_window(self_obj as usize) {
                darwin_gui::x11_backend::hide_window(wid);
            }
            if KEY_WINDOW.load(Ordering::Acquire) == self_obj as usize {
                restore_key_window_after_hide(self_obj as usize);
            } else if !window_can_become_key(self_obj as usize) {
                let kw = KEY_WINDOW.load(Ordering::Acquire);
                if kw != 0 {
                    mark_window_dirty(kw);
                }
            }
            core::ptr::null_mut()
        }
        "performClose:" => {
            let target_win = if win_id_for_window(self_obj as usize).is_some() {
                self_obj as usize
            } else {
                KEY_WINDOW.load(Ordering::Acquire)
            };
            if target_win != 0 {
                let del = WINDOW_DELEGATES.lock().get(&target_win).copied();
                let should_close = if let Some(d) = del {
                    let sel = sel_register_name(c"windowShouldClose:".as_ptr());
                    let imp = resolve_macho_imp(d as *mut c_void, sel);
                    if imp != 0 {
                        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> u8 =
                            unsafe { core::mem::transmute(imp) };
                        f(d as *mut c_void, sel, target_win as *mut c_void) != 0
                    } else {
                        true
                    }
                } else {
                    true
                };
                if should_close {
                    clear_mouse_down_view_for_window(target_win);
                    post_ns_notification("NSWindowWillCloseNotification", target_win as *mut c_void);
                    invoke_window_delegate_sel(target_win, c"windowWillClose:");
                    WINDOW_VISIBLE.lock()
                        .insert(target_win, false);
                    sync_primary_menubar_on_hide(target_win);
                    if webkit::is_webkit_hosted_window(target_win) {
                        webkit::on_nswindow_hide(target_win);
                    } else if let Some(wid) = win_id_for_window(target_win) {
                        darwin_gui::x11_backend::hide_window(wid);
                    }
                    if KEY_WINDOW.load(Ordering::Acquire) == target_win {
                        restore_key_window_after_hide(target_win);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "close" => {
            let target_win = WINDOW_CTRL_WINDOWS
                .lock()
                .get(&(self_obj as usize))
                .copied()
                .unwrap_or(self_obj as usize);
            clear_mouse_down_view_for_window(target_win);
            post_ns_notification("NSWindowWillCloseNotification", target_win as *mut c_void);
            invoke_window_delegate_sel(target_win, c"windowWillClose:");
            WINDOW_VISIBLE.lock().insert(target_win, false);
            sync_primary_menubar_on_hide(target_win);
            let owned_by_ctrl = WINDOW_TO_CTRL.with(|m| m.contains_key(&target_win));
            webkit::on_nswindow_close(target_win);
            if owned_by_ctrl {
                if let Some(wid) = win_id_for_window(target_win) {
                    darwin_gui::x11_backend::hide_window(wid);
                }
            } else {
                let wid = WINDOW_IDS.lock().remove(&target_win);
                if let Some(wid) = wid {
                    menubar::unmark_window_menubar(wid);
                    darwin_gui::x11_backend::destroy_window(wid);
                    attach_menubar_to_eligible_windows();
                }
            }
            if KEY_WINDOW.load(Ordering::Acquire) == target_win {
                restore_key_window_after_hide(target_win);
            } else if !window_can_become_key(target_win) {
                let kw = KEY_WINDOW.load(Ordering::Acquire);
                if kw != 0 {
                    mark_window_dirty(kw);
                }
            }
            core::ptr::null_mut()
        }
        "isVisible" => {
            let vis = WINDOW_VISIBLE.lock().get(&(self_obj as usize)).copied()
                .unwrap_or(false);
            (if vis { 1usize } else { 0usize }) as *mut c_void
        }
        "occlusionState" => {
            let vis = WINDOW_VISIBLE.lock().get(&(self_obj as usize)).copied()
                .unwrap_or(false);
            (if vis { 2usize } else { 0usize }) as *mut c_void
        }
        "addChildWindow:ordered:" => {
            if !a1.is_null() {
                let p = self_obj as usize;
                let c = a1 as usize;
                {
                    let mut g = WINDOW_CHILD_WINDOWS.lock();
                    let list = g.entry(p).or_default();
                    if !list.contains(&c) {
                        list.push(c);
                    }
                }
                WINDOW_PARENT_WINDOW.lock().insert(c, p);
                if let (Some(cwid), Some(pwid)) = (win_id_for_window(c), win_id_for_window(p)) {
                    darwin_gui::x11_backend::set_transient_for(cwid, pwid);
                }
            }
            core::ptr::null_mut()
        }
        "removeChildWindow:" => {
            if !a1.is_null() {
                let p = self_obj as usize;
                let c = a1 as usize;
                if let Some(list) = WINDOW_CHILD_WINDOWS.lock().get_mut(&p) {
                    list.retain(|&x| x != c);
                }
                if WINDOW_PARENT_WINDOW.lock().get(&c).copied() == Some(p) {
                    WINDOW_PARENT_WINDOW.lock().remove(&c);
                }
            }
            core::ptr::null_mut()
        }
        "childWindows" => {
            let kids = WINDOW_CHILD_WINDOWS
                .lock()
                .get(&(self_obj as usize))
                .cloned()
                .unwrap_or_default();
            let ptrs: Vec<*const c_void> = kids.iter().map(|&k| k as *const c_void).collect();
            cf::cf_array_create(core::ptr::null(), ptrs.as_ptr(), ptrs.len() as isize, core::ptr::null())
        }
        "parentWindow" => WINDOW_PARENT_WINDOW
            .lock()
            .get(&(self_obj as usize))
            .copied()
            .unwrap_or(0) as *mut c_void,
        "center" => {
            window_center_impl(self_obj as usize);
            core::ptr::null_mut()
        }
        "setReleasedWhenClosed:" => core::ptr::null_mut(),
        "nextResponder" => {
            if let Some(nr) = RESPONDER_NEXT.lock().get(&(self_obj as usize)).copied().filter(|&p| p != 0) {
                return nr as *mut c_void;
            }
            VIEW_TO_SUPER
                .lock()
                .get(&(self_obj as usize))
                .copied()
                .or_else(|| VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied())
                .unwrap_or(0) as *mut c_void
        }
        "setNextResponder:" => {
            if a1.is_null() {
                RESPONDER_NEXT.lock().remove(&(self_obj as usize));
            } else {
                RESPONDER_NEXT.lock().insert(self_obj as usize, a1 as usize);
            }
            core::ptr::null_mut()
        }
        "becomeFirstResponder" | "resignFirstResponder" => 1usize as *mut c_void,
        "addChildViewController:" => {
            if !a1.is_null() {
                let mut g = VC_CHILDREN.lock();
                let list = g.entry(self_obj as usize).or_default();
                if !list.contains(&(a1 as usize)) {
                    list.push(a1 as usize);
                }
                VC_PARENT.lock().insert(a1 as usize, self_obj as usize);
            }
            core::ptr::null_mut()
        }
        "parentViewController" => VC_PARENT
            .lock()
            .get(&(self_obj as usize))
            .copied()
            .unwrap_or(0) as *mut c_void,
        "removeFromParentViewController" => {
            if let Some(parent) = VC_PARENT.lock().remove(&(self_obj as usize)) {
                if let Some(list) = VC_CHILDREN.lock().get_mut(&parent) {
                    list.retain(|&p| p != self_obj as usize);
                }
            }
            core::ptr::null_mut()
        }
        "tryToPerform:with:" => {
            let mut cur = self_obj as usize;
            for _ in 0..64 {
                if !is_valid_ptr(cur) || a1.is_null() {
                    break;
                }
                let imp = resolve_macho_imp(cur as *mut c_void, a1 as *const c_char);
                if imp != 0 {
                    let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
                        unsafe { core::mem::transmute(imp) };
                    let _ = f(cur as *mut c_void, a1 as *const c_char, a2 as *mut c_void);
                    return 1usize as *mut c_void;
                }
                cur = RESPONDER_NEXT.lock().get(&cur).copied().unwrap_or(0);
            }
            core::ptr::null_mut()
        }
        "getRed:green:blue:alpha:" => {
            let rgba = color_rgba_for_obj(self_obj);
            unsafe {
                if !a1.is_null() { *(a1 as *mut f64) = rgba[0]; }
                if a2 != 0 { *(a2 as *mut f64) = rgba[1]; }
                if a3 != 0 { *(a3 as *mut f64) = rgba[2]; }
                if a4 != 0 { *(a4 as *mut f64) = rgba[3]; }
            }
            core::ptr::null_mut()
        }
        "colorWithHue:saturation:brightness:alpha:" => {
            let h = (xmm0.rem_euclid(1.0)) * 6.0;
            let s = xmm1.clamp(0.0, 1.0);
            let v = xmm2.clamp(0.0, 1.0);
            let a = xmm3.clamp(0.0, 1.0);
            let c = v * s;
            let x = c * (1.0 - ((h % 2.0) - 1.0).abs());
            let m = v - c;
            let (r1, g1, b1) = match h.floor() as i32 {
                0 => (c, x, 0.0),
                1 => (x, c, 0.0),
                2 => (0.0, c, x),
                3 => (0.0, x, c),
                4 => (x, 0.0, c),
                _ => (c, 0.0, x),
            };
            let out = objc_alloc((&raw const OBJC_CLASS_NSCOLOR) as *mut c_void);
            if !out.is_null() {
                NSCOLOR_RGBA.lock().insert(out as usize, [r1 + m, g1 + m, b1 + m, a]);
            }
            out
        }
        "interpolatedColorAtLocation:" => {
            let t = xmm0.clamp(0.0, 1.0);
            let stops = NS_GRADIENTS
                .lock()
                .get(&(self_obj as usize))
                .cloned()
                .unwrap_or_else(|| vec![(0.0, [0.0, 0.0, 0.0, 1.0]), (1.0, [1.0, 1.0, 1.0, 1.0])]);
            let mixed = if stops.is_empty() {
                [0.0, 0.0, 0.0, 1.0]
            } else if t <= stops[0].0 || stops.len() == 1 {
                stops[0].1
            } else if t >= stops[stops.len() - 1].0 {
                stops[stops.len() - 1].1
            } else {
                let mut res = stops[0].1;
                for w in stops.windows(2) {
                    let (l0, c0) = w[0];
                    let (l1, c1) = w[1];
                    if t >= l0 && t <= l1 {
                        let f = if (l1 - l0).abs() > 1e-12 { (t - l0) / (l1 - l0) } else { 0.0 };
                        res = [
                            c0[0] + (c1[0] - c0[0]) * f,
                            c0[1] + (c1[1] - c0[1]) * f,
                            c0[2] + (c1[2] - c0[2]) * f,
                            c0[3] + (c1[3] - c0[3]) * f,
                        ];
                        break;
                    }
                }
                res
            };
            let out = objc_alloc((&raw const OBJC_CLASS_NSCOLOR) as *mut c_void);
            if !out.is_null() {
                NSCOLOR_RGBA.lock().insert(out as usize, mixed);
            }
            out
        }
        "transform" => {
            let obj = objc_alloc(if is_objc_class(self_obj) {
                self_obj
            } else {
                (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void
            });
            if !obj.is_null() {
                AFFINE_TRANSFORMS.lock().insert(obj as usize, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
            }
            obj
        }
        "translateXBy:yBy:" => {
            let mut g = AFFINE_TRANSFORMS.lock();
            let m = g.entry(self_obj as usize).or_insert([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
            m[4] += m[0] * xmm0 + m[2] * xmm1;
            m[5] += m[1] * xmm0 + m[3] * xmm1;
            core::ptr::null_mut()
        }
        "scaleBy:" => {
            let mut g = AFFINE_TRANSFORMS.lock();
            let m = g.entry(self_obj as usize).or_insert([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
            m[0] *= xmm0;
            m[1] *= xmm0;
            m[2] *= xmm0;
            m[3] *= xmm0;
            core::ptr::null_mut()
        }
        "scaleXBy:yBy:" => {
            let mut g = AFFINE_TRANSFORMS.lock();
            let m = g.entry(self_obj as usize).or_insert([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
            m[0] *= xmm0;
            m[1] *= xmm0;
            m[2] *= xmm1;
            m[3] *= xmm1;
            core::ptr::null_mut()
        }
        "invert" => {
            let mut g = AFFINE_TRANSFORMS.lock();
            let m = g.entry(self_obj as usize).or_insert([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
            let det = m[0] * m[3] - m[1] * m[2];
            if det.abs() > 1e-12 {
                let [m11, m12, m21, m22, tx, ty] = *m;
                *m = [
                    m22 / det,
                    -m12 / det,
                    -m21 / det,
                    m11 / det,
                    (m21 * ty - m22 * tx) / det,
                    (m12 * tx - m11 * ty) / det,
                ];
            }
            core::ptr::null_mut()
        }
        "setShadowBlurRadius:" => {
            SHADOW_BLUR_RADIUS.lock().insert(self_obj as usize, xmm0);
            core::ptr::null_mut()
        }
        "setShadowOffset:" => core::ptr::null_mut(),
        "shadowColor" => SHADOW_COLOR
            .lock()
            .get(&(self_obj as usize))
            .copied()
            .unwrap_or(0) as *mut c_void,
        "setAlignment:" => {
            PARAGRAPH_ALIGNMENT.lock().insert(self_obj as usize, a1 as isize);
            core::ptr::null_mut()
        }
        "alignment" => PARAGRAPH_ALIGNMENT
            .lock()
            .get(&(self_obj as usize))
            .copied()
            .unwrap_or(0) as usize as *mut c_void,
        "setLineSpacing:" => {
            PARAGRAPH_LINE_SPACING.lock().insert(self_obj as usize, xmm0);
            core::ptr::null_mut()
        }
        "segmentedControlWithLabels:trackingMode:target:action:" => {
            let obj = objc_alloc(if is_objc_class(self_obj) {
                self_obj
            } else {
                (&raw const crate::objc_extra::OBJC_CLASS_NSCONTROL) as *mut c_void
            });
            if !obj.is_null() {
                let count = if !a1.is_null() {
                    cf::cf_array_get_count(a1)
                } else {
                    0
                };
                SEGMENTED_COUNTS.lock().insert(obj as usize, count);
                SEGMENTED_SELECTED.lock().insert(obj as usize, 0);
            }
            obj
        }
        "segmentCount" => SEGMENTED_COUNTS
            .lock()
            .get(&(self_obj as usize))
            .copied()
            .unwrap_or(0) as usize as *mut c_void,
        "setSegmentCount:" => {
            SEGMENTED_COUNTS.lock().insert(self_obj as usize, a1 as isize);
            core::ptr::null_mut()
        }
        "addItemsWithObjectValues:" => {
            if !a1.is_null() {
                let n = cf::cf_array_get_count(a1);
                let mut g = POPUP_ITEMS.lock();
                let list = g.entry(self_obj as usize).or_default();
                for i in 0..n {
                    let v = cf::cf_array_get_value_at_index(a1, i) as *mut c_void;
                    let s = cf::read_cf_string(v).unwrap_or_default();
                    list.push((s, i));
                }
            }
            core::ptr::null_mut()
        }
        "stackViewWithViews:" => {
            let obj = objc_alloc(if is_objc_class(self_obj) {
                self_obj
            } else {
                (&raw const OBJC_CLASS_NSVIEW) as *mut c_void
            });
            if !obj.is_null() && !a1.is_null() {
                let n = cf::cf_array_get_count(a1);
                let mut subs = Vec::with_capacity(n.max(0) as usize);
                for i in 0..n {
                    let v = cf::cf_array_get_value_at_index(a1, i) as usize;
                    if v != 0 {
                        subs.push(v);
                        VIEW_TO_SUPER.lock().insert(v, obj as usize);
                    }
                }
                VIEW_SUBVIEWS.lock().insert(obj as usize, subs);
            }
            STACK_VIEW_PROPS.lock().insert(
                obj as usize,
                StackViewProps {
                    is_vertical: false,
                    spacing: 8.0,
                    detaches_hidden: true,
                },
            );
            layout_stack_view(obj as usize);
            obj
        }
        "setOrientation:" => {
            let is_vertical = (a1 as usize) != 0;
            {
                let mut g = STACK_VIEW_PROPS.lock();
                let entry = g.entry(self_obj as usize).or_insert(StackViewProps {
                    is_vertical,
                    spacing: 0.0,
                    detaches_hidden: true,
                });
                entry.is_vertical = is_vertical;
            }
            layout_stack_view(self_obj as usize);
            core::ptr::null_mut()
        }
        "setSpacing:" => {
            let spacing = if xmm0.is_finite() && xmm0 >= 0.0 { xmm0 } else { 0.0 };
            {
                let mut g = STACK_VIEW_PROPS.lock();
                let entry = g.entry(self_obj as usize).or_insert(StackViewProps {
                    is_vertical: false,
                    spacing,
                    detaches_hidden: true,
                });
                entry.spacing = spacing;
            }
            layout_stack_view(self_obj as usize);
            core::ptr::null_mut()
        }
        "setColor:" => {
            COLOR_WELL_COLORS.lock().insert(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "color" => COLOR_WELL_COLORS
            .lock()
            .get(&(self_obj as usize))
            .copied()
            .unwrap_or(0) as *mut c_void,
        "childViewControllers" => {
            let kids = VC_CHILDREN
                .lock()
                .get(&(self_obj as usize))
                .cloned()
                .unwrap_or_default();
            let ptrs: Vec<*const c_void> = kids.iter().map(|&k| k as *const c_void).collect();
            cf::cf_array_create(core::ptr::null(), ptrs.as_ptr(), ptrs.len() as isize, core::ptr::null())
        }
        "isSubviewCollapsed:" => {
            let sub = a1 as usize;
            let collapsed = VIEW_HIDDEN.lock().get(&sub).copied().unwrap_or(false)
                || WINDOW_FRAMES
                    .lock()
                    .get(&sub)
                    .is_some_and(|r| r.size.width <= 0.5 || r.size.height <= 0.5);
            (if collapsed { 1usize } else { 0usize }) as *mut c_void
        }
        "isMiniaturized" => core::ptr::null_mut(),
        "isOpaque" | "hasShadow" => 1usize as *mut c_void,
        "setColorSpace:"
        | "setOpaque:"
        | "setHasShadow:"
        | "setExcludedFromWindowsMenu:"
        | "setIgnoresMouseEvents:"
        | "setCollectionBehavior:"
        | "setRestorable:"
        | "setTabbingMode:"
        | "setHidesOnDeactivate:"
        | "setAccessibilityElement:"
        | "setAppleMenu:"
        | "setServicesMenu:" => core::ptr::null_mut(),
        "activationPolicy" => core::ptr::null_mut(),
        "setActivationPolicy:" => 1usize as *mut c_void,
        "windows" => {
            let wins: Vec<*const c_void> = WINDOW_IDS
                .lock()
                .keys()
                .copied()
                .filter(|&w| w != 0)
                .map(|w| w as *const c_void)
                .collect();
            cf::cf_array_create(
                core::ptr::null(),
                wins.as_ptr(),
                wins.len() as isize,
                core::ptr::null(),
            )
        }
        "systemStatusBar" => (&raw const NSSTATUSBAR_SINGLETON) as *mut c_void,
        "statusItemWithLength:" => {
            let item = objc_alloc((&raw const OBJC_CLASS_NSSTATUSITEM) as *mut c_void);
            if !item.is_null() {
                let btn = objc_alloc((&raw const OBJC_CLASS_NSSTATUSBARBUTTON) as *mut c_void);
                if !btn.is_null() {
                    STATUS_ITEM_BUTTONS.lock().insert(item as usize, btn as usize);
                }
                WINDOW_VISIBLE.lock().insert(item as usize, true);
            }
            item
        }
        "removeStatusItem:" => {
            if !a1.is_null() {
                STATUS_ITEM_BUTTONS.lock().remove(&(a1 as usize));
                WINDOW_VISIBLE.lock().insert(a1 as usize, false);
            }
            core::ptr::null_mut()
        }
        "button" => {
            if let Some(&btn) = STATUS_ITEM_BUTTONS.lock().get(&(self_obj as usize)) {
                btn as *mut c_void
            } else if !self_obj.is_null()
                && !is_objc_class(self_obj)
                && objc_opt_is_kind_of_class(
                    self_obj,
                    (&raw const OBJC_CLASS_NSSTATUSITEM) as *const c_void,
                ) != 0
            {
                let btn = objc_alloc((&raw const OBJC_CLASS_NSSTATUSBARBUTTON) as *mut c_void);
                if !btn.is_null() {
                    STATUS_ITEM_BUTTONS
                        .lock()
                        .insert(self_obj as usize, btn as usize);
                }
                btn
            } else {
                core::ptr::null_mut()
            }
        }
        "setVisible:" => {
            if !self_obj.is_null() {
                WINDOW_VISIBLE
                    .lock()
                    .insert(self_obj as usize, (a1 as usize) != 0);
            }
            core::ptr::null_mut()
        }
        "popUpStatusItemMenu:"
        | "setTemplate:"
        | "isTemplate"
        | "setImagePosition:"
        | "sendActionOn:" => core::ptr::null_mut(),
        _ => {
            *handled = false;
            core::ptr::null_mut()
        }
    }
}

pub(super) const SELECTORS: &[&str] = &[
    "initWithTitle:",
    "initWithTitle:action:keyEquivalent:",
    "separatorItem",
    "popUpContextMenu:withEvent:forView:",
    "popUpContextMenu:withEvent:forView:withFont:",
    "popUpMenuPositioningItem:atLocation:inView:",
    "isSeparatorItem",
    "addItem:",
    "addItemWithTitle:action:keyEquivalent:",
    "insertItem:atIndex:",
    "insertItemWithTitle:action:keyEquivalent:atIndex:",
    "removeItem:",
    "removeItemAtIndex:",
    "removeAllItems",
    "itemArray",
    "numberOfItems",
    "itemAtIndex:",
    "itemWithTag:",
    "itemWithTitle:",
    "indexOfItem:",
    "indexOfItemWithTitle:",
    "indexOfItemWithRepresentedObject:",
    "indexOfItemWithTag:",
    "indexOfItemWithSubmenu:",
    "indexOfItemWithTarget:andAction:",
    "setSubmenu:",
    "setSubmenu:forItem:",
    "submenu",
    "hasSubmenu",
    "supermenu",
    "menu",
    "setTarget:",
    "target",
    "setAction:",
    "action",
    "setTag:",
    "tag",
    "setEnabled:",
    "isEnabled",
    "setState:",
    "state",
    "selectedSegment",
    "setSelectedSegment:",
    "setKeyEquivalent:",
    "keyEquivalent",
    "setKeyEquivalentModifierMask:",
    "keyEquivalentModifierMask",
    "setRepresentedObject:",
    "representedObject",
    "setAutoenablesItems:",
    "autoenablesItems",
    "update",
    "setMainMenu:",
    "setMenu:",
    "mainMenu",
    "initWithCoder:",
    "initWithFrame:",
    "initWithContentRect:styleMask:backing:defer:",
    "initWithContentRect:styleMask:backing:defer:screen:",
    "styleMask",
    "setStyleMask:",
    "level",
    "setLevel:",
    "setFrame:",
    "setFrame:display:",
    "setFrame:display:animate:",
    "layer",
    "makeBackingLayer",
    "setLayer:",
    "setDelegate:",
    "delegate",
    "setWantsLayer:",
    "wantsLayer",
    "setNeedsDisplay:",
    "setNeedsDisplay",
    "setNeedsDisplayInRect:",
    "displayIfNeeded",
    "display",
    "setContents:",
    "orderWindow:relativeTo:",
    "makeKeyAndOrderFront:",
    "orderFront:",
    "orderFrontRegardless",
    "orderOut:",
    "performClose:",
    "close",
    "isVisible",
    "occlusionState",
    "addChildWindow:ordered:",
    "removeChildWindow:",
    "childWindows",
    "parentWindow",
    "center",
    "setReleasedWhenClosed:",
    "nextResponder",
    "setNextResponder:",
    "becomeFirstResponder",
    "resignFirstResponder",
    "addChildViewController:",
    "parentViewController",
    "removeFromParentViewController",
    "tryToPerform:with:",
    "getRed:green:blue:alpha:",
    "colorWithHue:saturation:brightness:alpha:",
    "interpolatedColorAtLocation:",
    "transform",
    "translateXBy:yBy:",
    "scaleBy:",
    "scaleXBy:yBy:",
    "invert",
    "setShadowBlurRadius:",
    "setShadowOffset:",
    "shadowColor",
    "setAlignment:",
    "alignment",
    "setLineSpacing:",
    "segmentedControlWithLabels:trackingMode:target:action:",
    "segmentCount",
    "setSegmentCount:",
    "addItemsWithObjectValues:",
    "stackViewWithViews:",
    "setOrientation:",
    "setSpacing:",
    "setColor:",
    "color",
    "childViewControllers",
    "isSubviewCollapsed:",
    "isMiniaturized",
    "isOpaque",
    "hasShadow",
    "setColorSpace:",
    "setOpaque:",
    "setHasShadow:",
    "setExcludedFromWindowsMenu:",
    "setIgnoresMouseEvents:",
    "setCollectionBehavior:",
    "setRestorable:",
    "setTabbingMode:",
    "setHidesOnDeactivate:",
    "setAccessibilityElement:",
    "setAppleMenu:",
    "setServicesMenu:",
    "activationPolicy",
    "setActivationPolicy:",
    "windows",
    "systemStatusBar",
    "statusItemWithLength:",
    "removeStatusItem:",
    "button",
    "setVisible:",
    "popUpStatusItemMenu:",
    "setTemplate:",
    "isTemplate",
    "setImagePosition:",
    "sendActionOn:",
];
