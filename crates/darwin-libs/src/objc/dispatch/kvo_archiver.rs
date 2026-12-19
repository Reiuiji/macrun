use crate::objc::*;
use super::MsgArgs;

static HTTP_URL_RESPONSES: crate::StateMap<usize, i64> = crate::StateMap::new();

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
        "addObserver:forKeyPath:options:context:" => {
            if !self_obj.is_null() && !a1.is_null() {
                if let Some(kp) = cf::read_cf_string(a2 as *mut c_void) {
                    let entry = KvoObserver {
                        observer: a1 as usize,
                        key_path: kp.clone(),
                        context: a4,
                    };
                    KVO_OBSERVERS.lock()
                        .entry(self_obj as usize)
                        .or_default()
                        .push(entry.clone());
                    // NSKeyValueObservingOptionInitial == 0x4
                    if (a3 & 0x4) != 0 {
                        dispatch_kvo_notify(self_obj, &kp, &[entry]);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "removeObserver:forKeyPath:" | "removeObserver:forKeyPath:context:" => {
            let check_ctx = sname == "removeObserver:forKeyPath:context:";
            let kp = cf::read_cf_string(a2 as *mut c_void).unwrap_or_default();
            if let Some(list) = KVO_OBSERVERS.lock().get_mut(&(self_obj as usize))
            {
                list.retain(|o| {
                    !(o.observer == a1 as usize
                        && (kp.is_empty() || o.key_path == kp)
                        && (!check_ctx || o.context == a3))
                });
            }
            core::ptr::null_mut()
        }
        "willChangeValueForKey:" => core::ptr::null_mut(),
        "didChangeValueForKey:" => {
            if !self_obj.is_null() {
                if let Some(kp) = cf::read_cf_string(a1) {
                    notify_kvo_and_bindings(self_obj, &kp);
                }
            }
            core::ptr::null_mut()
        }
        "valueForKeyPath:" => {
            let kp = cf::read_cf_string(a1).unwrap_or_default();
            if kp == "@count" {
                let n = cf::cf_array_get_count(self_obj).max(0) as i64;
                return cf::cf_number_create(core::ptr::null(), 4, (&raw const n) as *const c_void);
            }
            if let Some((op, prop_key)) = kp.strip_prefix('@').and_then(|rest| rest.split_once('.')) {
                if matches!(op, "sum" | "max" | "min" | "avg") {
                    let count = cf::cf_array_get_count(self_obj).max(0) as usize;
                    let mut vals: Vec<f64> = Vec::with_capacity(count);
                    let mut all_int = true;
                    let cprop = std::ffi::CString::new(prop_key).ok();
                    let prop_sel = cprop.as_ref().map(|c| sel_register_name(c.as_ptr()));
                    let key_cf = cf::create_cf_string_from_str(prop_key);
                    for i in 0..count {
                        let elem = cf::cf_array_get_value_at_index(self_obj, i as isize) as *mut c_void;
                        if elem.is_null() {
                            continue;
                        }
                        let mut got = None;
                        if let Some(sel_p) = prop_sel {
                            if let Some((imp, ret_ch)) = lookup_imp_and_ret_type(elem, prop_key) {
                                if imp != 0 {
                                    if ret_ch == b'd' {
                                        let f: extern "C" fn(*mut c_void, *const c_char) -> f64 =
                                            unsafe { core::mem::transmute(imp) };
                                        got = Some((f(elem, sel_p), false));
                                    } else if ret_ch == b'f' {
                                        let f: extern "C" fn(*mut c_void, *const c_char) -> f32 =
                                            unsafe { core::mem::transmute(imp) };
                                        got = Some((f(elem, sel_p) as f64, false));
                                    } else if matches!(ret_ch, b'q' | b'i' | b'l' | b'Q' | b'I' | b'L' | b'c' | b'B') {
                                        let f: extern "C" fn(*mut c_void, *const c_char) -> isize =
                                            unsafe { core::mem::transmute(imp) };
                                        got = Some((f(elem, sel_p) as f64, true));
                                    }
                                }
                            }
                        }
                        if got.is_none() {
                            let v = kvc_value_for_key(elem, key_cf);
                            if let Some(n) = read_ns_number_f64(v) {
                                got = Some((n, n.fract().abs() < 1e-12));
                            }
                        }
                        if let Some((num, is_i)) = got {
                            vals.push(num);
                            if !is_i {
                                all_int = false;
                            }
                        }
                    }
                    cf::cf_release(key_cf);
                    let res = match op {
                        "sum" => vals.iter().sum::<f64>(),
                        "max" => vals.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                        "min" => vals.iter().copied().fold(f64::INFINITY, f64::min),
                        "avg" => {
                            all_int = false;
                            if vals.is_empty() { 0.0 } else { vals.iter().sum::<f64>() / (vals.len() as f64) }
                        }
                        _ => 0.0,
                    };
                    if all_int && res.is_finite() {
                        let iv = res.round() as i64;
                        return cf::cf_number_create(core::ptr::null(), 4, (&raw const iv) as *const c_void);
                    }
                    let fv = if res.is_finite() { res } else { 0.0 };
                    return cf::cf_number_create(core::ptr::null(), 6, (&raw const fv) as *const c_void);
                }
            }
            let mut cur = self_obj;
            for part in kp.split('.') {
                if cur.is_null() || part.is_empty() {
                    return core::ptr::null_mut();
                }
                let k = cf::create_cf_string_from_str(part);
                cur = kvc_value_for_key(cur, k);
            }
            cur
        }
        "setValue:forKey:" => {
            kvc_set_value_for_key(self_obj, a1, a2 as *mut c_void);
            core::ptr::null_mut()
        }
        "setValue:forKeyPath:" => {
            if !self_obj.is_null() {
                if let Some(kp) = cf::read_cf_string(a2 as *mut c_void) {
                    if let Some((prefix, last)) = kp.rsplit_once('.') {
                        let vkp_sel = sel_register_name(c"valueForKeyPath:".as_ptr());
                        let target = msg_send1(self_obj, vkp_sel, cf::create_cf_string_from_str(prefix));
                        if !target.is_null() {
                            let svk_sel = sel_register_name(c"setValue:forKey:".as_ptr());
                            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) =
                                unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                            f(target, svk_sel, a1, cf::create_cf_string_from_str(last));
                        }
                    } else {
                        let svk_sel = sel_register_name(c"setValue:forKey:".as_ptr());
                        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) =
                            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                        f(self_obj, svk_sel, a1, a2 as *mut c_void);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "predicateWithBlock:" => {
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            if !a1.is_null() {
                PREDICATE_BLOCKS.lock()
                    .insert(obj as usize, a1 as usize);
            }
            obj
        }
        "evaluateWithObject:" => {
            let blk = PREDICATE_BLOCKS.lock().get(&(self_obj as usize)).copied()
                .unwrap_or(0);
            if blk != 0 && is_valid_ptr(blk) {
                let inv = unsafe { *((blk + 16) as *const usize) };
                if inv != 0 {
                    let f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) -> u8 =
                        unsafe { core::mem::transmute(inv) };
                    return (f(blk as *mut c_void, a1, core::ptr::null_mut()) as usize) as *mut c_void;
                }
            }
            if let Some(ok) = super::foundation_ext_real::eval_format_predicate(self_obj, a1) {
                return (if ok { 1usize } else { 0usize }) as *mut c_void;
            }
            core::ptr::null_mut()
        }
        "filteredArrayUsingPredicate:" => {
            let out = cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null());
            if !self_obj.is_null() && !a1.is_null() {
                let n = cf::cf_array_get_count(self_obj).max(0);
                let eval_sel = sel_register_name(c"evaluateWithObject:".as_ptr());
                for i in 0..n {
                    let v = cf::cf_array_get_value_at_index(self_obj, i) as *mut c_void;
                    if (msg_send1(a1, eval_sel, v) as usize & 0xff) != 0 {
                        cf::cf_array_append_value(out, v as *const c_void);
                    }
                }
            }
            out
        }
        "conformsToProtocol:" => {
            fn valid_cstr_ptr(p: usize) -> bool {
                (0x10000..0x0000_7fff_ffff_ffff).contains(&p)
            }
            fn proto_name(p: usize) -> Option<&'static str> {
                if !is_valid_ptr(p) {
                    return None;
                }
                let name_ptr = unsafe { *((p + 8) as *const *const c_char) };
                if !valid_cstr_ptr(name_ptr as usize) {
                    return None;
                }
                unsafe { CStr::from_ptr(name_ptr) }.to_str().ok()
            }
            fn proto_list_matches(list_ptr: usize, target: &str, depth: u8) -> bool {
                if !is_valid_ptr(list_ptr) || depth > 8 {
                    return false;
                }
                let count = unsafe { *(list_ptr as *const usize) }.min(256);
                for i in 0..count {
                    let p = unsafe { *((list_ptr + 8 + i * 8) as *const usize) };
                    if proto_name(p) == Some(target) {
                        return true;
                    }
                    if is_valid_ptr(p) {
                        let sub = unsafe { *((p + 16) as *const usize) };
                        if sub != 0 && proto_list_matches(sub, target, depth + 1) {
                            return true;
                        }
                    }
                }
                false
            }
            let ok = if let Some(pname) = proto_name(a1 as usize) {
                let mut matched = matches!(
                    pname,
                    "NSCoding"
                        | "NSSecureCoding"
                        | "NSCopying"
                        | "NSMutableCopying"
                        | "NSObject"
                        | "NSKeyValueBindingCreation"
                        | "NSEditor"
                        | "NSEditorRegistration"
                        | "NSUserInterfaceItemIdentification"
                );
                if !matched && is_valid_ptr(self_obj as usize) {
                    let mut cls = unsafe { *(self_obj as *const *const MachOObjcClass) };
                    for _ in 0..32 {
                        if !is_valid_ptr(cls as usize) {
                            break;
                        }
                        if unsafe { (*cls).vtable as usize } != OBJC_CLASS_MAGIC {
                            let ro_ptr = unsafe { (((*cls).data as usize) & !7usize) as *const MachOClassRo };
                            if is_valid_ptr(ro_ptr as usize) {
                                let protos = unsafe { (*ro_ptr).base_protocols as usize };
                                if protos != 0 && proto_list_matches(protos, pname, 0) {
                                    matched = true;
                                    break;
                                }
                            }
                        }
                        let sup = unsafe { (*cls).superclass };
                        if sup.is_null() || sup == cls {
                            break;
                        }
                        cls = sup;
                    }
                }
                matched
            } else {
                false
            };
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "methodForSelector:" => {
            if !self_obj.is_null() && !a1.is_null() {
                let imp = resolve_macho_imp(self_obj, a1 as *const c_char);
                if imp != 0 {
                    return imp as *mut c_void;
                }
            }
            core::ptr::null_mut()
        }
        // --- Tier 2: NSUndoManager, NSDateFormatter, NSBundle ---
        "beginUndoGrouping" => {
            let mut g = UNDO_MANAGERS.lock();
            let st = g.entry(self_obj as usize).or_default();
            st.grouping_level += 1;
            core::ptr::null_mut()
        }
        "endUndoGrouping" => {
            if let Some(st) = UNDO_MANAGERS.lock().get_mut(&(self_obj as usize)) {
                st.grouping_level = st.grouping_level.saturating_sub(1);
            }
            core::ptr::null_mut()
        }
        "groupingLevel" => UNDO_MANAGERS.lock().get(&(self_obj as usize)).map(|st| st.grouping_level)
            .unwrap_or(0) as *mut c_void,
        "setGroupsByEvent:" => {
            let mut g = UNDO_MANAGERS.lock();
            let st = g.entry(self_obj as usize).or_default();
            st.groups_by_event = (a1 as usize & 0xff) != 0;
            core::ptr::null_mut()
        }
        "groupsByEvent" => {
            let b = UNDO_MANAGERS.lock().get(&(self_obj as usize)).map(|st| st.groups_by_event)
                .unwrap_or(true);
            (if b { 1usize } else { 0usize }) as *mut c_void
        }
        "setActionName:" => {
            let name = cf::read_cf_string(a1).unwrap_or_default();
            let mut g = UNDO_MANAGERS.lock();
            let st = g.entry(self_obj as usize).or_default();
            st.pending_name = name.clone();
            if let Some(last) = st.undo_stack.last_mut() {
                last.name = name;
            }
            core::ptr::null_mut()
        }
        "undoActionName" => {
            let name = UNDO_MANAGERS.lock().get(&(self_obj as usize)).and_then(|st| st.undo_stack.last().map(|a| a.name.clone()))
                .unwrap_or_default();
            cf::create_cf_string_from_str(&name)
        }
        "prepareWithInvocationTarget:" => {
            let proxy = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            UNDO_PROXIES
                .lock()
                .insert(proxy as usize, (self_obj as usize, a1 as usize));
            proxy
        }
        "registerUndoWithTarget:selector:object:" => {
            let mut g = UNDO_MANAGERS.lock();
            let st = g.entry(self_obj as usize).or_default();
            let name = st.pending_name.clone();
            let act = UndoAction {
                target: a1 as usize,
                selector: a2,
                arg: a3,
                name,
            };
            if st.undoing {
                st.redo_stack.push(act);
            } else {
                st.undo_stack.push(act);
                if !st.redoing {
                    st.redo_stack.clear();
                }
            }
            core::ptr::null_mut()
        }
        "canUndo" => {
            let ok = UNDO_MANAGERS.lock().get(&(self_obj as usize)).map(|st| !st.undo_stack.is_empty())
                .unwrap_or(false);
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "canRedo" => {
            let ok = UNDO_MANAGERS.lock().get(&(self_obj as usize)).map(|st| !st.redo_stack.is_empty())
                .unwrap_or(false);
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "undo" => {
            let (act, redo_len_before) = {
                let mut g = UNDO_MANAGERS.lock();
                if let Some(st) = g.get_mut(&(self_obj as usize)) {
                    let a = st.undo_stack.pop();
                    let rl = st.redo_stack.len();
                    if a.is_some() {
                        st.undoing = true;
                    }
                    (a, rl)
                } else {
                    (None, 0)
                }
            };
            if let Some(act) = act {
                if act.target != 0 && act.selector != 0 {
                    let _ = msg_send1(act.target as *mut c_void, act.selector as *const c_char, act.arg as *mut c_void);
                }
                if let Some(st) = UNDO_MANAGERS.lock().get_mut(&(self_obj as usize)) {
                    st.undoing = false;
                    if st.redo_stack.len() == redo_len_before {
                        st.redo_stack.push(act);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "redo" => {
            let (act, undo_len_before) = {
                let mut g = UNDO_MANAGERS.lock();
                if let Some(st) = g.get_mut(&(self_obj as usize)) {
                    let a = st.redo_stack.pop();
                    let ul = st.undo_stack.len();
                    if a.is_some() {
                        st.redoing = true;
                    }
                    (a, ul)
                } else {
                    (None, 0)
                }
            };
            if let Some(act) = act {
                if act.target != 0 && act.selector != 0 {
                    let _ = msg_send1(act.target as *mut c_void, act.selector as *const c_char, act.arg as *mut c_void);
                }
                if let Some(st) = UNDO_MANAGERS.lock().get_mut(&(self_obj as usize)) {
                    st.redoing = false;
                    if st.undo_stack.len() == undo_len_before {
                        st.undo_stack.push(act);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "removeAllActions" | "removeAllActionsWithTarget:" => {
            if let Some(st) = UNDO_MANAGERS.lock().get_mut(&(self_obj as usize)) {
                if sname == "removeAllActions" {
                    st.undo_stack.clear();
                    st.redo_stack.clear();
                } else {
                    st.undo_stack.retain(|a| a.target != a1 as usize);
                    st.redo_stack.retain(|a| a.target != a1 as usize);
                }
            }
            core::ptr::null_mut()
        }
        "stringFromDate:" => {
            super::foundation_ext_real::format_date_for_formatter(self_obj, a1)
        }
        "bundleWithIdentifier:" => (&raw const NSBUNDLE_MAIN_SINGLETON) as *mut c_void,
        // --- Tier 3: NSLayoutConstraint Auto Layout & CALayer / CATransaction ---
        "constraintWithItem:attribute:relatedBy:toItem:attribute:multiplier:constant:" => {
            let sw: [usize; 4] = unsafe { core::mem::transmute(stack_rect) };
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            let mult = if xmm0.is_finite() && xmm0 != 0.0 { xmm0 } else { 1.0 };
            let constant = if xmm1.is_finite() { xmm1 } else { 0.0 };
            crate::layout::insert_constraint(
                obj as usize,
                crate::layout::ConstraintSpec {
                    holder: 0,
                    first_item: a1 as usize,
                    first_attr: a2 as isize,
                    relation: a3 as isize,
                    second_item: a4,
                    second_attr: sw[0] as isize,
                    multiplier: mult,
                    constant,
                    priority: 1000.0,
                    active: false,
                },
            );
            LAYOUT_CONSTRAINTS.lock()
                .insert(
                    obj as usize,
                    LayoutConstraintSpec {
                        first_item: a1 as usize,
                        first_attr: a2 as isize,
                        relation: a3 as isize,
                        second_item: a4,
                        second_attr: sw[0] as isize,
                        multiplier: mult,
                        constant,
                        active: false,
                    },
                );
            obj
        }
        "activateConstraints:" | "deactivateConstraints:" => {
            let activate = sname == "activateConstraints:";
            if !a1.is_null() && cf::cf_get_type_id(a1) == cf::cf_array_get_type_id() {
                let n = cf::cf_array_get_count(a1).max(0);
                let mut ptrs = Vec::with_capacity(n as usize);
                {
                    let mut g = LAYOUT_CONSTRAINTS.lock();
                    let map = &mut *g;
                    for i in 0..n {
                        let p = cf::cf_array_get_value_at_index(a1, i) as usize;
                        let _ = crate::layout::set_constraint_active(p, activate);
                        if let Some(c) = map.get_mut(&p) {
                            c.active = activate;
                            ptrs.push(p);
                        }
                    }
                }
                if activate && !ptrs.is_empty() {
                    let mut containers = HashSet::new();
                    for &p in &ptrs {
                        if let Some(cs) = crate::layout::get_constraint(p) {
                            if cs.holder != 0 {
                                containers.insert(cs.holder);
                            } else if let Some(sup) = VIEW_TO_SUPER.lock().get(&cs.first_item).copied()
                            {
                                containers.insert(sup);
                            }
                        }
                    }
                    if containers.is_empty() {
                        apply_active_layout_constraints(&ptrs);
                    } else {
                        for c in containers {
                            solve_container_layout(c);
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "setActive:" => {
            let act = (a1 as usize & 0xff) != 0;
            let mut ran = false;
            let cspec = crate::layout::set_constraint_active(self_obj as usize, act);
            if let Some(c) = LAYOUT_CONSTRAINTS.lock().get_mut(&(self_obj as usize)) {
                c.active = act;
                ran = act;
            }
            if ran || (act && cspec.is_some()) {
                let container = cspec.and_then(|cs| {
                    if cs.holder != 0 {
                        Some(cs.holder)
                    } else {
                        VIEW_TO_SUPER.lock().get(&cs.first_item).copied()
                    }
                });
                if let Some(c) = container {
                    solve_container_layout(c);
                } else {
                    apply_active_layout_constraints(&[self_obj as usize]);
                }
            }
            core::ptr::null_mut()
        }
        "setBackgroundColor:" | "setBorderColor:" => {
            let is_bg = sname == "setBackgroundColor:";
            let rgba = cg_color_to_rgba_f64(a1).map(|[r, g, b, a]| {
                [
                    (r.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (g.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (b.clamp(0.0, 1.0) * 255.0).round() as u8,
                    (a.clamp(0.0, 1.0) * 255.0).round() as u8,
                ]
            });
            let mut g = CA_LAYERS.lock();
            let st = g.entry(self_obj as usize).or_default();
            if is_bg {
                st.bg_rgba = rgba;
            } else {
                st.border_rgba = rgba;
            }
            core::ptr::null_mut()
        }
        "setBounds:" => {
            let r = sanitize_view_rect(stack_rect);
            let mut guard = WINDOW_FRAMES.lock();
            let entry = guard.entry(self_obj as usize).or_insert(r);
            entry.size = r.size;
            core::ptr::null_mut()
        }
        "setColors:" => {
            if !a1.is_null() {
                let n = cf::cf_array_get_count(a1).max(0);
                let mut cols = Vec::with_capacity(n as usize);
                for i in 0..n {
                    let c = cf::cf_array_get_value_at_index(a1, i);
                    if let Some(rgba) = cg_color_to_rgba_f64(c) {
                        cols.push(rgba);
                    }
                }
                CA_GRADIENT_COLORS.lock().insert(self_obj as usize, cols);
            }
            core::ptr::null_mut()
        }
        "setPath:" => {
            if let Some(old) = CA_SHAPE_PATHS.lock().remove(&(self_obj as usize)) {
                if old != 0 {
                    darwin_gui::coregraphics::cg_path_release(old as *mut c_void);
                }
            }
            if !a1.is_null() {
                let copied = darwin_gui::coregraphics::cg_path_create_copy(a1);
                if !copied.is_null() {
                    CA_SHAPE_PATHS.lock().insert(self_obj as usize, copied as usize);
                }
            }
            core::ptr::null_mut()
        }
        "setFillColor:" => {
            if let Some(rgba) = cg_color_to_rgba_f64(a1) {
                CA_SHAPE_FILL_COLORS.lock().insert(self_obj as usize, rgba);
            } else {
                CA_SHAPE_FILL_COLORS.lock().remove(&(self_obj as usize));
            }
            core::ptr::null_mut()
        }
        "setStrokeColor:" => {
            if let Some(rgba) = cg_color_to_rgba_f64(a1) {
                CA_SHAPE_STROKE_COLORS.lock().insert(self_obj as usize, rgba);
            } else {
                CA_SHAPE_STROKE_COLORS.lock().remove(&(self_obj as usize));
            }
            core::ptr::null_mut()
        }
        "renderInContext:" => {
            render_calayer_in_context(self_obj as usize, a1, true);
            core::ptr::null_mut()
        }
        "setCornerRadius:" => {
            let mut g = CA_LAYERS.lock();
            let st = g.entry(self_obj as usize).or_default();
            st.corner_radius = if xmm0.is_finite() { xmm0 } else { 0.0 };
            core::ptr::null_mut()
        }
        "setBorderWidth:" => {
            let mut g = CA_LAYERS.lock();
            let st = g.entry(self_obj as usize).or_default();
            st.border_width = if xmm0.is_finite() { xmm0 } else { 0.0 };
            core::ptr::null_mut()
        }
        "setOpacity:" => {
            let mut g = CA_LAYERS.lock();
            let st = g.entry(self_obj as usize).or_default();
            let bits = xmm0.to_bits();
            let v = if (bits >> 32) == 0 && bits != 0 {
                f32::from_bits(bits as u32) as f64
            } else {
                xmm0
            };
            st.opacity = if v.is_finite() { v } else { 1.0 };
            core::ptr::null_mut()
        }
        "addSublayer:" => {
            if !a1.is_null() {
                calayer_insert_sublayer(self_obj as usize, a1 as usize, None);
            }
            core::ptr::null_mut()
        }
        "insertSublayer:atIndex:" => {
            if !a1.is_null() {
                calayer_insert_sublayer(self_obj as usize, a1 as usize, Some(a2));
            }
            core::ptr::null_mut()
        }
        "removeFromSuperlayer" => {
            calayer_remove_from_superlayer(self_obj as usize);
            core::ptr::null_mut()
        }
        "superlayer" => CA_LAYERS
            .lock()
            .get(&(self_obj as usize))
            .map(|s| s.superlayer as *mut c_void)
            .unwrap_or(core::ptr::null_mut()),
        "sublayers" => {
            let subs = CA_LAYERS
                .lock()
                .get(&(self_obj as usize))
                .map(|s| s.sublayers.clone())
                .unwrap_or_default();
            let ptrs: Vec<*const c_void> = subs.iter().map(|&p| p as *const c_void).collect();
            cf::cf_array_create(core::ptr::null(), ptrs.as_ptr(), ptrs.len() as isize, core::ptr::null())
        }
        "masksToBounds" => {
            let m = CA_LAYERS
                .lock()
                .get(&(self_obj as usize))
                .is_some_and(|s| s.masks_to_bounds);
            (if m { 1usize } else { 0usize }) as *mut c_void
        }
        "setMasksToBounds:" => {
            CA_LAYERS
                .lock()
                .entry(self_obj as usize)
                .or_default()
                .masks_to_bounds = (a1 as usize & 0xff) != 0;
            core::ptr::null_mut()
        }
        "setShadowColor:" => {
            CA_LAYERS
                .lock()
                .entry(self_obj as usize)
                .or_default()
                .shadow_rgba = Some([0x00, 0x00, 0x00, 0x80]);
            core::ptr::null_mut()
        }
        "setShadowOpacity:" => {
            let bits = xmm0.to_bits();
            let v = if (bits >> 32) == 0 && bits != 0 {
                f32::from_bits(bits as u32) as f64
            } else {
                xmm0
            };
            CA_LAYERS
                .lock()
                .entry(self_obj as usize)
                .or_default()
                .shadow_opacity = if v.is_finite() { v.clamp(0.0, 1.0) } else { 0.0 };
            core::ptr::null_mut()
        }
        "setShadowRadius:" => {
            CA_LAYERS
                .lock()
                .entry(self_obj as usize)
                .or_default()
                .shadow_radius = if xmm0.is_finite() && xmm0 >= 0.0 { xmm0 } else { 3.0 };
            core::ptr::null_mut()
        }
        "animationWithKeyPath:" => {
            let anim = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_CABASICANIMATION) as *mut c_void);
            if !anim.is_null() {
                let kp = cf::read_cf_string(a1).unwrap_or_default();
                CA_ANIMATIONS.lock().insert(
                    anim as usize,
                    CaBasicAnimState {
                        key_path: kp,
                        ..Default::default()
                    },
                );
            }
            anim
        }
        "setFromValue:" => {
            if let Some(v) = read_ns_number_f64(a1) {
                CA_ANIMATIONS
                    .lock()
                    .entry(self_obj as usize)
                    .or_default()
                    .from_val = Some(v);
            }
            core::ptr::null_mut()
        }
        "fromValue" => {
            if let Some(v) = CA_ANIMATIONS.lock().get(&(self_obj as usize)).and_then(|a| a.from_val) {
                cf::cf_number_create(core::ptr::null(), 6, (&raw const v) as *const c_void)
            } else {
                core::ptr::null_mut()
            }
        }
        "setToValue:" => {
            if let Some(v) = read_ns_number_f64(a1) {
                CA_ANIMATIONS
                    .lock()
                    .entry(self_obj as usize)
                    .or_default()
                    .to_val = Some(v);
            }
            core::ptr::null_mut()
        }
        "toValue" => {
            if let Some(v) = CA_ANIMATIONS.lock().get(&(self_obj as usize)).and_then(|a| a.to_val) {
                cf::cf_number_create(core::ptr::null(), 6, (&raw const v) as *const c_void)
            } else {
                core::ptr::null_mut()
            }
        }
        "addAnimation:forKey:" => {
            if !a1.is_null() {
                let key = cf::read_cf_string(a2 as *const c_void)
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| format!("anim_{:x}", a1 as usize));
                let now = current_cf_absolute_time();
                CA_ANIMATIONS
                    .lock()
                    .entry(a1 as usize)
                    .or_default()
                    .start_time = now;
                LAYER_ANIMATIONS
                    .lock()
                    .entry(self_obj as usize)
                    .or_default()
                    .insert(key, a1 as usize);
                mark_layer_dirty(self_obj as usize);
            }
            core::ptr::null_mut()
        }
        "animationForKey:" => {
            if let Some(key) = cf::read_cf_string(a1) {
                LAYER_ANIMATIONS
                    .lock()
                    .get(&(self_obj as usize))
                    .and_then(|m| m.get(&key).copied())
                    .unwrap_or(0) as *mut c_void
            } else {
                core::ptr::null_mut()
            }
        }
        "removeAnimationForKey:" => {
            if let Some(key) = cf::read_cf_string(a1) {
                if let Some(m) = LAYER_ANIMATIONS.lock().get_mut(&(self_obj as usize)) {
                    m.remove(&key);
                }
            }
            core::ptr::null_mut()
        }
        "removeAllAnimations" => {
            LAYER_ANIMATIONS.lock().remove(&(self_obj as usize));
            core::ptr::null_mut()
        }
        "begin" | "setNeedsLayout" | "setNeedsLayout:" | "setNeedsUpdateConstraints:" => {
            core::ptr::null_mut()
        }
        "commit" => {
            if METAL_CMD_BUFFERS.with(|m| m.contains_key(&(self_obj as usize))) {
                metal_command_buffer_commit(self_obj);
            }
            core::ptr::null_mut()
        }
        "translatesAutoresizingMaskIntoConstraints" => {
            let v = crate::layout::get_view_layout_props(self_obj as usize).translates_autoresizing_mask;
            (if v { 1usize } else { 0usize }) as *mut c_void
        }
        "setTranslatesAutoresizingMaskIntoConstraints:" => {
            crate::layout::set_translates_autoresizing_mask(self_obj as usize, (a1 as usize & 0xff) != 0);
            core::ptr::null_mut()
        }
        "autoresizingMask" => {
            (crate::layout::get_view_layout_props(self_obj as usize).autoresizing_mask as usize) as *mut c_void
        }
        "setAutoresizingMask:" => {
            crate::layout::set_autoresizing_mask(self_obj as usize, a1 as u32);
            core::ptr::null_mut()
        }
        "autoresizesSubviews" => {
            let v = crate::layout::get_view_layout_props(self_obj as usize).autoresizes_subviews;
            (if v { 1usize } else { 0usize }) as *mut c_void
        }
        "setAutoresizesSubviews:" => {
            crate::layout::set_autoresizes_subviews(self_obj as usize, (a1 as usize & 0xff) != 0);
            core::ptr::null_mut()
        }
        "setConstant:" => {
            if let Some(c) = crate::layout::set_constraint_constant(self_obj as usize, xmm0) {
                if c.holder != 0 {
                    solve_container_layout(c.holder);
                }
            }
            core::ptr::null_mut()
        }
        "addConstraint:" => {
            if !a1.is_null() {
                crate::layout::attach_constraint_to_view(self_obj as usize, a1 as usize);
                solve_container_layout(self_obj as usize);
            }
            core::ptr::null_mut()
        }
        "addConstraints:" => {
            if !a1.is_null() && cf::cf_get_type_id(a1) == cf::cf_array_get_type_id() {
                let n = cf::cf_array_get_count(a1).max(0);
                for i in 0..n {
                    let p = cf::cf_array_get_value_at_index(a1, i) as usize;
                    if p != 0 {
                        crate::layout::attach_constraint_to_view(self_obj as usize, p);
                    }
                }
                solve_container_layout(self_obj as usize);
            }
            core::ptr::null_mut()
        }
        "removeConstraint:" => {
            if !a1.is_null() {
                crate::layout::detach_constraint_from_view(self_obj as usize, a1 as usize);
            }
            core::ptr::null_mut()
        }
        "removeConstraints:" => {
            if !a1.is_null() && cf::cf_get_type_id(a1) == cf::cf_array_get_type_id() {
                let n = cf::cf_array_get_count(a1).max(0);
                for i in 0..n {
                    let p = cf::cf_array_get_value_at_index(a1, i) as usize;
                    if p != 0 {
                        crate::layout::detach_constraint_from_view(self_obj as usize, p);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "constraints" => {
            let list = crate::layout::constraints_for_view(self_obj as usize);
            let ptrs: Vec<*const c_void> = list.into_iter().map(|p| p as *const c_void).collect();
            cf::cf_array_create(
                core::ptr::null(),
                ptrs.as_ptr(),
                ptrs.len() as isize,
                core::ptr::null(),
            )
        }
        "leadingAnchor" | "trailingAnchor" | "leftAnchor" | "rightAnchor"
        | "topAnchor" | "bottomAnchor" | "widthAnchor" | "heightAnchor"
        | "centerXAnchor" | "centerYAnchor" => {
            let attr = match sname {
                "leftAnchor" => crate::layout::ATTR_LEFT,
                "rightAnchor" => crate::layout::ATTR_RIGHT,
                "topAnchor" => crate::layout::ATTR_TOP,
                "bottomAnchor" => crate::layout::ATTR_BOTTOM,
                "leadingAnchor" => crate::layout::ATTR_LEADING,
                "trailingAnchor" => crate::layout::ATTR_TRAILING,
                "widthAnchor" => crate::layout::ATTR_WIDTH,
                "heightAnchor" => crate::layout::ATTR_HEIGHT,
                "centerXAnchor" => crate::layout::ATTR_CENTER_X,
                "centerYAnchor" => crate::layout::ATTR_CENTER_Y,
                _ => crate::layout::ATTR_NOT_AN_ATTRIBUTE,
            };
            let anchor = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            crate::layout::register_anchor(anchor as usize, self_obj as usize, attr);
            anchor
        }
        "constraintEqualToAnchor:"
        | "constraintEqualToAnchor:constant:"
        | "constraintEqualToAnchor:multiplier:"
        | "constraintEqualToAnchor:multiplier:constant:"
        | "constraintGreaterThanOrEqualToAnchor:"
        | "constraintGreaterThanOrEqualToAnchor:constant:"
        | "constraintLessThanOrEqualToAnchor:"
        | "constraintLessThanOrEqualToAnchor:constant:"
        | "constraintEqualToConstant:"
        | "constraintGreaterThanOrEqualToConstant:"
        | "constraintLessThanOrEqualToConstant:" => {
            let rel = if sname.contains("GreaterThanOrEqual") {
                crate::layout::REL_GREATER_THAN_OR_EQUAL
            } else if sname.contains("LessThanOrEqual") {
                crate::layout::REL_LESS_THAN_OR_EQUAL
            } else {
                crate::layout::REL_EQUAL
            };
            let a_self = crate::layout::get_anchor(self_obj as usize);
            let is_const_only = sname.ends_with("ToConstant:");
            let a_other = if is_const_only { None } else { crate::layout::get_anchor(a1 as usize) };
            let (mult, constant) = if is_const_only {
                (1.0, if xmm0.is_finite() { xmm0 } else { 0.0 })
            } else if sname.contains("multiplier:constant:") {
                (
                    if xmm0.is_finite() && xmm0 != 0.0 { xmm0 } else { 1.0 },
                    if xmm1.is_finite() { xmm1 } else { 0.0 },
                )
            } else if sname.contains("multiplier:") {
                (if xmm0.is_finite() && xmm0 != 0.0 { xmm0 } else { 1.0 }, 0.0)
            } else if sname.contains("constant:") {
                (1.0, if xmm0.is_finite() { xmm0 } else { 0.0 })
            } else {
                (1.0, 0.0)
            };
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            if let Some(first) = a_self {
                let second_item = a_other.map(|o| o.view).unwrap_or(0);
                let second_attr = a_other.map(|o| o.attr).unwrap_or(crate::layout::ATTR_NOT_AN_ATTRIBUTE);
                crate::layout::insert_constraint(
                    obj as usize,
                    crate::layout::ConstraintSpec {
                        holder: 0,
                        first_item: first.view,
                        first_attr: first.attr,
                        relation: rel,
                        second_item,
                        second_attr,
                        multiplier: mult,
                        constant,
                        priority: 1000.0,
                        active: false,
                    },
                );
                LAYOUT_CONSTRAINTS.lock()
                    .insert(
                        obj as usize,
                        LayoutConstraintSpec {
                            first_item: first.view,
                            first_attr: first.attr,
                            relation: rel,
                            second_item,
                            second_attr,
                            multiplier: mult,
                            constant,
                            active: false,
                        },
                    );
            }
            obj
        }
        "isVertical" => {
            let v = NIB_VIEW_META.lock().get(&(self_obj as usize))
                .is_some_and(|m| m.is_vertical);
            (if v { 1usize } else { 0usize }) as *mut c_void
        }
        "adjustSubviews" => {
            let sz = WINDOW_FRAMES.lock().get(&(self_obj as usize)).copied()
                .map(|r| r.size);
            if let Some(sz) = sz {
                let is_vert = NIB_VIEW_META.lock().get(&(self_obj as usize))
                    .is_some_and(|m| m.is_vertical);
                let children: Vec<usize> = VIEW_SUBVIEWS.lock().get(&(self_obj as usize)).cloned()
                    .unwrap_or_default();
                let visible: Vec<usize> = {
                    let h = VIEW_HIDDEN.lock();
                    children
                        .into_iter()
                        .filter(|c| !h.get(c).copied().unwrap_or(false))
                        .collect()
                };
                if !visible.is_empty() && sz.width > 1.0 && sz.height > 1.0 {
                    let mut updates = Vec::new();
                    {
                        let mut g = WINDOW_FRAMES.lock();
                        let map = &mut *g;
                        let n = visible.len();
                        let div = 1.0_f64;
                        if is_vert {
                            let avail = (sz.width - div * ((n.saturating_sub(1)) as f64)).max(1.0);
                            let total_cur: f64 = visible
                                .iter()
                                .map(|c| map.get(c).map(|r| r.size.width.max(1.0)).unwrap_or(avail / n as f64))
                                .sum();
                            let scale = if total_cur > 1.0 { avail / total_cur } else { 1.0 };
                            let mut cx = 0.0;
                            for (i, &ch) in visible.iter().enumerate() {
                                let old = map.get(&ch).copied().unwrap_or_default();
                                let cw = if i + 1 == n {
                                    (sz.width - cx).max(1.0)
                                } else {
                                    (old.size.width.max(1.0) * scale).max(1.0)
                                };
                                let nr = darwin_gui::coregraphics::CGRect {
                                    origin: darwin_gui::coregraphics::CGPoint { x: cx, y: 0.0 },
                                    size: darwin_gui::coregraphics::CGSize { width: cw, height: sz.height },
                                };
                                map.insert(ch, nr);
                                updates.push((ch, old.size, nr.size));
                                cx += cw + div;
                            }
                        } else {
                            let avail = (sz.height - div * ((n.saturating_sub(1)) as f64)).max(1.0);
                            let total_cur: f64 = visible
                                .iter()
                                .map(|c| map.get(c).map(|r| r.size.height.max(1.0)).unwrap_or(avail / n as f64))
                                .sum();
                            let scale = if total_cur > 1.0 { avail / total_cur } else { 1.0 };
                            let mut cy = 0.0;
                            for (i, &ch) in visible.iter().enumerate() {
                                let old = map.get(&ch).copied().unwrap_or_default();
                                let ch_h = if i + 1 == n {
                                    (sz.height - cy).max(1.0)
                                } else {
                                    (old.size.height.max(1.0) * scale).max(1.0)
                                };
                                let nr = darwin_gui::coregraphics::CGRect {
                                    origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: cy },
                                    size: darwin_gui::coregraphics::CGSize { width: sz.width, height: ch_h },
                                };
                                map.insert(ch, nr);
                                updates.push((ch, old.size, nr.size));
                                cy += ch_h + div;
                            }
                        }
                    }
                    for (ch, osz, nsz) in updates {
                        propagate_view_resize(ch, osz, nsz);
                    }
                }
            }
            core::ptr::null_mut()
        }
        // --- NSURL URLWithString: & URL components ---
        "URLWithString:" => cf::cf_url_create_with_string(core::ptr::null(), a1, core::ptr::null()),
        "scheme" => cf::cf_url_copy_scheme(self_obj),
        "host" => cf::cf_url_copy_host_name(self_obj),
        "port" => {
            let p = cf::cf_url_get_port_number(self_obj);
            if p >= 0 {
                let v = p as i64;
                cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
            } else {
                core::ptr::null_mut()
            }
        }
        "query" => cf::cf_url_copy_query_string(self_obj, core::ptr::null()),
        "fragment" => cf::cf_url_copy_fragment(self_obj, core::ptr::null()),
        "statusCode" => {
            HTTP_URL_RESPONSES
                .lock()
                .get(&(self_obj as usize))
                .copied()
                .unwrap_or(200) as usize as *mut c_void
        }
        // --- Tier 0: NSURLSession (backed by host libcurl.so.4) ---
        "sharedSession" | "sessionWithConfiguration:" => {
            objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void)
        }
        "dataTaskWithURL:completionHandler:" | "dataTaskWithRequest:completionHandler:" => {
            let url_str = if sname == "dataTaskWithRequest:completionHandler:" && !a1.is_null() {
                let u_obj = msg_send0(a1, c"URL");
                cf::read_cf_string(cf::cf_url_get_string(u_obj as *const c_void)).unwrap_or_default()
            } else if !a1.is_null() {
                cf::read_cf_string(cf::cf_url_get_string(a1 as *const c_void))
                    .or_else(|| cf::read_cf_string(a1 as *const c_void))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let copied_blk = if a2 != 0 {
                crate::dispatch::block_copy(a2 as *mut c_void) as usize
            } else {
                0
            };
            let task = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            URL_SESSION_TASKS.lock()
                .insert(
                    task as usize,
                    UrlSessionTaskSpec {
                        url: url_str,
                        completion_block: copied_blk,
                    },
                );
            task
        }
        "resume" => {
            let spec = URL_SESSION_TASKS.lock().remove(&(self_obj as usize));
            if let Some(spec) = spec {
                if !spec.url.is_empty() && spec.completion_block != 0 {
                    let blk = spec.completion_block;
                    let url = spec.url;
                    std::thread::spawn(move || {
                        crate::init_thread_tsd();
                        let res = crate::host_bridges::host_http_get(&url, 10);
                        let invoke = unsafe { *((blk + 16) as *const usize) };
                        if invoke != 0 {
                            let f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void, *mut c_void) =
                                unsafe { core::mem::transmute(invoke) };
                            if let Some((status, body)) = res {
                                let data = cf::cf_data_create(
                                    core::ptr::null(),
                                    body.as_ptr(),
                                    body.len() as isize,
                                );
                                let resp = objc_alloc(
                                    (&raw const crate::objc_extra::OBJC_CLASS_NSHTTPURLRESPONSE)
                                        as *mut c_void,
                                );
                                HTTP_URL_RESPONSES.lock().insert(resp as usize, status as i64);
                                f(blk as *mut c_void, data, resp, core::ptr::null_mut());
                            } else {
                                f(blk as *mut c_void, core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut());
                            }
                        }
                    });
                }
            }
            core::ptr::null_mut()
        }
        // --- Tier 1: NSImage decoding via ImageIO/libpng16/ICNS ---
        "initWithData:" => {
            if !a1.is_null() {
                let len = cf::cf_data_get_length(a1 as *const c_void).max(0) as usize;
                let ptr = cf::cf_data_get_byte_ptr(a1 as *const c_void);
                if !ptr.is_null() && len > 0 {
                    let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
                    if let Some((w, h, bgra)) = crate::host_bridges::decode_image_bytes(bytes) {
                        let cg = darwin_gui::coregraphics::cg_image_create_from_bgra(w, h, &bgra);
                        if !cg.is_null() {
                            NSIMAGE_CGIMAGES.lock().insert(self_obj as usize, cg as usize);
                            IMAGE_SIZES.lock().insert(
                                self_obj as usize,
                                darwin_gui::coregraphics::CGSize { width: w as f64, height: h as f64 },
                            );
                        }
                    }
                }
            }
            self_obj
        }
        "initWithContentsOfFile:" => {
            if let Some(path) = cf::read_cf_string(a1 as *const c_void) {
                if let Ok(bytes) = std::fs::read(&path) {
                    if let Some((w, h, bgra)) = crate::host_bridges::decode_image_bytes(&bytes) {
                        let cg = darwin_gui::coregraphics::cg_image_create_from_bgra(w, h, &bgra);
                        if !cg.is_null() {
                            NSIMAGE_CGIMAGES.lock().insert(self_obj as usize, cg as usize);
                            IMAGE_SIZES.lock().insert(
                                self_obj as usize,
                                darwin_gui::coregraphics::CGSize { width: w as f64, height: h as f64 },
                            );
                        }
                    }
                }
            }
            self_obj
        }
        "CGImageForProposedRect:context:hints:" => {
            NSIMAGE_CGIMAGES.lock().get(&(self_obj as usize)).copied()
                .unwrap_or(0) as *mut c_void
        }
        // --- Tier 3: NSTabView tab switching ---
        "addTabViewItem:" => {
            if !a1.is_null() {
                let was_empty = {
                    let mut g = TAB_VIEW_ITEMS.lock();
                    let items = g.entry(self_obj as usize).or_default();
                    let empty = items.is_empty();
                    if !items.contains(&(a1 as usize)) {
                        items.push(a1 as usize);
                    }
                    empty
                };
                if was_empty {
                    TAB_VIEW_SELECTED.lock().insert(self_obj as usize, 0);
                    if let Some(del) = WINDOW_DELEGATES.lock().get(&(self_obj as usize)).copied() {
                        if is_valid_ptr(del) {
                            let dsel = sel_register_name(c"tabView:didSelectTabViewItem:".as_ptr());
                            let imp = resolve_macho_imp(del as *mut c_void, dsel);
                            if imp != 0 {
                                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) =
                                    unsafe { core::mem::transmute(imp) };
                                f(del as *mut c_void, dsel, self_obj, a1);
                            }
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "tabViewItems" => {
            let items = TAB_VIEW_ITEMS.lock().get(&(self_obj as usize)).cloned()
                .unwrap_or_default();
            let ptrs: Vec<*const c_void> = items.into_iter().map(|p| p as *const c_void).collect();
            cf::cf_array_create(core::ptr::null(), ptrs.as_ptr(), ptrs.len() as isize, core::ptr::null())
        }
        "numberOfTabViewItems" => {
            let n = TAB_VIEW_ITEMS.lock().get(&(self_obj as usize)).map(|v| v.len())
                .unwrap_or(0);
            n as *mut c_void
        }
        "selectTabViewItemAtIndex:" => {
            let idx = a1 as usize;
            TAB_VIEW_SELECTED.lock().insert(self_obj as usize, idx);
            core::ptr::null_mut()
        }
        "selectTabViewItem:" => {
            let idx = TAB_VIEW_ITEMS.lock().get(&(self_obj as usize))
                .and_then(|v| v.iter().position(|&p| p == a1 as usize))
                .unwrap_or(0);
            TAB_VIEW_SELECTED.lock().insert(self_obj as usize, idx);
            core::ptr::null_mut()
        }
        "selectedTabViewItem" => {
            let idx = TAB_VIEW_SELECTED.lock().get(&(self_obj as usize)).copied()
                .unwrap_or(0);
            TAB_VIEW_ITEMS.lock().get(&(self_obj as usize))
                .and_then(|v| v.get(idx).copied())
                .unwrap_or(0) as *mut c_void
        }
        "indexOfTabViewItem:" => {
            let idx = TAB_VIEW_ITEMS.lock().get(&(self_obj as usize))
                .and_then(|v| v.iter().position(|&p| p == a1 as usize))
                .map(|i| i as isize)
                .unwrap_or(isize::MAX);
            idx as *mut c_void
        }
        "tabViewItemAtIndex:" => {
            TAB_VIEW_ITEMS
                .lock()
                .get(&(self_obj as usize))
                .and_then(|v| v.get(a1 as usize).copied())
                .unwrap_or(0) as *mut c_void
        }
        "removeTabViewItem:" => {
            if let Some(v) = TAB_VIEW_ITEMS.lock().get_mut(&(self_obj as usize)) {
                v.retain(|&p| p != a1 as usize);
            }
            core::ptr::null_mut()
        }
        "indexOfTabViewItemWithIdentifier:" => {
            let want = cf::read_cf_string(a1).unwrap_or_default();
            let items = TAB_VIEW_ITEMS
                .lock()
                .get(&(self_obj as usize))
                .cloned()
                .unwrap_or_default();
            let idx = items
                .iter()
                .position(|&p| {
                    VIEW_IDENTIFIERS
                        .lock()
                        .get(&p)
                        .is_some_and(|id| id == &want)
                })
                .map(|i| i as isize)
                .unwrap_or(isize::MAX);
            idx as *mut c_void
        }
        "initWithIdentifier:" => {
            if let Some(id) = cf::read_cf_string(a1) {
                VIEW_IDENTIFIERS.lock().insert(self_obj as usize, id);
            }
            self_obj
        }
        "initWithFrame:pullsDown:" => {
            let r = sanitize_view_rect(stack_rect);
            WINDOW_FRAMES.lock().insert(self_obj as usize, r);
            self_obj
        }
        "selectTabViewItemWithIdentifier:" => {
            let want = cf::read_cf_string(a1).unwrap_or_default();
            let items = TAB_VIEW_ITEMS
                .lock()
                .get(&(self_obj as usize))
                .cloned()
                .unwrap_or_default();
            if let Some(idx) = items.iter().position(|&p| {
                VIEW_IDENTIFIERS
                    .lock()
                    .get(&p)
                    .is_some_and(|id| id == &want)
            }) {
                TAB_VIEW_SELECTED.lock().insert(self_obj as usize, idx);
                let item_ptr = items[idx] as *mut c_void;
                if let Some(del) = WINDOW_DELEGATES.lock().get(&(self_obj as usize)).copied() {
                    if is_valid_ptr(del) {
                        let dsel = sel_register_name(c"tabView:didSelectTabViewItem:".as_ptr());
                        let imp = resolve_macho_imp(del as *mut c_void, dsel);
                        if imp != 0 {
                            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) =
                                unsafe { core::mem::transmute(imp) };
                            f(del as *mut c_void, dsel, self_obj, item_ptr);
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "firstItem" => LAYOUT_CONSTRAINTS
            .lock()
            .get(&(self_obj as usize))
            .map(|c| c.first_item as *mut c_void)
            .unwrap_or(core::ptr::null_mut()),
        "secondItem" => LAYOUT_CONSTRAINTS
            .lock()
            .get(&(self_obj as usize))
            .map(|c| c.second_item as *mut c_void)
            .unwrap_or(core::ptr::null_mut()),
        "firstAttribute" => LAYOUT_CONSTRAINTS
            .lock()
            .get(&(self_obj as usize))
            .map(|c| c.first_attr as usize as *mut c_void)
            .unwrap_or(core::ptr::null_mut()),
        "secondAttribute" => LAYOUT_CONSTRAINTS
            .lock()
            .get(&(self_obj as usize))
            .map(|c| c.second_attr as usize as *mut c_void)
            .unwrap_or(core::ptr::null_mut()),
        "relation" => LAYOUT_CONSTRAINTS
            .lock()
            .get(&(self_obj as usize))
            .map(|c| c.relation as usize as *mut c_void)
            .unwrap_or(core::ptr::null_mut()),
        // --- Opt-in Metal -> Vulkan MTLDevice & MTLTextureDescriptor methods ---
        "newCommandQueue"
        | "newBufferWithLength:options:"
        | "newTextureWithDescriptor:"
        | "newTextureWithDescriptor:iosurface:plane:"
        | "texture2DDescriptorWithPixelFormat:width:height:mipmapped:"
        | "newDefaultLibrary" => {
            objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void)
        }
        "supportsFamily:" => 1usize as *mut c_void,
        "device" => METAL_LAYERS
            .lock()
            .get(&(self_obj as usize))
            .map(|s| s.device as *mut c_void)
            .unwrap_or(core::ptr::null_mut()),
        "setDevice:" => {
            METAL_LAYERS
                .lock()
                .entry(self_obj as usize)
                .or_default()
                .device = a1 as usize;
            core::ptr::null_mut()
        }
        "setPixelFormat:" => {
            if objc_opt_is_kind_of_class(
                self_obj as *const c_void,
                (&raw const OBJC_CLASS_NSOPENGLVIEW) as *const c_void,
            ) != 0
                || OPENGL_PIXEL_FORMATS.lock().contains_key(&(a1 as usize))
            {
                if a1.is_null() {
                    NSOPENGLVIEW_PIXFMTS.lock().remove(&(self_obj as usize));
                } else {
                    NSOPENGLVIEW_PIXFMTS.lock().insert(self_obj as usize, a1 as usize);
                }
            } else {
                METAL_LAYERS
                    .lock()
                    .entry(self_obj as usize)
                    .or_default()
                    .pixel_format = a1 as usize;
            }
            core::ptr::null_mut()
        }
        "nextDrawable" => metal_layer_next_drawable(self_obj),
        "texture" => METAL_DRAWABLES
            .lock()
            .get(&(self_obj as usize))
            .map(|d| d.texture as *mut c_void)
            .unwrap_or(core::ptr::null_mut()),
        "present" => {
            metal_present_drawable(self_obj as usize);
            core::ptr::null_mut()
        }
        "commandBuffer" => {
            let cb = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            if !cb.is_null() {
                METAL_CMD_BUFFERS.lock().insert(
                    cb as usize,
                    MetalCommandBufferState {
                        _queue: self_obj as usize,
                        status: 0,
                        drawables: Vec::new(),
                        completed_handlers: Vec::new(),
                    },
                );
            }
            cb
        }
        "renderCommandEncoderWithDescriptor:" | "blitCommandEncoder" => {
            objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void)
        }
        "endEncoding" | "waitUntilCompleted" => core::ptr::null_mut(),
        "presentDrawable:" => {
            if !a1.is_null() {
                METAL_CMD_BUFFERS
                    .lock()
                    .entry(self_obj as usize)
                    .or_default()
                    .drawables
                    .push(a1 as usize);
            }
            core::ptr::null_mut()
        }
        "addCompletedHandler:" => {
            if !a1.is_null() {
                METAL_CMD_BUFFERS
                    .lock()
                    .entry(self_obj as usize)
                    .or_default()
                    .completed_handlers
                    .push(a1 as usize);
            }
            core::ptr::null_mut()
        }
        "status" => METAL_CMD_BUFFERS
            .lock()
            .get(&(self_obj as usize))
            .map(|s| s.status as *mut c_void)
            .unwrap_or(core::ptr::null_mut()),
        "loadRequest:" => core::ptr::null_mut(),
        "loadHTMLString:baseURL:" => {
            if let Some(html) = cf::read_cf_string(a1 as *const c_void) {
                WK_WEBVIEW_HTML.lock().insert(self_obj as usize, html);
            }
            core::ptr::null_mut()
        }
        "evaluateJavaScript:completionHandler:" => {
            if a2 != 0 && is_valid_ptr(a2) {
                let invoke = unsafe { *((a2 + 16) as *const usize) };
                if invoke != 0 {
                    let f: extern "C" fn(*mut c_void, *mut c_void, *mut c_void) = unsafe { core::mem::transmute(invoke) };
                    f(a2 as *mut c_void, core::ptr::null_mut(), core::ptr::null_mut());
                }
            }
            core::ptr::null_mut()
        }
        "lock" | "unlock" => core::ptr::null_mut(),
        "tryLock" => 1usize as *mut c_void,
        "makeObjectsPerformSelector:" | "makeObjectsPerformSelector:withObject:" => {
            let has_arg = sname == "makeObjectsPerformSelector:withObject:";
            let target_sel = a1 as *const c_char;
            if !self_obj.is_null() && !target_sel.is_null() {
                let mut items: Vec<*mut c_void> = Vec::new();
                let set_items = MUTABLE_SETS.lock().get(&(self_obj as usize)).cloned();
                if let Some(s) = set_items {
                    items = s.into_iter().map(|p| p as *mut c_void).collect();
                } else if cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                    let n = cf::cf_array_get_count(self_obj).max(0);
                    for i in 0..n {
                        items.push(cf::cf_array_get_value_at_index(self_obj, i) as *mut c_void);
                    }
                }
                for item in items {
                    if !item.is_null() {
                        if has_arg {
                            let _ = msg_send1(item, target_sel, a2 as *mut c_void);
                        } else {
                            let _ = msg_send0(item, unsafe { CStr::from_ptr(target_sel) });
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "archivedDataWithRootObject:" | "archivedDataWithRootObject:requiringSecureCoding:error:" => {
            if sname == "archivedDataWithRootObject:requiringSecureCoding:error:" && a3 != 0 {
                unsafe { *(a3 as *mut *mut c_void) = core::ptr::null_mut(); }
            }
            let archiver = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            ACTIVE_ARCHIVERS.lock()
                .insert(
                    archiver as usize,
                    ActiveArchiver {
                        nodes: Vec::new(),
                        stack: Vec::new(),
                        seen: HashMap::new(),
                    },
                );
            let root = keyed_archiver_encode_node(archiver as usize, a1);
            let st = ACTIVE_ARCHIVERS.lock().remove(&(archiver as usize));
            if let Some(st) = st {
                let aid = NEXT_ARCHIVE_ID.fetch_add(1, Ordering::Relaxed);
                KEYED_ARCHIVES.lock()
                    .insert(aid, KeyedArchive { root, nodes: st.nodes });
                let mut payload = [0u8; 16];
                payload[0..8].copy_from_slice(KEYED_ARCHIVE_MAGIC);
                payload[8..16].copy_from_slice(&aid.to_le_bytes());
                cf::cf_data_create(core::ptr::null(), payload.as_ptr(), payload.len() as isize)
            } else {
                core::ptr::null_mut()
            }
        }
        "unarchivedObjectOfClass:fromData:error:"
        | "unarchivedObjectOfClasses:fromData:error:"
        | "unarchiveObjectWithData:" => {
            let (data_ptr, err_out) = if sname == "unarchiveObjectWithData:" {
                (a1, 0usize)
            } else {
                (a2 as *mut c_void, a3)
            };
            if err_out != 0 {
                unsafe { *(err_out as *mut *mut c_void) = core::ptr::null_mut(); }
            }
            if data_ptr.is_null() {
                return core::ptr::null_mut();
            }
            let len = cf::cf_data_get_length(data_ptr);
            if len != 16 {
                return core::ptr::null_mut();
            }
            let p = cf::cf_data_get_byte_ptr(data_ptr);
            if p.is_null() {
                return core::ptr::null_mut();
            }
            let bytes = unsafe { core::slice::from_raw_parts(p, 16) };
            if &bytes[0..8] != KEYED_ARCHIVE_MAGIC {
                return core::ptr::null_mut();
            }
            let aid = u64::from_le_bytes(bytes[8..16].try_into().unwrap());
            let archive = KEYED_ARCHIVES.lock().get(&aid).cloned();
            let Some(archive) = archive else {
                return core::ptr::null_mut();
            };
            let root = archive.root;
            let unarchiver = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            ACTIVE_UNARCHIVERS.lock()
                .insert(
                    unarchiver as usize,
                    ActiveUnarchiver {
                        archive,
                        stack: Vec::new(),
                        decoded: HashMap::new(),
                    },
                );
            let obj = keyed_unarchiver_decode_node(unarchiver as usize, root);
            ACTIVE_UNARCHIVERS.lock().remove(&(unarchiver as usize));
            obj
        }
        "allowsKeyedCoding" | "requiresSecureCoding" => 1usize as *mut c_void,
        "encodeObject:forKey:" | "encodeConditionalObject:forKey:" => {
            let nid = keyed_archiver_encode_node(self_obj as usize, a1);
            keyed_archiver_set_field(self_obj as usize, a2 as *mut c_void, ArchivedVal::Obj(nid));
            core::ptr::null_mut()
        }
        "encodeBool:forKey:" => {
            keyed_archiver_set_field(
                self_obj as usize,
                a2 as *mut c_void,
                ArchivedVal::Bool((a1 as usize & 0xff) != 0),
            );
            core::ptr::null_mut()
        }
        "encodeInteger:forKey:" | "encodeInt:forKey:" | "encodeInt32:forKey:" | "encodeInt64:forKey:" => {
            keyed_archiver_set_field(
                self_obj as usize,
                a2 as *mut c_void,
                ArchivedVal::Int(a1 as isize as i64),
            );
            core::ptr::null_mut()
        }
        "encodeDouble:forKey:" => {
            // System V AMD64: double is in xmm0, key (NSString*) is in rdx (a1).
            keyed_archiver_set_field(self_obj as usize, a1, ArchivedVal::Double(xmm0));
            core::ptr::null_mut()
        }
        "encodeFloat:forKey:" => {
            let f = f32::from_bits(xmm0.to_bits() as u32) as f64;
            keyed_archiver_set_field(self_obj as usize, a1, ArchivedVal::Double(f));
            core::ptr::null_mut()
        }
        "encodeBytes:length:forKey:" => {
            let bytes = if !a1.is_null() && a2 > 0 {
                unsafe { core::slice::from_raw_parts(a1 as *const u8, a2).to_vec() }
            } else {
                Vec::new()
            };
            keyed_archiver_set_field(self_obj as usize, a3 as *mut c_void, ArchivedVal::Bytes(bytes));
            core::ptr::null_mut()
        }
        "containsValueForKey:" => {
            let has = keyed_unarchiver_get_field(self_obj as usize, a1).is_some();
            (if has { 1usize } else { 0usize }) as *mut c_void
        }
        "decodeObjectForKey:" | "decodeObjectOfClass:forKey:" | "decodeObjectOfClasses:forKey:" => {
            let key = if sname == "decodeObjectForKey:" { a1 } else { a2 as *mut c_void };
            match keyed_unarchiver_get_field(self_obj as usize, key) {
                Some(ArchivedVal::Obj(nid)) => keyed_unarchiver_decode_node(self_obj as usize, nid),
                _ => core::ptr::null_mut(),
            }
        }
        "decodeBoolForKey:" => {
            let b = match keyed_unarchiver_get_field(self_obj as usize, a1) {
                Some(ArchivedVal::Bool(b)) => b,
                Some(ArchivedVal::Int(i)) => i != 0,
                _ => false,
            };
            (if b { 1usize } else { 0usize }) as *mut c_void
        }
        "decodeIntegerForKey:" | "decodeIntForKey:" | "decodeInt32ForKey:" | "decodeInt64ForKey:" => {
            let i = match keyed_unarchiver_get_field(self_obj as usize, a1) {
                Some(ArchivedVal::Int(i)) => i,
                Some(ArchivedVal::Bool(b)) => if b { 1 } else { 0 },
                Some(ArchivedVal::Double(d)) => d as i64,
                _ => 0,
            };
            (i as isize as usize) as *mut c_void
        }
        "decodeBytesForKey:returnedLength:" => {
            if let Some(ArchivedVal::Bytes(bytes)) = keyed_unarchiver_get_field(self_obj as usize, a1) {
                if a2 != 0 {
                    unsafe { *(a2 as *mut usize) = bytes.len(); }
                }
                if bytes.is_empty() {
                    return core::ptr::null_mut();
                }
                let data = cf::cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize);
                cf::cf_data_get_byte_ptr(data) as *mut c_void
            } else {
                if a2 != 0 {
                    unsafe { *(a2 as *mut usize) = 0; }
                }
                core::ptr::null_mut()
            }
        }
        "initRequiringSecureCoding:" => {
            if !self_obj.is_null() {
                ACTIVE_ARCHIVERS.lock()
                    .insert(
                        self_obj as usize,
                        ActiveArchiver {
                            nodes: vec![ArchivedNode::Custom {
                                class_ptr: 0,
                                fields: HashMap::new(),
                            }],
                            stack: vec![0],
                            seen: HashMap::new(),
                        },
                    );
            }
            self_obj
        }
        _ => {
            *handled = false;
            core::ptr::null_mut()
        }
    }
}

pub(super) const SELECTORS: &[&str] = &[
    "addObserver:forKeyPath:options:context:",
    "removeObserver:forKeyPath:",
    "removeObserver:forKeyPath:context:",
    "willChangeValueForKey:",
    "didChangeValueForKey:",
    "valueForKeyPath:",
    "setValue:forKey:",
    "setValue:forKeyPath:",
    "predicateWithBlock:",
    "evaluateWithObject:",
    "filteredArrayUsingPredicate:",
    "conformsToProtocol:",
    "methodForSelector:",
    "beginUndoGrouping",
    "endUndoGrouping",
    "groupingLevel",
    "setGroupsByEvent:",
    "groupsByEvent",
    "setActionName:",
    "undoActionName",
    "prepareWithInvocationTarget:",
    "registerUndoWithTarget:selector:object:",
    "canUndo",
    "canRedo",
    "undo",
    "redo",
    "removeAllActions",
    "removeAllActionsWithTarget:",
    "stringFromDate:",
    "bundleWithIdentifier:",
    "constraintWithItem:attribute:relatedBy:toItem:attribute:multiplier:constant:",
    "activateConstraints:",
    "deactivateConstraints:",
    "setActive:",
    "setBackgroundColor:",
    "setBorderColor:",
    "setBounds:",
    "setColors:",
    "setPath:",
    "setFillColor:",
    "setStrokeColor:",
    "renderInContext:",
    "setCornerRadius:",
    "setBorderWidth:",
    "setOpacity:",
    "addSublayer:",
    "insertSublayer:atIndex:",
    "removeFromSuperlayer",
    "superlayer",
    "sublayers",
    "masksToBounds",
    "setMasksToBounds:",
    "setShadowColor:",
    "setShadowOpacity:",
    "setShadowRadius:",
    "animationWithKeyPath:",
    "setFromValue:",
    "fromValue",
    "setToValue:",
    "toValue",
    "addAnimation:forKey:",
    "animationForKey:",
    "removeAnimationForKey:",
    "removeAllAnimations",
    "begin",
    "commit",
    "setNeedsLayout",
    "setNeedsLayout:",
    "setNeedsUpdateConstraints:",
    "translatesAutoresizingMaskIntoConstraints",
    "setTranslatesAutoresizingMaskIntoConstraints:",
    "autoresizingMask",
    "setAutoresizingMask:",
    "autoresizesSubviews",
    "setAutoresizesSubviews:",
    "setConstant:",
    "addConstraint:",
    "addConstraints:",
    "removeConstraint:",
    "removeConstraints:",
    "constraints",
    "leadingAnchor",
    "trailingAnchor",
    "leftAnchor",
    "rightAnchor",
    "topAnchor",
    "bottomAnchor",
    "widthAnchor",
    "heightAnchor",
    "centerXAnchor",
    "centerYAnchor",
    "constraintEqualToAnchor:",
    "constraintEqualToAnchor:constant:",
    "constraintEqualToAnchor:multiplier:",
    "constraintEqualToAnchor:multiplier:constant:",
    "constraintGreaterThanOrEqualToAnchor:",
    "constraintGreaterThanOrEqualToAnchor:constant:",
    "constraintLessThanOrEqualToAnchor:",
    "constraintLessThanOrEqualToAnchor:constant:",
    "constraintEqualToConstant:",
    "constraintGreaterThanOrEqualToConstant:",
    "constraintLessThanOrEqualToConstant:",
    "isVertical",
    "adjustSubviews",
    "URLWithString:",
    "scheme",
    "host",
    "port",
    "query",
    "fragment",
    "statusCode",
    "sharedSession",
    "sessionWithConfiguration:",
    "dataTaskWithURL:completionHandler:",
    "dataTaskWithRequest:completionHandler:",
    "resume",
    "initWithData:",
    "initWithContentsOfFile:",
    "CGImageForProposedRect:context:hints:",
    "addTabViewItem:",
    "tabViewItems",
    "numberOfTabViewItems",
    "selectTabViewItemAtIndex:",
    "selectTabViewItem:",
    "selectedTabViewItem",
    "indexOfTabViewItem:",
    "tabViewItemAtIndex:",
    "removeTabViewItem:",
    "indexOfTabViewItemWithIdentifier:",
    "initWithIdentifier:",
    "initWithFrame:pullsDown:",
    "selectTabViewItemWithIdentifier:",
    "firstItem",
    "secondItem",
    "firstAttribute",
    "secondAttribute",
    "relation",
    "newCommandQueue",
    "newBufferWithLength:options:",
    "newTextureWithDescriptor:",
    "newTextureWithDescriptor:iosurface:plane:",
    "texture2DDescriptorWithPixelFormat:width:height:mipmapped:",
    "newDefaultLibrary",
    "supportsFamily:",
    "device",
    "setDevice:",
    "setPixelFormat:",
    "nextDrawable",
    "texture",
    "present",
    "commandBuffer",
    "renderCommandEncoderWithDescriptor:",
    "blitCommandEncoder",
    "endEncoding",
    "waitUntilCompleted",
    "presentDrawable:",
    "addCompletedHandler:",
    "status",
    "loadRequest:",
    "loadHTMLString:baseURL:",
    "evaluateJavaScript:completionHandler:",
    "lock",
    "unlock",
    "tryLock",
    "makeObjectsPerformSelector:",
    "makeObjectsPerformSelector:withObject:",
    "archivedDataWithRootObject:",
    "archivedDataWithRootObject:requiringSecureCoding:error:",
    "unarchivedObjectOfClass:fromData:error:",
    "unarchivedObjectOfClasses:fromData:error:",
    "unarchiveObjectWithData:",
    "allowsKeyedCoding",
    "requiresSecureCoding",
    "encodeObject:forKey:",
    "encodeConditionalObject:forKey:",
    "encodeBool:forKey:",
    "encodeInteger:forKey:",
    "encodeInt:forKey:",
    "encodeInt32:forKey:",
    "encodeInt64:forKey:",
    "encodeDouble:forKey:",
    "encodeFloat:forKey:",
    "encodeBytes:length:forKey:",
    "containsValueForKey:",
    "decodeObjectForKey:",
    "decodeObjectOfClass:forKey:",
    "decodeObjectOfClasses:forKey:",
    "decodeBoolForKey:",
    "decodeIntegerForKey:",
    "decodeIntForKey:",
    "decodeInt32ForKey:",
    "decodeInt64ForKey:",
    "decodeBytesForKey:returnedLength:",
    "initRequiringSecureCoding:",
];
