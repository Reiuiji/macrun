use crate::objc::*;
use super::MsgArgs;

fn table_column_x_and_width(tv: usize, col_i: usize) -> (f64, f64) {
    let cols = TABLE_COLUMN_OBJS.lock().get(&tv).cloned();
    if let Some(cols) = cols {
        if !cols.is_empty() {
            let mut x = 0.0;
            for (i, &(_, _, _, w)) in cols.iter().enumerate() {
                let cw = if w > 1.0 { w } else { 120.0 };
                if i == col_i {
                    return (x, cw);
                }
                x += cw;
            }
        }
    }
    let fallback_w = WINDOW_FRAMES
        .lock()
        .get(&tv)
        .map(|r| r.size.width)
        .filter(|&w| w > 1.0)
        .unwrap_or(240.0);
    (0.0, fallback_w)
}

fn mount_and_layout_table_cell(
    tv: usize,
    col_i: usize,
    row: usize,
    cell_addr: usize,
    col_x: f64,
    col_w: f64,
    row_h: f64,
) {
    if cell_addr == 0 {
        return;
    }
    TABLE_CACHED_CELL_VIEWS
        .lock()
        .insert((tv, col_i, row), cell_addr);
    VIEW_TABLE_ROW.lock().insert(cell_addr, row as isize);
    WINDOW_FRAMES.lock().insert(
        cell_addr,
        darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint {
                x: col_x,
                y: (row as f64) * row_h,
            },
            size: darwin_gui::coregraphics::CGSize {
                width: col_w.max(16.0),
                height: row_h.max(16.0),
            },
        },
    );
    let tv_win = VIEW_TO_WINDOW.lock().get(&tv).copied();
    let mut stack = vec![cell_addr];
    let mut seen = HashSet::new();
    while let Some(v) = stack.pop() {
        if !seen.insert(v) {
            continue;
        }
        VIEW_TABLE_ROW.lock().insert(v, row as isize);
        if let Some(w) = tv_win {
            VIEW_TO_WINDOW.lock().insert(v, w);
        }
        let is_pop = NIB_VIEW_META
            .lock()
            .get(&v)
            .is_some_and(|m| m.class_name.contains("PopUpButton"));
        if is_pop {
            TABLE_CELL_POPUPS.lock().insert((tv, row, col_i), v);
        }
        if let Some(kids) = VIEW_SUBVIEWS.lock().get(&v).cloned() {
            stack.extend(kids);
        }
    }
    solve_container_layout(cell_addr);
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
        "setIntValue:" | "setIntegerValue:" => {
            let v = if sname == "setIntValue:" {
                (a1 as usize as i32) as f64
            } else {
                (a1 as isize) as f64
            };
            set_control_numeric_value(self_obj, v);
            core::ptr::null_mut()
        }
        "buttonWithTitle:target:action:" | "checkboxWithTitle:target:action:" => {
            let is_cb = sname == "checkboxWithTitle:target:action:";
            let btn = objc_alloc((&raw const OBJC_CLASS_NSBUTTON) as *mut c_void);
            if !btn.is_null() {
                let title = cf::read_cf_string(a1).unwrap_or_default();
                NIB_VIEW_META.lock().insert(
                    btn as usize,
                    NibViewMeta {
                        kind: crate::nib::NibViewKind::Button,
                        class_name: "NSButton".to_string(),
                        title,
                        image_name: if is_cb { "checkbox".to_string() } else { String::new() },
                        bordered: !is_cb,
                        is_default: false,
                        is_vertical: false,
                        segments: Vec::new(),
                        columns: Vec::new(),
                        font_size: 13.0,
                        alignment: if is_cb { 0 } else { 2 },
                        action: a3,
                        target: a2,
                    },
                );
            }
            btn
        }
        "labelWithString:" | "textFieldWithString:" => {
            let is_label = sname == "labelWithString:";
            let tf = objc_alloc((&raw const OBJC_CLASS_NSTEXTFIELD) as *mut c_void);
            if !tf.is_null() {
                let title = cf::read_cf_string(a1).unwrap_or_default();
                NIB_VIEW_META.lock().insert(
                    tf as usize,
                    NibViewMeta {
                        kind: if is_label {
                            crate::nib::NibViewKind::Label
                        } else {
                            crate::nib::NibViewKind::TextField
                        },
                        class_name: "NSTextField".to_string(),
                        title,
                        image_name: String::new(),
                        bordered: !is_label,
                        is_default: false,
                        is_vertical: false,
                        segments: Vec::new(),
                        columns: Vec::new(),
                        font_size: 13.0,
                        alignment: 0,
                        action: 0,
                        target: 0,
                    },
                );
            }
            tf
        }
        "setTitle:" => {
            let title = cf::read_cf_string(a1).unwrap_or_default();
            if is_ns_menu(self_obj) {
                menubar::set_menu_title(self_obj as usize, &title);
            } else if is_ns_menu_item(self_obj) {
                menubar::set_item_title(self_obj as usize, &title);
            } else if ensure_file_panel_state(self_obj) {
                if let Some(st) = FILE_PANELS.lock().get_mut(&(self_obj as usize)) {
                    st.title = title;
                }
            } else if let Some(wid) = win_id_for_window(self_obj as usize) {
                WINDOW_TITLES.lock().insert(self_obj as usize, title.clone());
                darwin_gui::x11_backend::set_window_title(wid, &title);
                webkit::on_nswindow_set_title(self_obj as usize, &title);
            } else {
                {
                    let mut guard = NIB_VIEW_META.lock();
                    let map = &mut *guard;
                    let meta = map.entry(self_obj as usize).or_insert_with(|| NibViewMeta {
                        kind: crate::nib::NibViewKind::Button,
                        class_name: "NSButton".to_string(),
                        title: String::new(),
                        image_name: String::new(),
                        bordered: true,
                        is_default: false,
                        is_vertical: false,
                        segments: Vec::new(),
                        columns: Vec::new(),
                        font_size: 0.0,
                        alignment: 4,
                        action: 0,
                        target: 0,
                    });
                    meta.title = title;
                }
                if let Some(win) = VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied()
                {
                    mark_window_dirty(win);
                }
            }
            core::ptr::null_mut()
        }
        "setImage:" => {
            let img_name = NSIMAGE_NAMES.lock().get(&(a1 as usize)).cloned()
                .unwrap_or_default();
            if !img_name.is_empty() && !self_obj.is_null() && !is_ns_menu_item(self_obj) {
                let mut guard = NIB_VIEW_META.lock();
                let map = &mut *guard;
                let meta = map.entry(self_obj as usize).or_insert_with(|| NibViewMeta {
                    kind: crate::nib::NibViewKind::Button,
                    class_name: "NSButton".to_string(),
                    title: String::new(),
                    image_name: String::new(),
                    bordered: true,
                    is_default: false,
                    is_vertical: false,
                    segments: Vec::new(),
                    columns: Vec::new(),
                    font_size: 0.0,
                    alignment: 4,
                    action: 0,
                    target: 0,
                });
                meta.image_name = img_name;
                if let Some(win) = VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied()
                {
                    mark_window_dirty(win);
                }
            }
            core::ptr::null_mut()
        }
        "setToolTip:" | "setAccessibilityLabel:" => {
            if let Some(tip) = cf::read_cf_string(a1) {
                if !tip.is_empty() && !self_obj.is_null() {
                    VIEW_TOOLTIPS.lock()
                        .insert(self_obj as usize, tip.clone());
                    let mut guard = NIB_VIEW_META.lock();
                    let map = &mut *guard;
                    let meta = map.entry(self_obj as usize).or_insert_with(|| NibViewMeta {
                        kind: crate::nib::NibViewKind::Button,
                        class_name: "NSButton".to_string(),
                        title: String::new(),
                        image_name: String::new(),
                        bordered: true,
                        is_default: false,
                        is_vertical: false,
                        segments: Vec::new(),
                        columns: Vec::new(),
                        font_size: 0.0,
                        alignment: 4,
                        action: 0,
                        target: 0,
                    });
                    if meta.title.is_empty() {
                        meta.title = tip;
                    }
                }
            }
            core::ptr::null_mut()
        }
        "toolTip" | "accessibilityLabel" => {
            if let Some(tip) = VIEW_TOOLTIPS.lock().get(&(self_obj as usize)).cloned()
            {
                cf::create_cf_string_from_str(&tip)
            } else {
                core::ptr::null_mut()
            }
        }
        "stringValue" => {
            if XML_NODES.with(|m| m.contains_key(&(self_obj as usize))) {
                cf::create_cf_string_from_str(&xml_node_string_value(self_obj as usize))
            } else if let Some(t) =
                NIB_VIEW_META.lock().get(&(self_obj as usize)).map(|md| md.title.clone())
            {
                cf::create_cf_string_from_str(&t)
            } else if let Some(s) = ATTRIBUTED_STRINGS.lock().get(&(self_obj as usize)).cloned()
            {
                cf::create_cf_string_from_str(&s)
            } else if let Some(s) = cf::read_cf_string(self_obj) {
                cf::create_cf_string_from_str(&s)
            } else {
                let mut n: i64 = 0;
                if cf::cf_number_get_value(self_obj, 4, (&raw mut n) as *mut c_void) != 0 {
                    cf::create_cf_string_from_str(&n.to_string())
                } else {
                    let mut d: f64 = 0.0;
                    if cf::cf_number_get_value(self_obj, 13, (&raw mut d) as *mut c_void) != 0 {
                        cf::create_cf_string_from_str(&format!("{d}"))
                    } else {
                        cf::create_cf_string_from_str("")
                    }
                }
            }
        }
        "cell" => {
            let ctrl = self_obj as usize;
            let is_ctrl = NIB_VIEW_META.with(|m| m.contains_key(&ctrl));
            if !is_ctrl {
                core::ptr::null_mut()
            } else {
                let existing = CONTROL_CELLS.lock().get(&ctrl).copied();
                if let Some(cptr) = existing {
                    cptr as *mut c_void
                } else {
                    let cptr = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void) as usize;
                    CONTROL_CELLS.lock()
                        .insert(ctrl, cptr);
                    CELL_TO_CONTROL.lock()
                        .insert(cptr, ctrl);
                    cptr as *mut c_void
                }
            }
        }
        "controlView" => {
            let owner = CELL_TO_CONTROL.lock().get(&(self_obj as usize)).copied()
                .unwrap_or(0);
            owner as *mut c_void
        }
        "setStringValue:" | "setPlaceholderString:" | "setPlaceholderAttributedString:" | "setAttributedStringValue:" | "setObjectValue:" => {
            let sname_cur = sel_str(sel);
            let target_key = CELL_TO_CONTROL.lock().get(&(self_obj as usize)).copied()
                .unwrap_or(self_obj as usize);
            let is_placeholder_sel = sname_cur == "setPlaceholderString:" || sname_cur == "setPlaceholderAttributedString:";
            let val = if sname_cur == "setAttributedStringValue:" || sname_cur == "setPlaceholderAttributedString:" {
                ATTRIBUTED_STRINGS.lock().get(&(a1 as usize)).cloned()
                    .or_else(|| cf::read_cf_string(a1))
                    .unwrap_or_default()
            } else {
                cf::read_cf_string(a1).unwrap_or_else(|| {
                    ATTRIBUTED_STRINGS.lock().get(&(a1 as usize)).cloned()
                        .or_else(|| read_ns_number_f64(a1).map(|v| {
                            if v.fract() == 0.0 { format!("{}", v as i64) } else { format!("{v}") }
                        }))
                        .unwrap_or_default()
                })
            };
            let val = val.trim_end_matches('\0').to_string();

            if is_placeholder_sel {
                let mut ph = TEXT_PLACEHOLDERS.lock();
                let map = &mut *ph;
                if val.is_empty() {
                    map.remove(&target_key);
                } else {
                    map.insert(target_key, val.clone());
                }
            }
            {
                let mut guard = NIB_VIEW_META.lock();
                let map = &mut *guard;
                let meta = map.entry(target_key).or_insert_with(|| NibViewMeta {
                    kind: crate::nib::NibViewKind::Label,
                    class_name: "NSTextField".to_string(),
                    title: String::new(),
                    image_name: String::new(),
                    bordered: false,
                    is_default: false,
                    is_vertical: false,
                    segments: Vec::new(),
                    columns: Vec::new(),
                    font_size: 0.0,
                    alignment: 4,
                    action: 0,
                    target: 0,
                });
                if is_placeholder_sel {
                    if meta.kind != crate::nib::NibViewKind::TextField
                        && meta.kind != crate::nib::NibViewKind::TextView
                        && meta.title.is_empty()
                        && !val.is_empty()
                    {
                        meta.title = val.clone();
                    }
                } else if !val.is_empty() || sname_cur == "setStringValue:" {
                    meta.title = val.clone();
                }
            }
            if sname_cur == "setObjectValue:" {
                if a1.is_null() {
                    CELL_OBJECT_VALUES.lock().remove(&target_key);
                } else {
                    CELL_OBJECT_VALUES.lock().insert(target_key, a1 as usize);
                }
            }
            if sname_cur == "setStringValue:" || sname_cur == "setObjectValue:" {
                let bound_val = if a1.is_null() {
                    cf::create_cf_string_from_str(&val)
                } else {
                    a1
                };
                propagate_reverse_binding(target_key as *mut c_void, "value", bound_val);
            }
            if let Some(win) = VIEW_TO_WINDOW.lock().get(&target_key).copied()
            {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "objectValue" => {
            let target_key = CELL_TO_CONTROL
                .lock()
                .get(&(self_obj as usize))
                .copied()
                .unwrap_or(self_obj as usize);
            if let Some(obj) = CELL_OBJECT_VALUES.lock().get(&target_key).copied().filter(|&p| p != 0) {
                return obj as *mut c_void;
            }
            let s = NIB_VIEW_META
                .lock()
                .get(&target_key)
                .map(|m| m.title.clone())
                .unwrap_or_default();
            if s.is_empty() {
                core::ptr::null_mut()
            } else {
                cf::create_cf_string_from_str(&s)
            }
        }
        "backgroundStyle" => {
            let st = CELL_BACKGROUND_STYLE
                .lock()
                .get(&(self_obj as usize))
                .copied()
                .unwrap_or(0);
            st as usize as *mut c_void
        }
        "setBackgroundStyle:" => {
            CELL_BACKGROUND_STYLE
                .lock()
                .insert(self_obj as usize, a1 as isize);
            core::ptr::null_mut()
        }
        "isSelected" => {
            let sel = ROW_VIEW_SELECTED
                .lock()
                .get(&(self_obj as usize))
                .copied()
                .unwrap_or(false);
            (if sel { 1usize } else { 0usize }) as *mut c_void
        }
        "setSelected:" => {
            let sel = (a1 as usize & 0xff) != 0;
            ROW_VIEW_SELECTED.lock().insert(self_obj as usize, sel);
            core::ptr::null_mut()
        }
        "isEmphasized" => {
            let em = ROW_VIEW_EMPHASIZED
                .lock()
                .get(&(self_obj as usize))
                .copied()
                .unwrap_or(true);
            (if em { 1usize } else { 0usize }) as *mut c_void
        }
        "setEmphasized:" => {
            let em = (a1 as usize & 0xff) != 0;
            ROW_VIEW_EMPHASIZED.lock().insert(self_obj as usize, em);
            core::ptr::null_mut()
        }
        "isGroupRowStyle" => {
            let grp = ROW_VIEW_GROUP_STYLE
                .lock()
                .get(&(self_obj as usize))
                .copied()
                .unwrap_or(false);
            (if grp { 1usize } else { 0usize }) as *mut c_void
        }
        "setGroupRowStyle:" => {
            let grp = (a1 as usize & 0xff) != 0;
            ROW_VIEW_GROUP_STYLE.lock().insert(self_obj as usize, grp);
            core::ptr::null_mut()
        }
        "interiorBackgroundStyle" => {
            let sel = ROW_VIEW_SELECTED
                .lock()
                .get(&(self_obj as usize))
                .copied()
                .unwrap_or(false);
            (if sel { 1usize } else { 0usize }) as *mut c_void
        }
        "title" => {
            if is_ns_menu(self_obj) {
                let t = menubar::menu_title(self_obj as usize);
                cf::create_cf_string_from_str(&t)
            } else if is_ns_menu_item(self_obj) {
                let t = menubar::item_title(self_obj as usize);
                cf::create_cf_string_from_str(&t)
            } else if let Some(t) = NIB_VIEW_META
                .lock()
                .get(&(self_obj as usize))
                .map(|m| m.title.clone())
                .filter(|s| !s.is_empty())
            {
                cf::create_cf_string_from_str(&t)
            } else if let Some(t) = WINDOW_TITLES
                .lock()
                .get(&(self_obj as usize))
                .cloned()
                .filter(|s| !s.is_empty())
            {
                cf::create_cf_string_from_str(&t)
            } else {
                empty_cf_string()
            }
        }
        "setContentView:" => {
            let old_cv = WINDOW_VIEWS.lock()
                .insert(self_obj as usize, a1 as usize);
            if let Some(prev) = old_cv {
                if prev != 0 && prev != a1 as usize {
                    detach_subtree_from_window(prev);
                }
            }
            if !a1.is_null() {
                let win_frame_opt = WINDOW_FRAMES.lock().get(&(self_obj as usize)).copied();
                if let Some(wf) = win_frame_opt {
                    WINDOW_FRAMES.lock()
                        .insert(
                            a1 as usize,
                            darwin_gui::coregraphics::CGRect {
                                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                                size: wf.size,
                            },
                        );
                }
                attach_subtree_to_window(a1 as usize, self_obj as usize);
            }
            let vis = WINDOW_VISIBLE.lock().get(&(self_obj as usize)).copied()
                == Some(true);
            if vis {
                mark_window_dirty(self_obj as usize);
            }
            core::ptr::null_mut()
        }
        "setDataSource:" => {
            TABLE_DATASOURCES.lock()
                .insert(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "dataSource" => TABLE_DATASOURCES.lock().get(&(self_obj as usize)).copied()
            .unwrap_or(0) as *mut c_void,
        "setIdentifier:" => {
            if let Some(id) = cf::read_cf_string(a1) {
                VIEW_IDENTIFIERS.lock()
                    .insert(self_obj as usize, id);
            }
            core::ptr::null_mut()
        }
        "identifier" => {
            if let Some(id) = VIEW_IDENTIFIERS.lock().get(&(self_obj as usize)).cloned()
            {
                cf::create_cf_string_from_str(&id)
            } else {
                core::ptr::null_mut()
            }
        }
        "setTextField:" => {
            CELL_TEXT_FIELDS.lock()
                .insert(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "textField" | "bigLabel" | "nameField" => CELL_TEXT_FIELDS.lock().get(&(self_obj as usize)).copied()
            .unwrap_or(0) as *mut c_void,
        "addItemWithTitle:" => {
            let title = cf::read_cf_string(a1).unwrap_or_default();
            let mut g = POPUP_ITEMS.lock();
            let list = g.entry(self_obj as usize).or_default();
            let first = list.is_empty();
            list.push((title.clone(), list.len() as isize));
            drop(g);
            if first && !title.is_empty() {
                POPUP_SELECTED.lock().insert(self_obj as usize, 0);
                if let Some(m) = NIB_VIEW_META.lock().get_mut(&(self_obj as usize)) {
                    m.title = title;
                }
            }
            core::ptr::null_mut()
        }
        "addItemsWithTitles:" => {
            if !a1.is_null() {
                let n = cf::cf_array_get_count(a1).max(0);
                let sel_add = sel_register_name(c"addItemWithTitle:".as_ptr());
                for i in 0..n {
                    let v = cf::cf_array_get_value_at_index(a1, i) as *mut c_void;
                    let _ = msg_send1(self_obj, sel_add, v);
                }
            }
            core::ptr::null_mut()
        }
        "selectItemAtIndex:" => {
            let idx = a1 as usize;
            let title = POPUP_ITEMS.lock().get(&(self_obj as usize))
                .and_then(|v| v.get(idx))
                .map(|(t, _)| t.clone())
                .or_else(|| {
                    let mp = VIEW_MENUS.lock().get(&(self_obj as usize)).copied()?;
                    let items = menubar::menu_items(mp);
                    items.get(idx).map(|&ip| menubar::item_title(ip))
                });
            if let Some(t) = title {
                POPUP_SELECTED.lock().insert(self_obj as usize, idx);
                if let Some(m) = NIB_VIEW_META.lock().get_mut(&(self_obj as usize)) {
                    m.title = t;
                }
                let idx_i64 = idx as i64;
                let idx_num =
                    cf::cf_number_create(core::ptr::null(), 4, (&raw const idx_i64) as *const c_void);
                propagate_reverse_binding(self_obj, "selectedIndex", idx_num);
            }
            core::ptr::null_mut()
        }
        "selectItem:" => {
            if !a1.is_null() {
                let want_ptr = a1 as usize;
                let t = menubar::item_title(want_ptr);
                if let Some(mp) = VIEW_MENUS.lock().get(&(self_obj as usize)).copied() {
                    let items = menubar::menu_items(mp);
                    if let Some(idx) = items.iter().position(|&ip| ip == want_ptr) {
                        POPUP_SELECTED.lock().insert(self_obj as usize, idx);
                    }
                }
                if !t.is_empty() {
                    if let Some(m) = NIB_VIEW_META.lock().get_mut(&(self_obj as usize)) {
                        m.title = t;
                    }
                }
            }
            core::ptr::null_mut()
        }
        "selectItemWithRepresentedObject:" => {
            let idx_sel = sel_register_name(c"indexOfItemWithRepresentedObject:".as_ptr());
            let idx = msg_send1(self_obj, idx_sel, a1) as isize;
            if idx >= 0 {
                let sel_at = sel_register_name(c"selectItemAtIndex:".as_ptr());
                let _ = msg_send1(self_obj, sel_at, idx as *mut c_void);
            }
            core::ptr::null_mut()
        }
        "selectItemWithTitle:" => {
            let want = cf::read_cf_string(a1).unwrap_or_default();
            let found = POPUP_ITEMS.lock().get(&(self_obj as usize))
                .and_then(|v| v.iter().position(|(t, _)| t == &want));
            if let Some(idx) = found {
                POPUP_SELECTED.lock().insert(self_obj as usize, idx);
                if let Some(m) = NIB_VIEW_META.lock().get_mut(&(self_obj as usize)) {
                    m.title = want;
                }
                propagate_reverse_binding(self_obj, "selectedValue", a1);
            }
            core::ptr::null_mut()
        }
        "selectItemWithTag:" => {
            let want = a1 as isize;
            let found = POPUP_ITEMS.lock().get(&(self_obj as usize))
                .and_then(|v| v.iter().enumerate().find(|(_, (_, tag))| *tag == want).map(|(i, (t, _))| (i, t.clone())));
            if let Some((idx, t)) = found {
                POPUP_SELECTED.lock().insert(self_obj as usize, idx);
                if let Some(m) = NIB_VIEW_META.lock().get_mut(&(self_obj as usize)) {
                    m.title = t;
                }
                let want_i64 = want as i64;
                let tag_num =
                    cf::cf_number_create(core::ptr::null(), 4, (&raw const want_i64) as *const c_void);
                propagate_reverse_binding(self_obj, "selectedTag", tag_num);
            }
            core::ptr::null_mut()
        }
        "indexOfSelectedItem" => {
            POPUP_SELECTED.lock().get(&(self_obj as usize)).copied()
                .unwrap_or(0) as *mut c_void
        }
        "selectedItem" => {
            let idx = POPUP_SELECTED.lock().get(&(self_obj as usize)).copied()
                .unwrap_or(0);
            let mp = VIEW_MENUS.lock().get(&(self_obj as usize)).copied()
                .unwrap_or(0);
            if mp != 0 {
                let items = menubar::menu_items(mp);
                items.get(idx).or_else(|| items.first()).copied().unwrap_or(0) as *mut c_void
            } else {
                core::ptr::null_mut()
            }
        }
        "rowForView:" => {
            let view_ptr = a1 as usize;
            let row = VIEW_TABLE_ROW.lock().get(&view_ptr).copied()
                .or_else(|| {
                    TABLE_CLICKED_ROW.lock().get(&(self_obj as usize)).copied()
                })
                .or_else(|| {
                    TABLE_SELECTED_ROW.lock().get(&(self_obj as usize)).copied()
                })
                .unwrap_or(-1);
            (row as usize) as *mut c_void
        }
        "titleOfSelectedItem" => {
            let idx = POPUP_SELECTED.lock().get(&(self_obj as usize)).copied()
                .unwrap_or(0);
            let t = POPUP_ITEMS.lock().get(&(self_obj as usize))
                .and_then(|v| v.get(idx))
                .map(|(t, _)| t.clone())
                .unwrap_or_default();
            cf::create_cf_string_from_str(&t)
        }
        "smallLabel" => CELL_SMALL_LABELS.lock().get(&(self_obj as usize)).copied()
            .unwrap_or(0) as *mut c_void,
        "setImageView:" => {
            CELL_IMAGE_VIEWS.lock()
                .insert(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "imageView" => CELL_IMAGE_VIEWS.lock().get(&(self_obj as usize)).copied()
            .unwrap_or(0) as *mut c_void,
        "numberOfRows" => TABLE_ROW_COUNT.lock().get(&(self_obj as usize)).copied()
            .unwrap_or(0) as *mut c_void,
        "clickedRow" => {
            let r = TABLE_CLICKED_ROW.lock().get(&(self_obj as usize)).copied()
                .or_else(|| {
                    TABLE_SELECTED_ROW.lock().get(&(self_obj as usize)).copied()
                })
                .unwrap_or(-1);
            r as *mut c_void
        }
        "selectedRow" => {
            let r = TABLE_SELECTED_ROW.lock().get(&(self_obj as usize)).copied()
                .unwrap_or(-1);
            (r as usize) as *mut c_void
        }
        "selectedRowIndexes" => {
            let existing = TABLE_SELECTED_INDEX_SETS.lock().get(&(self_obj as usize)).copied();
            if let Some(iset) = existing {
                iset as *mut c_void
            } else {
                let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
                let sel_row = TABLE_SELECTED_ROW.lock().get(&(self_obj as usize)).copied()
                    .unwrap_or(-1);
                let vals = if sel_row >= 0 { vec![sel_row as usize] } else { Vec::new() };
                INDEX_SETS.lock()
                    .insert(obj as usize, vals);
                obj
            }
        }
        "selectRowIndexes:byExtendingSelection:" => {
            let extend = (a2 & 0xff) != 0;
            let new_vals = INDEX_SETS.lock().get(&(a1 as usize)).cloned()
                .unwrap_or_default();
            let merged: Vec<usize> = if extend {
                let prev_iset = TABLE_SELECTED_INDEX_SETS.lock().get(&(self_obj as usize)).copied();
                let mut cur = prev_iset
                    .and_then(|p| INDEX_SETS.lock().get(&p).cloned())
                    .unwrap_or_default();
                for v in new_vals {
                    if let Err(pos) = cur.binary_search(&v) {
                        cur.insert(pos, v);
                    }
                }
                cur
            } else {
                new_vals
            };
            let first_row: isize = merged.first().map(|&r| r as isize).unwrap_or(-1);
            TABLE_SELECTED_ROW.lock()
                .insert(self_obj as usize, first_row);
            let iset = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            INDEX_SETS.lock()
                .insert(iset as usize, merged);
            TABLE_SELECTED_INDEX_SETS.lock()
                .insert(self_obj as usize, iset as usize);
            let depth = SELECT_ROW_DEPTH.with(|d| d.get());
            if depth < 3 {
                SELECT_ROW_DEPTH.with(|d| d.set(depth + 1));
                let is_outline = OUTLINE_ROW_ITEMS.with(|m| m.contains_key(&(self_obj as usize)))
                    || NIB_VIEW_META.lock().get(&(self_obj as usize))
                        .is_some_and(|md| md.class_name.contains("OutlineView"));
                notify_table_selection_changed(self_obj as usize, is_outline);
                if let Some(win) = VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied()
                {
                    mark_window_dirty(win);
                }
                SELECT_ROW_DEPTH.with(|d| d.set(depth));
            }
            core::ptr::null_mut()
        }
        "itemAtRow:" => {
            let row = a1 as usize;
            OUTLINE_ROW_ITEMS.lock().get(&(self_obj as usize))
                .and_then(|v| v.get(row).copied())
                .unwrap_or(0) as *mut c_void
        }
        "rowForItem:" => {
            let item = a1 as usize;
            let idx = OUTLINE_ROW_ITEMS.lock().get(&(self_obj as usize))
                .and_then(|v| v.iter().position(|&p| p == item))
                .map(|i| i as isize)
                .unwrap_or(-1);
            idx as *mut c_void
        }
        // --- Xcode 27.2 AppKit NSOutlineView.h / NSTableView.h contract methods ---
        "numberOfSelectedRows" => {
            let tv = self_obj as usize;
            let count = TABLE_SELECTED_INDEX_SETS.lock().get(&tv).copied()
                .and_then(|iset| INDEX_SETS.lock().get(&iset).map(|v| v.len()))
                .unwrap_or_else(|| {
                    let sr = TABLE_SELECTED_ROW.lock().get(&tv).copied()
                        .unwrap_or(-1);
                    if sr >= 0 { 1 } else { 0 }
                });
            count as *mut c_void
        }
        "isRowSelected:" => {
            let tv = self_obj as usize;
            let row = a1 as usize;
            let selected = TABLE_SELECTED_INDEX_SETS.lock().get(&tv).copied()
                .and_then(|iset| INDEX_SETS.lock().get(&iset).map(|v| v.contains(&row)))
                .unwrap_or_else(|| {
                    TABLE_SELECTED_ROW.lock().get(&tv).copied()
                        == Some(row as isize)
                });
            (if selected { 1usize } else { 0usize }) as *mut c_void
        }
        "deselectAll:" => {
            let tv = self_obj as usize;
            TABLE_SELECTED_ROW.lock().insert(tv, -1);
            let iset = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            INDEX_SETS.lock().insert(iset as usize, Vec::new());
            TABLE_SELECTED_INDEX_SETS.lock().insert(tv, iset as usize);
            if let Some(win) = VIEW_TO_WINDOW.lock().get(&tv).copied() {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "deselectRow:" => {
            let tv = self_obj as usize;
            let row = a1 as usize;
            let prev_iset = TABLE_SELECTED_INDEX_SETS.lock().get(&tv).copied();
            let mut cur = prev_iset
                .and_then(|p| INDEX_SETS.lock().get(&p).cloned())
                .unwrap_or_default();
            cur.retain(|&r| r != row);
            let first = cur.first().map(|&r| r as isize).unwrap_or(-1);
            TABLE_SELECTED_ROW.lock().insert(tv, first);
            let iset = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            INDEX_SETS.lock().insert(iset as usize, cur);
            TABLE_SELECTED_INDEX_SETS.lock().insert(tv, iset as usize);
            if let Some(win) = VIEW_TO_WINDOW.lock().get(&tv).copied() {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "levelForItem:" => {
            if a1.is_null() {
                return (-1isize as usize) as *mut c_void;
            }
            let lvl = OUTLINE_ITEM_LEVELS
                .lock()
                .get(&(self_obj as usize, a1 as usize))
                .copied()
                .unwrap_or(0);
            (lvl as usize) as *mut c_void
        }
        "levelForRow:" => {
            let tv = self_obj as usize;
            let row = a1 as usize;
            let item = OUTLINE_ROW_ITEMS
                .lock()
                .get(&tv)
                .and_then(|v| v.get(row).copied())
                .unwrap_or(0);
            if item == 0 {
                return (-1isize as usize) as *mut c_void;
            }
            let lvl = OUTLINE_ITEM_LEVELS
                .lock()
                .get(&(tv, item))
                .copied()
                .unwrap_or(0);
            (lvl as usize) as *mut c_void
        }
        "parentForItem:" => {
            if a1.is_null() {
                return core::ptr::null_mut();
            }
            OUTLINE_ITEM_PARENTS
                .lock()
                .get(&(self_obj as usize, a1 as usize))
                .copied()
                .unwrap_or(0) as *mut c_void
        }
        "childIndexForItem:" => {
            let item = a1 as usize;
            let idx = OUTLINE_ROW_ITEMS.lock().get(&(self_obj as usize))
                .and_then(|v| v.iter().position(|&p| p == item))
                .map(|i| i as isize)
                .unwrap_or(-1);
            idx as *mut c_void
        }
        "isItemExpanded:" => {
            let tv = self_obj as usize;
            let item = a1 as usize;
            let exp = OUTLINE_EXPANDED_ITEMS.lock().get(&tv)
                .is_some_and(|set| set.contains(&item));
            (if exp { 1usize } else { 0usize }) as *mut c_void
        }
        "expandItem:" | "expandItem:expandChildren:" => {
            let tv = self_obj as usize;
            let item = a1 as usize;
            if item != 0 {
                OUTLINE_EXPANDED_ITEMS.lock()
                    .entry(tv)
                    .or_default()
                    .insert(item);
                post_ns_notification("NSOutlineViewItemDidExpandNotification", self_obj);
                reload_outline_view_rows(tv);
                if let Some(win) = VIEW_TO_WINDOW.lock().get(&tv).copied() {
                    mark_window_dirty(win);
                }
            }
            core::ptr::null_mut()
        }
        "collapseItem:" | "collapseItem:collapseChildren:" => {
            let tv = self_obj as usize;
            let item = a1 as usize;
            if item != 0 {
                if let Some(set) = OUTLINE_EXPANDED_ITEMS.lock().get_mut(&tv) {
                    set.remove(&item);
                }
                post_ns_notification("NSOutlineViewItemDidCollapseNotification", self_obj);
                reload_outline_view_rows(tv);
                if let Some(win) = VIEW_TO_WINDOW.lock().get(&tv).copied() {
                    mark_window_dirty(win);
                }
            }
            core::ptr::null_mut()
        }
        "numberOfColumns" => {
            let col_len = TABLE_COLUMN_OBJS
                .lock()
                .get(&(self_obj as usize))
                .map(|v| v.len())
                .unwrap_or(0);
            let n = if col_len > 0 {
                col_len
            } else {
                NIB_VIEW_META
                    .lock()
                    .get(&(self_obj as usize))
                    .map(|md| md.columns.len())
                    .unwrap_or(0)
            };
            n.max(1) as *mut c_void
        }
        "addTableColumn:" => {
            if !a1.is_null() {
                let col_ptr = a1 as usize;
                let id = VIEW_IDENTIFIERS
                    .lock()
                    .get(&col_ptr)
                    .cloned()
                    .unwrap_or_default();
                let mut g = TABLE_COLUMN_OBJS.lock();
                let cols = g.entry(self_obj as usize).or_default();
                if !cols.iter().any(|(p, _, _, _)| *p == col_ptr) {
                    cols.push((col_ptr, id.clone(), id, 120.0));
                }
            }
            core::ptr::null_mut()
        }
        "removeTableColumn:" => {
            if let Some(cols) = TABLE_COLUMN_OBJS.lock().get_mut(&(self_obj as usize)) {
                cols.retain(|(p, _, _, _)| *p != a1 as usize);
            }
            core::ptr::null_mut()
        }
        "tableColumnWithIdentifier:" => {
            let want = cf::read_cf_string(a1).unwrap_or_default();
            TABLE_COLUMN_OBJS
                .lock()
                .get(&(self_obj as usize))
                .and_then(|cols| cols.iter().find(|(_, id, _, _)| id == &want).map(|(p, _, _, _)| *p))
                .unwrap_or(0) as *mut c_void
        }
        "scrollRowToVisible:" => {
            let y = ((a1 as isize).max(0) as f64) * 24.0;
            SCROLL_ORIGINS.lock().insert(self_obj as usize, (0.0, y));
            core::ptr::null_mut()
        }
        "outlineTableColumn" => TABLE_COLUMN_OBJS
            .lock()
            .get(&(self_obj as usize))
            .and_then(|cols| cols.first().map(|(p, _, _, _)| *p))
            .unwrap_or(0) as *mut c_void,
        "numberOfChildrenOfItem:" => {
            let ds = TABLE_DATASOURCES
                .lock()
                .get(&(self_obj as usize))
                .copied()
                .unwrap_or(0);
            if ds != 0 {
                let sel = sel_register_name(c"outlineView:numberOfChildrenOfItem:".as_ptr());
                let imp = resolve_macho_imp(ds as *mut c_void, sel);
                if imp != 0 {
                    let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> isize =
                        unsafe { core::mem::transmute(imp) };
                    return (f(ds as *mut c_void, sel, self_obj, a1) as usize) as *mut c_void;
                }
            }
            core::ptr::null_mut()
        }
        "child:ofItem:" => {
            let ds = TABLE_DATASOURCES
                .lock()
                .get(&(self_obj as usize))
                .copied()
                .unwrap_or(0);
            if ds != 0 {
                let sel = sel_register_name(c"outlineView:child:ofItem:".as_ptr());
                let imp = resolve_macho_imp(ds as *mut c_void, sel);
                if imp != 0 {
                    let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, isize, *mut c_void) -> *mut c_void =
                        unsafe { core::mem::transmute(imp) };
                    return f(ds as *mut c_void, sel, self_obj, a1 as isize, a2 as *mut c_void);
                }
            }
            core::ptr::null_mut()
        }
        "insertItemWithTitle:atIndex:" => {
            let t = cf::read_cf_string(a1).unwrap_or_default();
            let mut g = POPUP_ITEMS.lock();
            let items = g.entry(self_obj as usize).or_default();
            let idx = a2.min(items.len());
            items.insert(idx, (t, 0));
            core::ptr::null_mut()
        }
        "removeItemWithTitle:" => {
            let t = cf::read_cf_string(a1).unwrap_or_default();
            if let Some(items) = POPUP_ITEMS.lock().get_mut(&(self_obj as usize)) {
                items.retain(|(s, _)| s != &t);
            }
            core::ptr::null_mut()
        }
        "itemTitles" => {
            let titles: Vec<*const c_void> = POPUP_ITEMS
                .lock()
                .get(&(self_obj as usize))
                .map(|v| {
                    v.iter()
                        .map(|(s, _)| cf::create_cf_string_from_str(s) as *const c_void)
                        .collect()
                })
                .unwrap_or_default();
            cf::cf_array_create(
                core::ptr::null(),
                titles.as_ptr(),
                titles.len() as isize,
                core::ptr::null(),
            )
        }
        "itemTitleAtIndex:" => {
            let t = POPUP_ITEMS
                .lock()
                .get(&(self_obj as usize))
                .and_then(|v| v.get(a1 as usize).map(|(s, _)| s.clone()))
                .unwrap_or_default();
            cf::create_cf_string_from_str(&t)
        }
        "tableColumns" => {
            let existing: Option<Vec<*const c_void>> = TABLE_COLUMN_OBJS.lock().get(&(self_obj as usize))
                .map(|v| v.iter().map(|(p, _, _, _)| *p as *const c_void).collect());
            if let Some(cols) = existing {
                cf::cf_array_create(core::ptr::null(), cols.as_ptr(), cols.len() as isize, core::ptr::null())
            } else {
                let n = NIB_VIEW_META.lock().get(&(self_obj as usize)).map(|md| md.columns.len())
                    .unwrap_or(0);
                let mut cols: Vec<*const c_void> = Vec::with_capacity(n);
                for _ in 0..n {
                    cols.push(objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void) as *const c_void);
                }
                cf::cf_array_create(core::ptr::null(), cols.as_ptr(), cols.len() as isize, core::ptr::null())
            }
        }
        "columnWithIdentifier:" => {
            let id = cf::read_cf_string(a1).unwrap_or_default();
            let idx = TABLE_COLUMN_OBJS.lock().get(&(self_obj as usize))
                .and_then(|v| {
                    v.iter()
                        .position(|(_, cid, title, _)| cid == &id || title.eq_ignore_ascii_case(&id))
                })
                .or_else(|| {
                    NIB_VIEW_META.lock().get(&(self_obj as usize))
                        .and_then(|md| md.columns.iter().position(|(t, _)| t.eq_ignore_ascii_case(&id)))
                })
                .map(|i| i as isize)
                .unwrap_or(-1);
            idx as *mut c_void
        }
        "rowViewAtRow:makeIfNecessary:" => {
            let tv = self_obj as usize;
            let row = a1 as usize;
            let make = (a2 & 0xff) != 0;
            if let Some(&cached) = TABLE_CACHED_ROW_VIEWS.lock().get(&(tv, row)) {
                return cached as *mut c_void;
            }
            if !make {
                return core::ptr::null_mut();
            }
            let del = WINDOW_DELEGATES
                .lock()
                .get(&tv)
                .copied()
                .or_else(|| TABLE_DATASOURCES.lock().get(&tv).copied())
                .unwrap_or(0);
            let mut rv: *mut c_void = core::ptr::null_mut();
            if del != 0 {
                if let Some(item) = OUTLINE_ROW_ITEMS
                    .lock()
                    .get(&tv)
                    .and_then(|v| v.get(row).copied())
                    .filter(|&i| i != 0)
                {
                    let osel = sel_register_name(c"outlineView:rowViewForItem:".as_ptr());
                    let oimp = resolve_macho_imp(del as *mut c_void, osel);
                    if oimp != 0 {
                        let f: extern "C" fn(
                            *mut c_void,
                            *const c_char,
                            *mut c_void,
                            *mut c_void,
                        ) -> *mut c_void = unsafe { core::mem::transmute(oimp) };
                        rv = f(del as *mut c_void, osel, self_obj, item as *mut c_void);
                    }
                }
                if rv.is_null() {
                    let tsel = sel_register_name(c"tableView:rowViewForRow:".as_ptr());
                    let timp = resolve_macho_imp(del as *mut c_void, tsel);
                    if timp != 0 {
                        let f: extern "C" fn(
                            *mut c_void,
                            *const c_char,
                            *mut c_void,
                            isize,
                        ) -> *mut c_void = unsafe { core::mem::transmute(timp) };
                        rv = f(del as *mut c_void, tsel, self_obj, row as isize);
                    }
                }
            }
            if rv.is_null() {
                rv = objc_alloc(
                    (&raw const crate::objc_extra::OBJC_CLASS_NSTABLEROWVIEW) as *mut c_void,
                );
            }
            if !rv.is_null() {
                TABLE_CACHED_ROW_VIEWS.lock().insert((tv, row), rv as usize);
                VIEW_TABLE_ROW.lock().insert(rv as usize, row as isize);
            }
            rv
        }
        "viewAtColumn:row:makeIfNecessary:" => {
            let tv = self_obj as usize;
            let col = a1 as usize;
            let row = a2;
            let make = (a3 & 0xff) != 0;
            if let Some(&cached) = TABLE_CACHED_CELL_VIEWS.lock().get(&(tv, col, row)) {
                return cached as *mut c_void;
            }
            if !make {
                return core::ptr::null_mut();
            }
            let col_ptr = TABLE_COLUMN_OBJS
                .lock()
                .get(&tv)
                .and_then(|v| v.get(col).map(|(p, _, _, _)| *p))
                .unwrap_or(0) as *mut c_void;
            let del = WINDOW_DELEGATES
                .lock()
                .get(&tv)
                .copied()
                .or_else(|| TABLE_DATASOURCES.lock().get(&tv).copied())
                .unwrap_or(0);
            let mut cv: *mut c_void = core::ptr::null_mut();
            if del != 0 {
                if let Some(item) = OUTLINE_ROW_ITEMS
                    .lock()
                    .get(&tv)
                    .and_then(|v| v.get(row).copied())
                    .filter(|&i| i != 0)
                {
                    let osel =
                        sel_register_name(c"outlineView:viewForTableColumn:item:".as_ptr());
                    let oimp = resolve_macho_imp(del as *mut c_void, osel);
                    if oimp != 0 {
                        let f: extern "C" fn(
                            *mut c_void,
                            *const c_char,
                            *mut c_void,
                            *mut c_void,
                            *mut c_void,
                        ) -> *mut c_void = unsafe { core::mem::transmute(oimp) };
                        cv = f(
                            del as *mut c_void,
                            osel,
                            self_obj,
                            col_ptr,
                            item as *mut c_void,
                        );
                    }
                }
                if cv.is_null() {
                    let tsel = sel_register_name(c"tableView:viewForTableColumn:row:".as_ptr());
                    let timp = resolve_macho_imp(del as *mut c_void, tsel);
                    if timp != 0 {
                        let f: extern "C" fn(
                            *mut c_void,
                            *const c_char,
                            *mut c_void,
                            *mut c_void,
                            isize,
                        ) -> *mut c_void = unsafe { core::mem::transmute(timp) };
                        cv = f(del as *mut c_void, tsel, self_obj, col_ptr, row as isize);
                    }
                }
            }
            if cv.is_null() {
                cv = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
            }
            if !cv.is_null() {
                let (col_x, col_w) = table_column_x_and_width(tv, col);
                mount_and_layout_table_cell(tv, col, row, cv as usize, col_x, col_w, 24.0);
            }
            cv
        }
        "beginUpdates" => core::ptr::null_mut(),
        "endUpdates"
        | "noteNumberOfRowsChanged"
        | "reloadDataForRowIndexes:columnIndexes:"
        | "insertRowsAtIndexes:withAnimation:"
        | "removeRowsAtIndexes:withAnimation:"
        | "moveRowAtIndex:toIndex:" => {
            let tv = self_obj as usize;
            if !reload_outline_view_rows(tv) {
                let has_ds = TABLE_DATASOURCES.lock().get(&tv).copied()
                    .unwrap_or(0) != 0;
                if has_ds {
                    let _ = msg_send0(self_obj, c"reloadData");
                }
            }
            if let Some(win) = VIEW_TO_WINDOW.lock().get(&tv).copied() {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "reloadItem:" | "reloadItem:reloadChildren:" | "insertItemsAtIndexes:inParent:withAnimation:" | "removeItemsAtIndexes:inParent:withAnimation:" | "moveItemAtIndex:inParent:toIndex:inParent:" => {
            let tv = self_obj as usize;
            reload_outline_view_rows(tv);
            if let Some(win) = VIEW_TO_WINDOW.lock().get(&tv).copied()
            {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "font" => (&raw const OBJC_CLASS_NSFONT) as *mut c_void,
        "makeViewWithIdentifier:owner:" => {
            let id = cf::read_cf_string(a1).unwrap_or_default();
            if !id.is_empty() {
                let nib_bytes = TABLE_REGISTERED_NIBS
                    .lock()
                    .get(&(self_obj as usize, id.clone()))
                    .cloned();
                if let Some(bytes) = nib_bytes {
                    let (_, top_objs) =
                        instantiate_nib_archive_bytes(&bytes, a2 as *mut c_void, false);
                    let picked = top_objs
                        .iter()
                        .copied()
                        .find(|&p| {
                            VIEW_IDENTIFIERS
                                .lock()
                                .get(&(p as usize))
                                .is_some_and(|vid| vid == &id)
                        })
                        .or_else(|| {
                            top_objs.iter().copied().find(|&p| {
                                NIB_VIEW_META.with(|m| m.contains_key(&(p as usize)))
                                    || objc_opt_is_kind_of_class(
                                        p as *const c_void,
                                        (&raw const OBJC_CLASS_NSVIEW) as *const c_void,
                                    ) != 0
                            })
                        })
                        .or_else(|| top_objs.first().copied());
                    if let Some(cell) = picked {
                        let caddr = cell as usize;
                        VIEW_IDENTIFIERS
                            .lock()
                            .entry(caddr)
                            .or_insert_with(|| id.clone());
                        if !CELL_TEXT_FIELDS.with(|m| m.contains_key(&caddr)) {
                            let subs = VIEW_SUBVIEWS
                                .lock()
                                .get(&caddr)
                                .cloned()
                                .unwrap_or_default();
                            for sub in subs {
                                let is_tf = NIB_VIEW_META.lock().get(&sub).is_some_and(|m| {
                                    matches!(
                                        m.kind,
                                        crate::nib::NibViewKind::Label
                                            | crate::nib::NibViewKind::TextField
                                    )
                                });
                                if is_tf {
                                    CELL_TEXT_FIELDS.lock().insert(caddr, sub);
                                    break;
                                }
                            }
                        }
                        return cell;
                    }
                }
            }
            let mapped_cls_name = if id == "AuditionOutputCellView" {
                "AuditionCellView"
            } else {
                id.as_str()
            };
            let cell_cls = CString::new(mapped_cls_name)
                .ok()
                .map(|c| objc_look_up_class(c.as_ptr()) as *mut c_void)
                .filter(|p| !p.is_null())
                .unwrap_or_else(|| (&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
            let cell = objc_alloc(cell_cls);
            if !cell.is_null() {
                let tf = objc_alloc((&raw const OBJC_CLASS_NSTEXTFIELD) as *mut c_void);
                if !tf.is_null() {
                    NIB_VIEW_META.lock()
                        .insert(
                            tf as usize,
                            NibViewMeta {
                                kind: crate::nib::NibViewKind::Label,
                                class_name: "NSTextField".to_string(),
                                title: String::new(),
                                image_name: String::new(),
                                bordered: false,
                                is_default: false,
                                is_vertical: false,
                                segments: Vec::new(),
                                columns: Vec::new(),
                                font_size: 0.0,
                                alignment: 4,
                                action: 0,
                                target: 0,
                            },
                        );
                    CELL_TEXT_FIELDS.lock()
                        .insert(cell as usize, tf as usize);
                }
                let low_id = id.to_ascii_lowercase();
                if low_id.contains("device") || low_id.contains("popup") || low_id.contains("auditionoutput") || low_id.contains("interface") || (low_id.contains("type") && low_id.contains("cell")) {
                    let pop_cls = if low_id.contains("auditionoutput") {
                        let c = objc_look_up_class(c"AuditionPopUpButton".as_ptr()) as *mut c_void;
                        if !c.is_null() { c } else { (&raw const OBJC_CLASS_NSPOPUPBUTTON) as *mut c_void }
                    } else {
                        (&raw const OBJC_CLASS_NSPOPUPBUTTON) as *mut c_void
                    };
                    let pop = objc_alloc(pop_cls);
                    if !pop.is_null() {
                        let (pop_action, pop_target) = if low_id.contains("device") && a2 != 0 && is_valid_ptr(a2) {
                            let spd = sel_register_name(c"setPatchDevice:".as_ptr());
                            if resolve_macho_imp(a2 as *mut c_void, spd) != 0 {
                                (spd as usize, a2)
                            } else {
                                (0, 0)
                            }
                        } else {
                            (0, 0)
                        };
                        NIB_VIEW_META.lock()
                            .insert(
                                pop as usize,
                                NibViewMeta {
                                    kind: crate::nib::NibViewKind::Button,
                                    class_name: if low_id.contains("auditionoutput") { "AuditionPopUpButton".to_string() } else { "NSPopUpButton".to_string() },
                                    title: String::new(),
                                    image_name: String::new(),
                                    bordered: true,
                                    is_default: false,
                                    is_vertical: false,
                                    segments: Vec::new(),
                                    columns: Vec::new(),
                                    font_size: 0.0,
                                    alignment: 0,
                                    action: pop_action,
                                    target: pop_target,
                                },
                            );
                        let pmenu = objc_alloc((&raw const OBJC_CLASS_NSMENU) as *mut c_void);
                        if !pmenu.is_null() {
                            menubar::register_menu(pmenu as usize, "");
                            VIEW_MENUS.lock()
                                .insert(pop as usize, pmenu as usize);
                        }
                        add_subview_impl(cell as usize, pop as usize, None);
                        if low_id.contains("auditionoutput") {
                            let _ = msg_send1(cell, sel_register_name(c"setAuditionOutputPopupButton:".as_ptr()), pop);
                            if !tf.is_null() {
                                let _ = msg_send1(cell, sel_register_name(c"setPopupLabel:".as_ptr()), tf);
                            }
                            let edit_b = objc_alloc((&raw const OBJC_CLASS_NSBUTTON) as *mut c_void);
                            let mon_b = objc_alloc((&raw const OBJC_CLASS_NSBUTTON) as *mut c_void);
                            if !edit_b.is_null() {
                                let _ = msg_send1(cell, sel_register_name(c"setEditButton:".as_ptr()), edit_b);
                            }
                            if !mon_b.is_null() {
                                let _ = msg_send1(cell, sel_register_name(c"setOpenMonitorsButton:".as_ptr()), mon_b);
                            }
                        }
                    }
                }
                let sm = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
                if !sm.is_null() {
                    CELL_SMALL_LABELS.lock()
                        .insert(cell as usize, sm as usize);
                }
                if !id.is_empty() {
                    VIEW_IDENTIFIERS.lock()
                        .insert(cell as usize, id);
                }
            }
            cell
        }
        "reloadData" => {
            let tv = self_obj as usize;
            TABLE_CACHED_ROW_VIEWS
                .lock()
                .retain(|&(t, _), _| t != tv);
            TABLE_CACHED_CELL_VIEWS
                .lock()
                .retain(|&(t, _, _), _| t != tv);
            let _ = reload_outline_view_rows(tv);
            let ds = TABLE_DATASOURCES.lock().get(&tv).copied()
                .unwrap_or(0);
            let del = WINDOW_DELEGATES.lock().get(&tv).copied()
                .filter(|&d| d != 0)
                .unwrap_or(ds);
            if ds != 0 {
                let num_sel = sel_register_name(c"numberOfRowsInTableView:".as_ptr());
                let num_imp = resolve_macho_imp(ds as *mut c_void, num_sel);
                if num_imp != 0 {
                    let nf: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> isize =
                        unsafe { core::mem::transmute(num_imp) };
                    let count = nf(ds as *mut c_void, num_sel, self_obj).clamp(0, 64) as usize;
                    TABLE_ROW_COUNT.lock()
                        .insert(tv, count);
                    let mut rows_out = Vec::with_capacity(count);
                    let mut cell_rows_out: Vec<Vec<String>> = Vec::with_capacity(count);
                    let col_objs: Vec<usize> = TABLE_COLUMN_OBJS.lock().get(&tv)
                        .map(|v| v.iter().map(|(p, _, _, _)| *p).collect())
                        .unwrap_or_default();
                    let vft_sel = sel_register_name(c"tableView:viewForTableColumn:row:".as_ptr());
                    let vft_imp = if del != 0 {
                        resolve_macho_imp(del as *mut c_void, vft_sel)
                    } else {
                        0
                    };
                    let ov_sel = sel_register_name(c"tableView:objectValueForTableColumn:row:".as_ptr());
                    let ov_imp = resolve_macho_imp(ds as *mut c_void, ov_sel);
                    let extract_cell_text = |cell: *mut c_void| -> String {
                        if cell.is_null() {
                            return String::new();
                        }
                        let c_addr = cell as usize;
                        let subs_first: Vec<usize> = VIEW_SUBVIEWS.lock().get(&c_addr).cloned()
                            .unwrap_or_default();
                        for sub in &subs_first {
                            let is_pop = NIB_VIEW_META.lock().get(sub)
                                .is_some_and(|m| m.class_name.contains("PopUpButton"));
                            if is_pop {
                                if let Some(t) = NIB_VIEW_META.lock().get(sub).map(|m| m.title.clone())
                                    .filter(|s| !s.is_empty())
                                {
                                    return format!("{t}  ▾");
                                }
                                let sel_idx = POPUP_SELECTED.lock().get(sub).copied()
                                    .unwrap_or(0);
                                if let Some(mp) = VIEW_MENUS.lock().get(sub).copied()
                                    .filter(|&p| p != 0)
                                {
                                    let items = menubar::menu_items(mp);
                                    if let Some(&ip) = items.get(sel_idx).or_else(|| items.first()) {
                                        let t = menubar::item_title(ip);
                                        if !t.is_empty() {
                                            return format!("{t}  ▾");
                                        }
                                    }
                                }
                            }
                        }
                        let tf = CELL_TEXT_FIELDS.lock().get(&c_addr).copied()
                            .unwrap_or(0);
                        if tf != 0 {
                            if let Some(t) = NIB_VIEW_META.lock().get(&tf).map(|m| m.title.clone())
                                .filter(|s| !s.is_empty())
                            {
                                return t;
                            }
                        }
                        if let Some(t) = NIB_VIEW_META.lock().get(&c_addr).map(|m| m.title.clone())
                            .filter(|s| !s.is_empty())
                        {
                            return t;
                        }
                        let subs: Vec<usize> = VIEW_SUBVIEWS.lock().get(&c_addr).cloned()
                            .unwrap_or_default();
                        for sub in subs {
                            if let Some(t) = NIB_VIEW_META.lock().get(&sub).map(|m| m.title.clone())
                                .filter(|s| !s.is_empty())
                            {
                                return t;
                            }
                            let sel_idx = POPUP_SELECTED.lock().get(&sub).copied()
                                .unwrap_or(0);
                            if let Some(t) = POPUP_ITEMS.lock().get(&sub).and_then(|v| v.get(sel_idx)).map(|(s, _)| s.clone())
                                .filter(|s| !s.is_empty())
                            {
                                return t;
                            }
                            if let Some(mp) = VIEW_MENUS.lock().get(&sub).copied()
                                .filter(|&p| p != 0)
                            {
                                let items = menubar::menu_items(mp);
                                if let Some(&ip) = items.get(sel_idx).or_else(|| items.first()) {
                                    let t = menubar::item_title(ip);
                                    if !t.is_empty() {
                                        return t;
                                    }
                                }
                            }
                        }
                        String::new()
                    };
                    for row in 0..count {
                        let mut label = String::new();
                        let mut row_cols: Vec<String> = Vec::new();
                        if vft_imp != 0 {
                            let vf: extern "C" fn(
                                *mut c_void,
                                *const c_char,
                                *mut c_void,
                                *mut c_void,
                                isize,
                            ) -> *mut c_void = unsafe { core::mem::transmute(vft_imp) };
                            if col_objs.len() >= 2 {
                                for (col_i, &col_ptr) in col_objs.iter().enumerate() {
                                    let cell = vf(del as *mut c_void, vft_sel, self_obj, col_ptr as *mut c_void, row as isize);
                                    if !cell.is_null() {
                                        let (col_x, col_w) = table_column_x_and_width(tv, col_i);
                                        mount_and_layout_table_cell(tv, col_i, row, cell as usize, col_x, col_w, 24.0);
                                    }
                                    let txt = extract_cell_text(cell);
                                    if label.is_empty() && !txt.is_empty() {
                                        label = txt.clone();
                                    }
                                    row_cols.push(txt);
                                }
                            } else {
                                let col_arg = col_objs.first().copied().unwrap_or(0) as *mut c_void;
                                let cell = vf(del as *mut c_void, vft_sel, self_obj, col_arg, row as isize);
                                if !cell.is_null() {
                                    let (col_x, col_w) = table_column_x_and_width(tv, 0);
                                    mount_and_layout_table_cell(tv, 0, row, cell as usize, col_x, col_w, 24.0);
                                }
                                label = extract_cell_text(cell);
                                if !label.is_empty() {
                                    row_cols.push(label.clone());
                                }
                            }
                        } else if ov_imp != 0 {
                            let of: extern "C" fn(
                                *mut c_void,
                                *const c_char,
                                *mut c_void,
                                *mut c_void,
                                isize,
                            ) -> *mut c_void = unsafe { core::mem::transmute(ov_imp) };
                            if col_objs.len() >= 2 {
                                for &col_ptr in &col_objs {
                                    let val = of(ds as *mut c_void, ov_sel, self_obj, col_ptr as *mut c_void, row as isize);
                                    let txt = if !val.is_null() { cf::read_cf_string(val).unwrap_or_default() } else { String::new() };
                                    if label.is_empty() && !txt.is_empty() {
                                        label = txt.clone();
                                    }
                                    row_cols.push(txt);
                                }
                            } else {
                                let col_arg = col_objs.first().copied().unwrap_or(0) as *mut c_void;
                                let val = of(ds as *mut c_void, ov_sel, self_obj, col_arg, row as isize);
                                if !val.is_null() {
                                    label = cf::read_cf_string(val).unwrap_or_default();
                                }
                            }
                        }
                        rows_out.push(label);
                        cell_rows_out.push(row_cols);
                    }
                    TABLE_ROW_TEXTS.lock()
                        .insert(tv, rows_out);
                    TABLE_CELL_ROWS.lock()
                        .insert(tv, cell_rows_out);
                }
            }
            if let Some(win) = VIEW_TO_WINDOW.lock().get(&tv).copied()
            {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        _ => {
            *handled = false;
            core::ptr::null_mut()
        }
    }
}

pub(super) const SELECTORS: &[&str] = &[
    "setIntValue:",
    "setIntegerValue:",
    "buttonWithTitle:target:action:",
    "checkboxWithTitle:target:action:",
    "labelWithString:",
    "textFieldWithString:",
    "setTitle:",
    "setImage:",
    "setToolTip:",
    "setAccessibilityLabel:",
    "toolTip",
    "accessibilityLabel",
    "stringValue",
    "cell",
    "controlView",
    "setStringValue:",
    "setPlaceholderString:",
    "setPlaceholderAttributedString:",
    "setAttributedStringValue:",
    "setObjectValue:",
    "objectValue",
    "backgroundStyle",
    "setBackgroundStyle:",
    "isSelected",
    "setSelected:",
    "isEmphasized",
    "setEmphasized:",
    "isGroupRowStyle",
    "setGroupRowStyle:",
    "interiorBackgroundStyle",
    "title",
    "setContentView:",
    "setDataSource:",
    "dataSource",
    "setIdentifier:",
    "identifier",
    "setTextField:",
    "textField",
    "bigLabel",
    "nameField",
    "addItemWithTitle:",
    "addItemsWithTitles:",
    "selectItemAtIndex:",
    "selectItem:",
    "selectItemWithRepresentedObject:",
    "selectItemWithTitle:",
    "selectItemWithTag:",
    "indexOfSelectedItem",
    "selectedItem",
    "rowForView:",
    "titleOfSelectedItem",
    "smallLabel",
    "setImageView:",
    "imageView",
    "numberOfRows",
    "clickedRow",
    "selectedRow",
    "selectedRowIndexes",
    "selectRowIndexes:byExtendingSelection:",
    "itemAtRow:",
    "rowForItem:",
    "numberOfSelectedRows",
    "isRowSelected:",
    "deselectAll:",
    "deselectRow:",
    "levelForItem:",
    "levelForRow:",
    "parentForItem:",
    "childIndexForItem:",
    "isItemExpanded:",
    "expandItem:",
    "expandItem:expandChildren:",
    "collapseItem:",
    "collapseItem:collapseChildren:",
    "numberOfColumns",
    "addTableColumn:",
    "removeTableColumn:",
    "tableColumnWithIdentifier:",
    "scrollRowToVisible:",
    "outlineTableColumn",
    "numberOfChildrenOfItem:",
    "child:ofItem:",
    "insertItemWithTitle:atIndex:",
    "removeItemWithTitle:",
    "itemTitles",
    "itemTitleAtIndex:",
    "tableColumns",
    "columnWithIdentifier:",
    "rowViewAtRow:makeIfNecessary:",
    "viewAtColumn:row:makeIfNecessary:",
    "beginUpdates",
    "endUpdates",
    "noteNumberOfRowsChanged",
    "reloadDataForRowIndexes:columnIndexes:",
    "insertRowsAtIndexes:withAnimation:",
    "removeRowsAtIndexes:withAnimation:",
    "moveRowAtIndex:toIndex:",
    "reloadItem:",
    "reloadItem:reloadChildren:",
    "insertItemsAtIndexes:inParent:withAnimation:",
    "removeItemsAtIndexes:inParent:withAnimation:",
    "moveItemAtIndex:inParent:toIndex:inParent:",
    "font",
    "makeViewWithIdentifier:owner:",
    "reloadData",
];
