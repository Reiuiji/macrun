use crate::objc::*;

pub(in crate::objc) fn hit_test_and_dispatch_nib_click(nswin: usize, x: f64, cocoa_y: f64) -> bool {
    let frame = window_frame_or_default(nswin);
    let w = (frame.size.width.round() as usize).clamp(100, 4096) as f64;
    let h = (frame.size.height.round() as usize).clamp(60, 4096) as f64;
    let controls = collect_live_controls_for_window(nswin, w, h);

    // 1. Check editable TextField (bordered) / TextView first -> focus for live keyboard editing
    //    (skip unbordered static labels so they never intercept Settings sidebar table clicks!)
    if let Some(tf) = controls.iter().rev().find(|c| {
        (c.kind == crate::nib::NibViewKind::TextView
            || (c.kind == crate::nib::NibViewKind::TextField && c.bordered))
            && !c.class_name.contains("ListTextField")
            && x >= c.x
            && x <= c.x + c.w
            && cocoa_y >= c.y
            && cocoa_y <= c.y + c.h
    }) {
        WINDOW_FIRST_RESPONDER.lock()
            .insert(nswin, tf.view);
        mark_window_dirty(nswin);
        return true;
    }

    // Clear text-field focus when clicking outside a text field
    { let mut m = WINDOW_FIRST_RESPONDER.lock();
        m.remove(&nswin);
    }

    // 2. Check Button / SegmentedControl / PopUpButton / Checkbox using exact laid-out control bounds
    if let Some(btn) = controls
        .iter()
        .rev()
        .find(|c| {
            c.kind == crate::nib::NibViewKind::Button
                && x >= c.x
                && x <= c.x + c.w
                && cocoa_y >= c.y
                && cocoa_y <= c.y + c.h
                && !VIEW_DISABLED.with(|s| s.contains(&c.view))
        })
        .cloned()
    {
        if appkit_trace() {
            eprintln!(
                "[macrun-appkit] nib button click '{}' (cls={}, action=0x{:x}, target=0x{:x})",
                btn.title, btn.class_name, btn.action, btn.target
            );
        }
        if !btn.segments.is_empty() {
            let nseg = btn.segments.len();
            let seg_w = (btn.w / (nseg as f64)).max(1.0);
            let si = (((x - btn.x) / seg_w).floor() as isize).clamp(0, (nseg - 1) as isize);
            SEGMENTED_SELECTED.lock()
                .insert(btn.view, si);
            dispatch_control_action(btn.action, btn.target, btn.view);
            mark_window_dirty(nswin);
            return true;
        }
        let attached_menu = VIEW_MENUS.lock().get(&btn.view).copied()
            .filter(|&m| m != 0);
        if let Some(menu_ptr) = attached_menu {
            if let Some(wid) = win_id_for_window(nswin) {
                let inset = darwin_gui::x11_backend::window_top_inset(wid) as i32;
                menubar::open_context_menu(
                    nswin,
                    wid,
                    menu_ptr,
                    x as i32,
                    (h - cocoa_y) as i32 + inset,
                    notify_menu_will_open,
                    notify_menu_did_close,
                );
                mark_window_dirty(nswin);
                return true;
            }
        }
        if btn.class_name.contains("PopUpButton") {
            let count = POPUP_ITEMS.lock().get(&btn.view).map(|v| v.len())
                .unwrap_or(0);
            if count > 0 {
                let cur = POPUP_SELECTED.lock().get(&btn.view).copied()
                    .unwrap_or(0);
                let next = (cur + 1) % count;
                let sel_idx = sel_register_name(c"selectItemAtIndex:".as_ptr());
                let _ = msg_send1(btn.view as *mut c_void, sel_idx, next as *mut c_void);
            }
            dispatch_control_action(btn.action, btn.target, btn.view);
            mark_window_dirty(nswin);
            return true;
        }
        let is_radio = !btn.bordered
            && !btn.title.is_empty()
            && matches!(btn.title.as_str(), "Small" | "Medium" | "Large");
        if is_radio {
            let mut g = BUTTON_STATES.lock();
            let map = &mut *g;
            for other in &controls {
                if other.kind == crate::nib::NibViewKind::Button
                    && !other.bordered
                    && matches!(other.title.as_str(), "Small" | "Medium" | "Large")
                    && (other.y - btn.y).abs() <= 8.0
                {
                    map.insert(other.view, if other.view == btn.view { 1 } else { 0 });
                }
            }
            drop(g);
            dispatch_control_action(btn.action, btn.target, btn.view);
            mark_window_dirty(nswin);
            return true;
        }
        let is_checkbox = !btn.bordered
            && (btn.w >= 100.0 || btn.image_name.starts_with("checkbox"))
            && btn.h <= 28.0
            && !btn.title.is_empty()
            && !btn.class_name.contains("GoButton");
        if is_checkbox {
            let mut g = BUTTON_STATES.lock();
            let entry = g.entry(btn.view).or_insert(0);
            *entry = if *entry == 0 { 1 } else { 0 };
            drop(g);
            dispatch_control_action(btn.action, btn.target, btn.view);
            mark_window_dirty(nswin);
            return true;
        }
        if btn.class_name.contains("GoButton") {
            dispatch_control_action(btn.action, btn.target, btn.view);
            trigger_selected_cue_media_playback();
            mark_window_dirty(nswin);
            return true;
        }
        if btn.action == 0 {
            return false;
        }
        dispatch_control_action(btn.action, btn.target, btn.view);
        mark_window_dirty(nswin);
        return true;
    }

    // 2.5. Check QLab TabBarView tab click -> -[TabBarView tabAtIndex:] + -[TabBarView qlabTabViewClicked:]
    if let Some(tb) = controls
        .iter()
        .rev()
        .find(|c| {
            c.class_name.contains("TabBarView")
                && c.w >= 80.0
                && c.h >= 16.0
                && x >= c.x
                && x <= c.x + c.w
                && cocoa_y >= c.y
                && cocoa_y <= c.y + c.h
        })
        .cloned()
    {
        let tc_sel = sel_register_name(c"tabCount".as_ptr());
        let tc_imp = resolve_macho_imp(tb.view as *mut c_void, tc_sel);
        let tai_sel = sel_register_name(c"tabAtIndex:".as_ptr());
        let tai_imp = resolve_macho_imp(tb.view as *mut c_void, tai_sel);
        let clk_sel = sel_register_name(c"qlabTabViewClicked:".as_ptr());
        let clk_imp = resolve_macho_imp(tb.view as *mut c_void, clk_sel);
        if tc_imp != 0 && tai_imp != 0 && clk_imp != 0 {
            let tc_fn: extern "C" fn(*mut c_void, *const c_char) -> usize =
                unsafe { core::mem::transmute(tc_imp) };
            let n = tc_fn(tb.view as *mut c_void, tc_sel);
            if n > 0 && n <= 32 {
                let has_leading_btn = controls.iter().any(|k| {
                    k.kind == crate::nib::NibViewKind::Button
                        && k.w <= 40.0
                        && (k.x - tb.x).abs() <= 2.0
                        && (k.y - tb.y).abs() <= 2.0
                        && (k.h - tb.h).abs() <= 4.0
                });
                let pop_w = if has_leading_btn { 34.0 } else { 0.0 };
                if pop_w > 0.0 && x < tb.x + pop_w {
                    return false;
                }
                let avail_w = (tb.w - pop_w).max(1.0);
                let tab_w = (avail_w / (n as f64)).max(1.0);
                let tidx = (((x - (tb.x + pop_w)) / tab_w).floor().max(0.0) as usize).min(n - 1);
                let tai_fn: extern "C" fn(*mut c_void, *const c_char, usize) -> *mut c_void =
                    unsafe { core::mem::transmute(tai_imp) };
                let tab_obj = tai_fn(tb.view as *mut c_void, tai_sel, tidx);
                if !tab_obj.is_null() {
                    let clk_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                        unsafe { core::mem::transmute(clk_imp) };
                    clk_fn(tb.view as *mut c_void, clk_sel, tab_obj);
                    mark_window_dirty(nswin);
                    return true;
                }
            }
        }
    }

    // 3. Check NSTableView / NSOutlineView row click -> select row + notify delegate
    let click_y = h - cocoa_y;
    if let Some(tbl) = controls
        .iter()
        .rev()
        .find(|c| {
            let is_tbl = c.kind == crate::nib::NibViewKind::Panel
                && (c.class_name.contains("TableView")
                    || c.class_name.contains("OutlineView")
                    || !c.columns.is_empty())
                && c.class_name != "CueListHeaderView";
            if !is_tbl {
                return false;
            }
            x >= c.x && x <= c.x + c.w && cocoa_y >= c.y && cocoa_y <= c.y + c.h
        })
        .cloned()
    {
        let hdr_h = if tbl.columns.iter().any(|(t, _)| !t.is_empty()) { 22.0 } else { 0.0 };
        let tbl_top = h - (tbl.y + tbl.h);
        let offset_from_top = if tbl.class_name == "CueListOutlineView" {
            click_y - tbl_top
        } else {
            (tbl.y + tbl.h - hdr_h) - cocoa_y
        };
        if offset_from_top >= 0.0 {
            let mut target_tv = tbl.view;
            let mut row_count = TABLE_ROW_COUNT.lock().get(&target_tv).copied()
                .unwrap_or(0);
            if tbl.class_name == "CueListOutlineView" && row_count == 0 {
                if let Some((live_tv, live_rows)) = active_cue_list_outline() {
                    target_tv = live_tv;
                    row_count = live_rows.len();
                }
            }
            let tbl_ds_or_del = TABLE_DATASOURCES.lock().get(&target_tv).copied()
                .or_else(|| {
                    WINDOW_DELEGATES.lock().get(&target_tv).copied()
                })
                .unwrap_or(0);
            if row_count == 0 && tbl_ds_or_del != 0 && is_valid_ptr(tbl_ds_or_del) {
                let nrows_sel = sel_register_name(c"numberOfRowsInTableView:".as_ptr());
                let nrows_imp = resolve_macho_imp(tbl_ds_or_del as *mut c_void, nrows_sel);
                if nrows_imp != 0 {
                    let nf: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> isize =
                        unsafe { core::mem::transmute(nrows_imp) };
                    let n = nf(tbl_ds_or_del as *mut c_void, nrows_sel, target_tv as *mut c_void);
                    if n > 0 && n < 10000 {
                        row_count = n as usize;
                        TABLE_ROW_COUNT.lock()
                            .insert(target_tv, row_count);
                    }
                }
            }
            if row_count == 0 {
                row_count = TABLE_ROW_TEXTS.lock().get(&tbl.view).map(|v| v.len())
                    .unwrap_or(0);
            }
            // Compute clicked row using delegate tableView:heightOfRow: when implemented
            let mut row = (offset_from_top / 24.0).floor() as usize;
            let tbl_del = WINDOW_DELEGATES.lock().get(&target_tv).copied()
                .unwrap_or(tbl_ds_or_del);
            if row_count > 0 && row_count <= 200 && tbl_del != 0 && is_valid_ptr(tbl_del) {
                let h_sel = sel_register_name(c"tableView:heightOfRow:".as_ptr());
                let h_imp = resolve_macho_imp(tbl_del as *mut c_void, h_sel);
                if h_imp != 0 {
                    let hf: extern "C" fn(*mut c_void, *const c_char, *mut c_void, isize) -> f64 =
                        unsafe { core::mem::transmute(h_imp) };
                    let mut acc = 0.0f64;
                    row = row_count;
                    for r in 0..row_count {
                        let rh = hf(tbl_del as *mut c_void, h_sel, target_tv as *mut c_void, r as isize);
                        let step = if rh.is_finite() && rh >= 12.0 && rh <= 200.0 { rh.round() } else { 24.0 };
                        if offset_from_top < acc + step {
                            row = r;
                            break;
                        }
                        acc += step;
                    }
                }
            }
            if row < row_count {
                TABLE_CLICKED_ROW.lock()
                    .insert(target_tv, row as isize);
                TABLE_SELECTED_ROW.lock()
                    .insert(target_tv, row as isize);
                *INSPECTOR_ACTIVE_FIELD.lock().unwrap() = None;
                let mut iset = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
                INDEX_SETS.lock()
                    .insert(iset as usize, vec![row]);
                if tbl_del != 0 && is_valid_ptr(tbl_del) {
                    let prop_sel = sel_register_name(c"tableView:selectionIndexesForProposedSelection:".as_ptr());
                    let prop_imp = resolve_macho_imp(tbl_del as *mut c_void, prop_sel);
                    if prop_imp != 0 {
                        let pf: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> *mut c_void =
                            unsafe { core::mem::transmute(prop_imp) };
                        let approved = pf(tbl_del as *mut c_void, prop_sel, target_tv as *mut c_void, iset);
                        if !approved.is_null() {
                            iset = approved;
                        }
                    }
                    // QLab SettingsController: containerForRow: + setSelectedContainer:
                    let cfr_sel = sel_register_name(c"containerForRow:".as_ptr());
                    let cfr_imp = resolve_macho_imp(tbl_del as *mut c_void, cfr_sel);
                    let ssc_sel = sel_register_name(c"setSelectedContainer:".as_ptr());
                    let ssc_imp = resolve_macho_imp(tbl_del as *mut c_void, ssc_sel);
                    if cfr_imp != 0 && ssc_imp != 0 {
                        let cfr_fn: extern "C" fn(*mut c_void, *const c_char, isize) -> *mut c_void =
                            unsafe { core::mem::transmute(cfr_imp) };
                        let cont = cfr_fn(tbl_del as *mut c_void, cfr_sel, row as isize);
                        if !cont.is_null() {
                            let ssc_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                                unsafe { core::mem::transmute(ssc_imp) };
                            ssc_fn(tbl_del as *mut c_void, ssc_sel, cont);
                        }
                    }
                }
                let sel_rows = sel_register_name(c"selectRowIndexes:byExtendingSelection:".as_ptr());
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, u8) =
                    unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                f(target_tv as *mut c_void, sel_rows, iset, 0);
                let is_outline = tbl.class_name.contains("OutlineView");
                if is_cue_list_outline_view(target_tv) {
                    let cfi_sel = sel_register_name(c"cueForIndex:".as_ptr());
                    let cfi_imp = resolve_macho_imp(target_tv as *mut c_void, cfi_sel);
                    let sc_sel = sel_register_name(c"selectCue:".as_ptr());
                    let sc_imp = resolve_macho_imp(target_tv as *mut c_void, sc_sel);
                    if cfi_imp != 0 && sc_imp != 0 {
                        let cfi_fn: extern "C" fn(*mut c_void, *const c_char, isize) -> *mut c_void =
                            unsafe { core::mem::transmute(cfi_imp) };
                        let cue = cfi_fn(target_tv as *mut c_void, cfi_sel, row as isize);
                        if !cue.is_null() {
                            let sc_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                                unsafe { core::mem::transmute(sc_imp) };
                            sc_fn(target_tv as *mut c_void, sc_sel, cue);
                        }
                    }
                }
                WINDOW_FIRST_RESPONDER.lock()
                    .insert(nswin, target_tv);
                notify_table_selection_changed(target_tv, is_outline);
                dispatch_control_action(tbl.action, tbl.target, target_tv);
                // Also notify guest mouseUp: if implemented (e.g. CueListOutlineView refreshInspectorControllerWithCurrentlySelectedCues)
                let mu_sel = sel_register_name(c"mouseUp:".as_ptr());
                let mu_imp = resolve_macho_imp(target_tv as *mut c_void, mu_sel);
                if mu_imp != 0 {
                    let ev_ptr = CURRENT_EVENT.load(Ordering::Acquire) as *mut c_void;
                    let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                        unsafe { core::mem::transmute(mu_imp) };
                    f(target_tv as *mut c_void, mu_sel, ev_ptr);
                }
                // If user clicked a table cell hosting an NSPopUpButton (e.g. Audio Output Patch Device), open its menu
                if tbl.columns.len() >= 2 {
                    let total_cw: f64 = tbl
                        .columns
                        .iter()
                        .map(|(_, cw)| (*cw).max(12.0))
                        .sum::<f64>()
                        .max(1.0);
                    let avail_w = (tbl.w - 2.0).max(1.0);
                    let mut col_x = tbl.x + 1.0;
                    let mut clicked_col: Option<usize> = None;
                    for (ci, (_, cw)) in tbl.columns.iter().enumerate() {
                        let step = ((*cw).max(12.0) / total_cw) * avail_w;
                        if x >= col_x && x < col_x + step {
                            clicked_col = Some(ci);
                            break;
                        }
                        col_x += step;
                    }
                    if let Some(ci) = clicked_col {
                        let pop_opt = TABLE_CELL_POPUPS.lock().get(&(target_tv, row, ci)).copied();
                        if let Some(pop_view) = pop_opt {
                            let menu_opt = VIEW_MENUS.lock().get(&pop_view).copied()
                                .filter(|&mp| mp != 0);
                            if let (Some(menu_ptr), Some(wid)) = (menu_opt, win_id_for_window(nswin)) {
                                let inset = darwin_gui::x11_backend::window_top_inset(wid) as i32;
                                menubar::open_context_menu(
                                    nswin,
                                    wid,
                                    menu_ptr,
                                    x as i32,
                                    (h - cocoa_y) as i32 + inset,
                                    notify_menu_will_open,
                                    notify_menu_did_close,
                                );
                            }
                        }
                    }
                }
                mark_window_dirty(nswin);
                return true;
            }
        }
    }

    false
}
