//! Cocoa Bindings (`NSKeyValueBindingCreation`), `NSController` / `NSObjectController` /
//! `NSArrayController` / `NSUserDefaultsController`, and `NSValueTransformer` runtime engine.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::objc) enum ControllerKind {
    Object,
    Array,
    Tree,
    UserDefaults,
}

#[derive(Clone)]
pub(in crate::objc) struct ObjectControllerState {
    pub(in crate::objc) kind: ControllerKind,
    pub(in crate::objc) content: usize,
    pub(in crate::objc) items: Vec<usize>,
    pub(in crate::objc) selection_indexes: Vec<usize>,
    pub(in crate::objc) editable: bool,
    pub(in crate::objc) avoids_empty_selection: bool,
    pub(in crate::objc) selects_inserted: bool,
    pub(in crate::objc) preserves_selection: bool,
    pub(in crate::objc) object_class_name: String,
    pub(in crate::objc) selection_proxy: usize,
    pub(in crate::objc) values_proxy: usize,
    pub(in crate::objc) initial_values: usize,
    pub(in crate::objc) filter_predicate: usize,
    pub(in crate::objc) sort_descriptors: Vec<usize>,
}

pub(in crate::objc) static SORT_DESCRIPTORS: crate::StateMap<usize, (String, bool)> =
    crate::StateMap::new();

#[derive(Clone)]
pub(in crate::objc) struct BindingEntry {
    pub(in crate::objc) binding: String,
    pub(in crate::objc) observable: usize,
    pub(in crate::objc) key_path: String,
    pub(in crate::objc) options: usize,
    pub(in crate::objc) transformer_name: Option<String>,
}

pub(in crate::objc) static OBJECT_CONTROLLERS: crate::StateMap<usize, ObjectControllerState> =
    crate::StateMap::new();
pub(in crate::objc) static CONTROLLER_SELECTION_PROXIES: crate::StateMap<usize, usize> =
    crate::StateMap::new();
pub(in crate::objc) static CONTROLLER_VALUES_PROXIES: crate::StateMap<usize, usize> =
    crate::StateMap::new();
pub(in crate::objc) static SHARED_USER_DEFAULTS_CONTROLLER: AtomicUsize = AtomicUsize::new(0);

pub(in crate::objc) static OBJECT_BINDINGS: crate::StateMap<usize, Vec<BindingEntry>> =
    crate::StateMap::new();
pub(in crate::objc) static OBSERVED_TO_BOUND: crate::StateMap<usize, Vec<usize>> =
    crate::StateMap::new();

/// Dynamic KVC fallback property store (`(object_ptr, key) -> value_ptr`) for objects without
/// explicit Mach-O setter/ivar storage.
pub(in crate::objc) static KVC_EXTRA_PROPS: crate::StateMap<(usize, String), usize> =
    crate::StateMap::new();

pub(in crate::objc) static CUSTOM_VALUE_TRANSFORMERS: crate::StateMap<String, usize> =
    crate::StateMap::new();
pub(in crate::objc) static BUILTIN_VALUE_TRANSFORMERS: crate::StateMap<usize, String> =
    crate::StateMap::new();

/// Reusable tables for `NSNib` and `NSTableView` / `NSOutlineView` view-based nib cells.
pub(in crate::objc) static NSNIB_ARCHIVES: crate::StateMap<usize, Vec<u8>> =
    crate::StateMap::new();
pub(in crate::objc) static TABLE_REGISTERED_NIBS: crate::StateMap<(usize, String), Vec<u8>> =
    crate::StateMap::new();
pub(in crate::objc) static TABLE_CACHED_ROW_VIEWS: crate::StateMap<(usize, usize), usize> =
    crate::StateMap::new();
pub(in crate::objc) static TABLE_CACHED_CELL_VIEWS: crate::StateMap<(usize, usize, usize), usize> =
    crate::StateMap::new();
pub(in crate::objc) static OUTLINE_ITEM_LEVELS: crate::StateMap<(usize, usize), isize> =
    crate::StateMap::new();
pub(in crate::objc) static OUTLINE_ITEM_PARENTS: crate::StateMap<(usize, usize), usize> =
    crate::StateMap::new();

thread_local! {
    static BINDING_SYNC_DEPTH: Cell<u32> = const { Cell::new(0) };
}

pub(in crate::objc) fn bool_from_objc_val(val: *mut c_void) -> bool {
    if val.is_null() {
        return false;
    }
    if val as usize == cf::K_CF_BOOLEAN_TRUE.0 as usize {
        return true;
    }
    if val as usize == cf::K_CF_BOOLEAN_FALSE.0 as usize {
        return false;
    }
    if let Some(n) = read_ns_number_f64(val) {
        return n != 0.0;
    }
    if let Some(s) = cf::read_cf_string(val) {
        let t = s.trim();
        return matches!(t, "1" | "YES" | "yes" | "true" | "TRUE");
    }
    true
}

pub(in crate::objc) fn infer_controller_kind(obj: *const c_void) -> Option<ControllerKind> {
    if obj.is_null() || !is_valid_ptr(obj as usize) {
        return None;
    }
    if let Some(k) = OBJECT_CONTROLLERS.lock().get(&(obj as usize)).map(|s| s.kind) {
        return Some(k);
    }
    if objc_opt_is_kind_of_class(
        obj,
        (&raw const crate::objc_extra::OBJC_CLASS_NSUSERDEFAULTSCONTROLLER) as *const c_void,
    ) != 0
    {
        return Some(ControllerKind::UserDefaults);
    }
    if objc_opt_is_kind_of_class(
        obj,
        (&raw const crate::objc_extra::OBJC_CLASS_NSARRAYCONTROLLER) as *const c_void,
    ) != 0
    {
        return Some(ControllerKind::Array);
    }
    if objc_opt_is_kind_of_class(
        obj,
        (&raw const crate::objc_extra::OBJC_CLASS_NSTREEECONTROLLER) as *const c_void,
    ) != 0
    {
        return Some(ControllerKind::Tree);
    }
    if objc_opt_is_kind_of_class(
        obj,
        (&raw const crate::objc_extra::OBJC_CLASS_NSOBJECTCONTROLLER) as *const c_void,
    ) != 0
        || objc_opt_is_kind_of_class(
            obj,
            (&raw const crate::objc_extra::OBJC_CLASS_NSCONTROLLER) as *const c_void,
        ) != 0
    {
        return Some(ControllerKind::Object);
    }
    None
}

pub(in crate::objc) fn is_object_controller(obj: *const c_void) -> bool {
    !is_objc_class(obj) && infer_controller_kind(obj).is_some()
}

pub(in crate::objc) fn init_controller_instance(
    ctrl_ptr: usize,
    kind: ControllerKind,
    editable: bool,
    avoids_empty_selection: bool,
) -> ObjectControllerState {
    if let Some(existing) = OBJECT_CONTROLLERS.lock().get(&ctrl_ptr).cloned() {
        return existing;
    }
    let sel_proxy = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void) as usize;
    if sel_proxy != 0 {
        CONTROLLER_SELECTION_PROXIES
            .lock()
            .insert(sel_proxy, ctrl_ptr);
    }
    let val_proxy = if kind == ControllerKind::UserDefaults {
        let vp = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void) as usize;
        if vp != 0 {
            CONTROLLER_VALUES_PROXIES.lock().insert(vp, ctrl_ptr);
        }
        vp
    } else {
        0
    };
    let st = ObjectControllerState {
        kind,
        content: 0,
        items: Vec::new(),
        selection_indexes: Vec::new(),
        editable,
        avoids_empty_selection,
        selects_inserted: true,
        preserves_selection: true,
        object_class_name: "NSMutableDictionary".to_string(),
        selection_proxy: sel_proxy,
        values_proxy: val_proxy,
        initial_values: 0,
        filter_predicate: 0,
        sort_descriptors: Vec::new(),
    };
    OBJECT_CONTROLLERS.lock().insert(ctrl_ptr, st.clone());
    st
}

pub(in crate::objc) fn ensure_controller_state(obj: *mut c_void) -> Option<ObjectControllerState> {
    if obj.is_null() || is_objc_class(obj) {
        return None;
    }
    let kind = infer_controller_kind(obj)?;
    Some(init_controller_instance(obj as usize, kind, true, true))
}

pub(in crate::objc) fn compare_objects_with_sort_descriptor(
    obj_a: *mut c_void,
    obj_b: *mut c_void,
    sd_ptr: usize,
) -> isize {
    let Some((key, ascending)) = SORT_DESCRIPTORS.lock().get(&sd_ptr).cloned() else {
        return 0;
    };
    let va = if key.is_empty() {
        obj_a
    } else {
        kvc_value_for_key(obj_a, cf::create_cf_string_from_str(&key))
    };
    let vb = if key.is_empty() {
        obj_b
    } else {
        kvc_value_for_key(obj_b, cf::create_cf_string_from_str(&key))
    };
    let ord = if let (Some(na), Some(nb)) = (read_ns_number_f64(va), read_ns_number_f64(vb)) {
        if na < nb {
            -1isize
        } else if na > nb {
            1
        } else {
            0
        }
    } else {
        let sa = cf::read_cf_string(va).unwrap_or_default();
        let sb = cf::read_cf_string(vb).unwrap_or_default();
        match sa.cmp(&sb) {
            std::cmp::Ordering::Less => -1,
            std::cmp::Ordering::Equal => 0,
            std::cmp::Ordering::Greater => 1,
        }
    };
    if ascending { ord } else { -ord }
}

pub(in crate::objc) fn compute_arranged_items(st: &ObjectControllerState) -> Vec<usize> {
    let mut out: Vec<usize> = if st.filter_predicate != 0 {
        let eval_sel = sel_register_name(c"evaluateWithObject:".as_ptr());
        st.items
            .iter()
            .copied()
            .filter(|&item| {
                (msg_send1(st.filter_predicate as *mut c_void, eval_sel, item as *mut c_void)
                    as usize
                    & 0xff)
                    != 0
            })
            .collect()
    } else {
        st.items.clone()
    };
    if !st.sort_descriptors.is_empty() {
        let sds = st.sort_descriptors.clone();
        out.sort_by(|&a, &b| {
            for &sd in &sds {
                let cmp = compare_objects_with_sort_descriptor(a as *mut c_void, b as *mut c_void, sd);
                if cmp < 0 {
                    return std::cmp::Ordering::Less;
                }
                if cmp > 0 {
                    return std::cmp::Ordering::Greater;
                }
            }
            std::cmp::Ordering::Equal
        });
    }
    out
}

pub(in crate::objc) fn shared_user_defaults_controller() -> *mut c_void {
    let cached = SHARED_USER_DEFAULTS_CONTROLLER.load(Ordering::Acquire);
    if cached != 0 {
        return cached as *mut c_void;
    }
    let obj = objc_alloc(
        (&raw const crate::objc_extra::OBJC_CLASS_NSUSERDEFAULTSCONTROLLER) as *mut c_void,
    );
    if obj.is_null() {
        return core::ptr::null_mut();
    }
    let _ = init_controller_instance(obj as usize, ControllerKind::UserDefaults, true, true);
    match SHARED_USER_DEFAULTS_CONTROLLER.compare_exchange(
        0,
        obj as usize,
        Ordering::AcqRel,
        Ordering::Acquire,
    ) {
        Ok(_) => obj,
        Err(existing) => existing as *mut c_void,
    }
}

pub(in crate::objc) fn controller_set_content(ctrl_obj: *mut c_void, content: *mut c_void) {
    let Some(mut st) = ensure_controller_state(ctrl_obj) else {
        return;
    };
    let ctrl_ptr = ctrl_obj as usize;
    st.content = content as usize;
    if matches!(st.kind, ControllerKind::Array | ControllerKind::Tree) {
        st.items.clear();
        if !content.is_null() && cf::cf_get_type_id(content) == cf::cf_array_get_type_id() {
            let n = cf::cf_array_get_count(content).max(0);
            for i in 0..n {
                let p = cf::cf_array_get_value_at_index(content, i) as usize;
                if p != 0 {
                    st.items.push(p);
                }
            }
        } else if !content.is_null() {
            st.items.push(content as usize);
        }
        st.selection_indexes.retain(|&idx| idx < st.items.len());
        if st.selection_indexes.is_empty() && st.avoids_empty_selection && !st.items.is_empty() {
            st.selection_indexes.push(0);
        }
    }
    OBJECT_CONTROLLERS.lock().insert(ctrl_ptr, st);
    notify_kvo_and_bindings(ctrl_obj, "content");
    notify_kvo_and_bindings(ctrl_obj, "arrangedObjects");
    notify_kvo_and_bindings(ctrl_obj, "selection");
    notify_kvo_and_bindings(ctrl_obj, "selectedObjects");
}

pub(in crate::objc) fn controller_selected_items(ctrl_ptr: usize) -> Vec<usize> {
    let Some(st) = OBJECT_CONTROLLERS.lock().get(&ctrl_ptr).cloned() else {
        return Vec::new();
    };
    match st.kind {
        ControllerKind::Object => {
            if st.content != 0 {
                vec![st.content]
            } else {
                Vec::new()
            }
        }
        ControllerKind::Array | ControllerKind::Tree => {
            let mut out: Vec<usize> = st
                .selection_indexes
                .iter()
                .filter_map(|&idx| st.items.get(idx).copied())
                .filter(|&p| p != 0)
                .collect();
            if out.is_empty() && st.avoids_empty_selection {
                if let Some(&first) = st.items.first() {
                    if first != 0 {
                        out.push(first);
                    }
                }
            }
            out
        }
        ControllerKind::UserDefaults => Vec::new(),
    }
}

pub(in crate::objc) fn controller_add_object(ctrl_obj: *mut c_void, item: *mut c_void) {
    if item.is_null() {
        return;
    }
    let Some(mut st) = ensure_controller_state(ctrl_obj) else {
        return;
    };
    let ctrl_ptr = ctrl_obj as usize;
    match st.kind {
        ControllerKind::Object => {
            st.content = item as usize;
        }
        ControllerKind::Array | ControllerKind::Tree => {
            st.items.push(item as usize);
            if st.content != 0
                && cf::cf_get_type_id(st.content as *const c_void) == cf::cf_array_get_type_id()
            {
                cf::cf_array_append_value(st.content as *mut c_void, item as *const c_void);
            }
            if st.selects_inserted || (st.selection_indexes.is_empty() && st.avoids_empty_selection)
            {
                st.selection_indexes = vec![st.items.len() - 1];
            }
        }
        ControllerKind::UserDefaults => {}
    }
    OBJECT_CONTROLLERS.lock().insert(ctrl_ptr, st);
    notify_kvo_and_bindings(ctrl_obj, "arrangedObjects");
    notify_kvo_and_bindings(ctrl_obj, "selection");
    notify_kvo_and_bindings(ctrl_obj, "selectedObjects");
    notify_kvo_and_bindings(ctrl_obj, "selectionIndexes");
}

pub(in crate::objc) fn controller_remove_object(ctrl_obj: *mut c_void, item: *mut c_void) {
    if item.is_null() {
        return;
    }
    let Some(mut st) = ensure_controller_state(ctrl_obj) else {
        return;
    };
    let ctrl_ptr = ctrl_obj as usize;
    let target = item as usize;
    match st.kind {
        ControllerKind::Object => {
            if st.content == target {
                st.content = 0;
            }
        }
        ControllerKind::Array | ControllerKind::Tree => {
            st.items.retain(|&x| x != target);
            if st.content != 0
                && cf::cf_get_type_id(st.content as *const c_void) == cf::cf_array_get_type_id()
            {
                let arr = st.content as *mut c_void;
                let mut i = cf::cf_array_get_count(arr).max(0) - 1;
                while i >= 0 {
                    if cf::cf_array_get_value_at_index(arr, i) as usize == target {
                        cf::cf_array_remove_value_at_index(arr, i);
                    }
                    i -= 1;
                }
            }
            st.selection_indexes.retain(|&idx| idx < st.items.len());
            if st.selection_indexes.is_empty() && st.avoids_empty_selection && !st.items.is_empty()
            {
                st.selection_indexes.push(0);
            }
        }
        ControllerKind::UserDefaults => {}
    }
    OBJECT_CONTROLLERS.lock().insert(ctrl_ptr, st);
    notify_kvo_and_bindings(ctrl_obj, "arrangedObjects");
    notify_kvo_and_bindings(ctrl_obj, "selection");
    notify_kvo_and_bindings(ctrl_obj, "selectedObjects");
    notify_kvo_and_bindings(ctrl_obj, "selectionIndexes");
}

pub(in crate::objc) fn controller_new_object(ctrl_obj: *mut c_void) -> *mut c_void {
    let cls_name = ensure_controller_state(ctrl_obj)
        .map(|s| s.object_class_name)
        .unwrap_or_else(|| "NSMutableDictionary".to_string());
    if cls_name == "NSMutableDictionary" || cls_name == "NSDictionary" {
        return cf::cf_dictionary_create_mutable(
            core::ptr::null(),
            0,
            core::ptr::null(),
            core::ptr::null(),
        );
    }
    if let Ok(cs) = CString::new(cls_name) {
        let cls = objc_look_up_class(cs.as_ptr()) as *mut c_void;
        if !cls.is_null() {
            return objc_alloc_init(cls);
        }
    }
    cf::cf_dictionary_create_mutable(core::ptr::null(), 0, core::ptr::null(), core::ptr::null())
}

pub(in crate::objc) fn selection_proxy_value_for_key(
    proxy_ptr: usize,
    key_obj: *mut c_void,
) -> Option<*mut c_void> {
    let ctrl_ptr = CONTROLLER_SELECTION_PROXIES.lock().get(&proxy_ptr).copied()?;
    let selected = controller_selected_items(ctrl_ptr);
    let Some(&first) = selected.first() else {
        return Some(core::ptr::null_mut());
    };
    Some(kvc_value_for_key(first as *mut c_void, key_obj))
}

pub(in crate::objc) fn selection_proxy_set_value_for_key(
    proxy_ptr: usize,
    val: *mut c_void,
    key_obj: *mut c_void,
) -> bool {
    let Some(ctrl_ptr) = CONTROLLER_SELECTION_PROXIES.lock().get(&proxy_ptr).copied() else {
        return false;
    };
    let selected = controller_selected_items(ctrl_ptr);
    for item in selected {
        kvc_set_value_for_key(item as *mut c_void, val, key_obj);
    }
    notify_bindings_for_object(ctrl_ptr, None);
    true
}

pub(in crate::objc) fn values_proxy_value_for_key(
    proxy_ptr: usize,
    key_obj: *mut c_void,
) -> Option<*mut c_void> {
    let udc_ptr = CONTROLLER_VALUES_PROXIES.lock().get(&proxy_ptr).copied()?;
    let val = cf::cf_preferences_copy_app_value(key_obj, core::ptr::null());
    if !val.is_null() {
        return Some(val);
    }
    let init_dict = OBJECT_CONTROLLERS
        .lock()
        .get(&udc_ptr)
        .map(|s| s.initial_values)
        .unwrap_or(0);
    if init_dict != 0
        && cf::cf_get_type_id(init_dict as *const c_void) == cf::cf_dictionary_get_type_id()
    {
        return Some(cf::cf_dictionary_get_value(init_dict as *const c_void, key_obj) as *mut c_void);
    }
    Some(core::ptr::null_mut())
}

pub(in crate::objc) fn values_proxy_set_value_for_key(
    proxy_ptr: usize,
    val: *mut c_void,
    key_obj: *mut c_void,
) -> bool {
    let Some(udc_ptr) = CONTROLLER_VALUES_PROXIES.lock().get(&proxy_ptr).copied() else {
        return false;
    };
    cf::cf_preferences_set_value(
        key_obj,
        val as *const c_void,
        core::ptr::null(),
        core::ptr::null(),
        core::ptr::null(),
    );
    let key_str = cf::read_cf_string(key_obj);
    notify_bindings_for_object(udc_ptr, key_str.as_deref());
    true
}

/// Unified KVC `setValue:forKey:` supporting proxy objects, CFDictionary, NSUserDefaults,
/// Mach-O guest setters (with NSNumber unboxing for scalar params), built-in AppKit setters,
/// Mach-O ivars, and dynamic KVC fallback storage.
pub(in crate::objc) fn kvc_set_value_for_key(
    self_obj: *mut c_void,
    val: *mut c_void,
    key_obj: *mut c_void,
) {
    if self_obj.is_null() || is_objc_class(self_obj) {
        return;
    }
    let ptr = self_obj as usize;
    if selection_proxy_set_value_for_key(ptr, val, key_obj) {
        return;
    }
    if values_proxy_set_value_for_key(ptr, val, key_obj) {
        return;
    }
    if self_obj == (&raw const NSUSERDEFAULTS_SINGLETON) as *mut c_void {
        cf::cf_preferences_set_value(
            key_obj,
            val as *const c_void,
            core::ptr::null(),
            core::ptr::null(),
            core::ptr::null(),
        );
        let k = cf::read_cf_string(key_obj);
        notify_bindings_for_object(ptr, k.as_deref());
        return;
    }
    if cf::cf_get_type_id(self_obj) == cf::cf_dictionary_get_type_id() {
        if val.is_null() {
            cf::cf_dictionary_remove_value(self_obj, key_obj as *const c_void);
        } else {
            cf::cf_dictionary_set_value(self_obj, key_obj as *const c_void, val as *const c_void);
        }
        let k = cf::read_cf_string(key_obj);
        notify_bindings_for_object(ptr, k.as_deref());
        return;
    }
    let Some(raw_key) = cf::read_cf_string(key_obj) else {
        return;
    };
    let k = raw_key.strip_prefix('_').unwrap_or(&raw_key);
    if k.is_empty() {
        return;
    }
    let mut handled = false;
    let mut chars = k.chars();
    if let Some(first) = chars.next() {
        let setter = format!("set{}{}:", first.to_uppercase(), chars.as_str());
        if let Ok(cs) = CString::new(setter.as_str()) {
            let ssel = sel_register_name(cs.as_ptr());
            let macho_imp = resolve_macho_imp(self_obj, ssel);
            if macho_imp != 0 {
                // Check Mach-O method parameter encoding so scalar setters (`BOOL`, `NSInteger`, `double`)
                // receive unboxed values from `NSNumber` as required by Apple's KVC specification.
                let arg_ty = lookup_setter_arg_type(self_obj, &setter).unwrap_or(b'@');
                match arg_ty {
                    b'c' | b'B' => {
                        let b: u8 = if bool_from_objc_val(val) { 1 } else { 0 };
                        let f: extern "C" fn(*mut c_void, *const c_char, u8) =
                            unsafe { core::mem::transmute(macho_imp) };
                        f(self_obj, ssel, b);
                    }
                    b's' | b'i' | b'l' | b'q' | b'S' | b'I' | b'L' | b'Q' => {
                        let n = read_ns_number_f64(val).map(|v| v as isize).unwrap_or(0);
                        let f: extern "C" fn(*mut c_void, *const c_char, isize) =
                            unsafe { core::mem::transmute(macho_imp) };
                        f(self_obj, ssel, n);
                    }
                    b'd' => {
                        let d = read_ns_number_f64(val).unwrap_or(0.0);
                        let f: extern "C" fn(*mut c_void, *const c_char, f64) =
                            unsafe { core::mem::transmute(macho_imp) };
                        f(self_obj, ssel, d);
                    }
                    b'f' => {
                        let d = read_ns_number_f64(val).unwrap_or(0.0) as f32;
                        let f: extern "C" fn(*mut c_void, *const c_char, f32) =
                            unsafe { core::mem::transmute(macho_imp) };
                        f(self_obj, ssel, d);
                    }
                    _ => {
                        let _ = msg_send1(self_obj, ssel, val);
                    }
                }
                handled = true;
            } else if crate::objc::dispatch::has_builtin_selector(&setter) {
                let arg = match setter.as_str() {
                    "setHidden:" | "setEnabled:" | "setEditable:" | "setBordered:" => {
                        (if bool_from_objc_val(val) { 1usize } else { 0usize }) as *mut c_void
                    }
                    "setState:" | "setTag:" | "setSelectionIndex:" | "setSelectedSegment:" => {
                        let n = read_ns_number_f64(val)
                            .map(|v| v as isize)
                            .unwrap_or(if bool_from_objc_val(val) { 1 } else { 0 });
                        (n as usize) as *mut c_void
                    }
                    _ => val,
                };
                let _ = msg_send1(self_obj, ssel, arg);
                handled = true;
            }
        }
    }
    if !handled {
        // Check Mach-O object ivar (`key` or `_key`) before falling back to side-table KVC storage.
        let cls = unsafe { *(self_obj as *const *const c_void) };
        let underscored = format!("_{k}");
        if let Some(off) = find_ivar_offset(cls, &[k, underscored.as_str()]) {
            if off >= core::mem::size_of::<usize>() && off < macho_instance_size(cls) {
                unsafe { *((ptr + off) as *mut *mut c_void) = val };
                handled = true;
            }
        }
    }
    if !handled {
        if val.is_null() {
            KVC_EXTRA_PROPS.lock().remove(&(ptr, k.to_string()));
        } else {
            KVC_EXTRA_PROPS
                .lock()
                .insert((ptr, k.to_string()), val as usize);
        }
    }
    notify_kvo_and_bindings(self_obj, k);
}

fn lookup_setter_arg_type(self_obj: *mut c_void, setter_sel: &str) -> Option<u8> {
    if !is_valid_ptr(self_obj as usize) {
        return None;
    }
    let mut cur = unsafe { *(self_obj as *const *const MachOObjcClass) };
    for _ in 0..16 {
        let caddr = cur as usize;
        if !is_valid_ptr(caddr) {
            break;
        }
        let mc = unsafe { &*cur };
        if mc.vtable as usize != OBJC_CLASS_MAGIC {
            let ro_addr = mc.data & !7usize;
            if is_valid_ptr(ro_addr) {
                let ro = unsafe { &*(ro_addr as *const MachOClassRo) };
                if let Some(enc) = lookup_method_type_encoding_in_list(ro.base_methods, setter_sel)
                {
                    // ObjC setter encoding: `v24@0:8<argType>16` -> skip return type, `@<digits>`, `:<digits>`
                    if let Some(colon_pos) = enc.find(':') {
                        let after = &enc.as_bytes()[colon_pos + 1..];
                        for &b in after {
                            if !b.is_ascii_digit() {
                                return Some(b);
                            }
                        }
                    }
                }
            }
        }
        if mc.superclass == cur {
            break;
        }
        cur = mc.superclass;
    }
    None
}

fn lookup_method_type_encoding_in_list(list_ptr: *const c_void, target_sel: &str) -> Option<String> {
    let addr = list_ptr as usize;
    if !is_valid_ptr(addr) {
        return None;
    }
    let entsize_and_flags = unsafe { *(list_ptr as *const u32) };
    let count = unsafe { *((list_ptr as *const u32).add(1)) } as usize;
    if count == 0 || count > 65536 {
        return None;
    }
    let is_small = (entsize_and_flags & 0x8000_0000) != 0;
    let is_direct_sel = (entsize_and_flags & 0x4000_0000) != 0;
    let entsize = (entsize_and_flags & 0x0000_ffff) as usize;
    let entries_base = addr + 8;
    if is_small && entsize >= 12 {
        for i in 0..count {
            let entry = entries_base + i * entsize;
            let name_off = unsafe { *(entry as *const i32) };
            let types_off = unsafe { *((entry + 4) as *const i32) };
            let name_target = entry.wrapping_add(name_off as isize as usize);
            let sel_ptr: *const c_char = if is_direct_sel {
                name_target as *const c_char
            } else if is_valid_ptr(name_target) {
                unsafe { *(name_target as *const *const c_char) }
            } else {
                continue;
            };
            let valid_cstr = |p: usize| (0x10000..0x0000_7fff_ffff_ffff).contains(&p);
            if !valid_cstr(sel_ptr as usize) {
                continue;
            }
            if unsafe { CStr::from_ptr(sel_ptr) }.to_str().ok() != Some(target_sel) {
                continue;
            }
            let types_ptr = (entry + 4).wrapping_add(types_off as isize as usize) as *const c_char;
            if valid_cstr(types_ptr as usize) {
                return unsafe { CStr::from_ptr(types_ptr) }
                    .to_str()
                    .ok()
                    .map(str::to_string);
            }
        }
    } else if !is_small && entsize >= 24 {
        let valid_cstr = |p: usize| (0x10000..0x0000_7fff_ffff_ffff).contains(&p);
        for i in 0..count {
            let entry = entries_base + i * entsize;
            let sel_ptr = unsafe { *(entry as *const *const c_char) };
            if !valid_cstr(sel_ptr as usize) {
                continue;
            }
            if unsafe { CStr::from_ptr(sel_ptr) }.to_str().ok() != Some(target_sel) {
                continue;
            }
            let types_ptr = unsafe { *((entry + 8) as *const *const c_char) };
            if valid_cstr(types_ptr as usize) {
                return unsafe { CStr::from_ptr(types_ptr) }
                    .to_str()
                    .ok()
                    .map(str::to_string);
            }
        }
    }
    None
}

pub(in crate::objc) fn get_or_create_value_transformer(name: &str) -> *mut c_void {
    if name.is_empty() {
        return core::ptr::null_mut();
    }
    if let Some(&existing) = CUSTOM_VALUE_TRANSFORMERS.lock().get(name) {
        return existing as *mut c_void;
    }
    if matches!(
        name,
        "NSNegateBoolean"
            | "NSIsNil"
            | "NSIsNotNil"
            | "NSUnarchiveFromData"
            | "NSKeyedUnarchiveFromData"
    ) {
        let obj = objc_alloc(
            (&raw const crate::objc_extra::OBJC_CLASS_NSVALUETRANSFORMER) as *mut c_void,
        );
        if !obj.is_null() {
            BUILTIN_VALUE_TRANSFORMERS
                .lock()
                .insert(obj as usize, name.to_string());
            CUSTOM_VALUE_TRANSFORMERS
                .lock()
                .insert(name.to_string(), obj as usize);
        }
        return obj;
    }
    if let Ok(cs) = CString::new(name) {
        let cls = objc_look_up_class(cs.as_ptr()) as *mut c_void;
        if !cls.is_null() {
            let inst = objc_alloc_init(cls);
            if !inst.is_null() {
                CUSTOM_VALUE_TRANSFORMERS
                    .lock()
                    .insert(name.to_string(), inst as usize);
                return inst;
            }
        }
    }
    core::ptr::null_mut()
}

pub(in crate::objc) fn apply_value_transformer(
    name: &str,
    val: *mut c_void,
    reverse: bool,
) -> *mut c_void {
    let is_null_or_nsnull = val.is_null()
        || (is_valid_ptr(val as usize)
            && !is_objc_class(val)
            && unsafe { *(val as *const *const ObjcClass) } == &raw const OBJC_CLASS_NSNULL);
    match name {
        "NSNegateBoolean" => {
            let b = !bool_from_objc_val(val);
            (if b {
                cf::K_CF_BOOLEAN_TRUE.0
            } else {
                cf::K_CF_BOOLEAN_FALSE.0
            }) as *mut c_void
        }
        "NSIsNil" => (if is_null_or_nsnull {
            cf::K_CF_BOOLEAN_TRUE.0
        } else {
            cf::K_CF_BOOLEAN_FALSE.0
        }) as *mut c_void,
        "NSIsNotNil" => (if !is_null_or_nsnull {
            cf::K_CF_BOOLEAN_TRUE.0
        } else {
            cf::K_CF_BOOLEAN_FALSE.0
        }) as *mut c_void,
        "NSUnarchiveFromData" | "NSKeyedUnarchiveFromData" => {
            if val.is_null() {
                return core::ptr::null_mut();
            }
            if reverse {
                let cls = (&raw const crate::objc_extra::OBJC_CLASS_NSKEYEDARCHIVER) as *mut c_void;
                msg_send1(cls, sel_register_name(c"archivedDataWithRootObject:".as_ptr()), val)
            } else {
                let cls =
                    (&raw const crate::objc_extra::OBJC_CLASS_NSKEYEDUNARCHIVER) as *mut c_void;
                msg_send1(cls, sel_register_name(c"unarchiveObjectWithData:".as_ptr()), val)
            }
        }
        other => {
            let vt = get_or_create_value_transformer(other);
            if vt.is_null() {
                return val;
            }
            let sel = if reverse {
                sel_register_name(c"reverseTransformedValue:".as_ptr())
            } else {
                sel_register_name(c"transformedValue:".as_ptr())
            };
            if resolve_macho_imp(vt, sel) != 0 {
                msg_send1(vt, sel, val)
            } else {
                val
            }
        }
    }
}

fn extract_transformer_name_from_options(options: *mut c_void) -> Option<String> {
    if options.is_null() || cf::cf_get_type_id(options) != cf::cf_dictionary_get_type_id() {
        return None;
    }
    for key in ["NSValueTransformerName", "NSValueTransformer"] {
        let k = cf::create_cf_string_from_str(key);
        let v = cf::cf_dictionary_get_value(options, k as *const c_void);
        if !v.is_null() {
            if let Some(name) = cf::read_cf_string(v) {
                if !name.is_empty() {
                    return Some(name);
                }
            }
        }
    }
    None
}

pub(in crate::objc) fn establish_binding(
    bound_obj: *mut c_void,
    binding: &str,
    observable: *mut c_void,
    key_path: &str,
    options: *mut c_void,
) {
    if bound_obj.is_null() || observable.is_null() || binding.is_empty() || key_path.is_empty() {
        return;
    }
    let bound_ptr = bound_obj as usize;
    let obs_ptr = observable as usize;
    let entry = BindingEntry {
        binding: binding.to_string(),
        observable: obs_ptr,
        key_path: key_path.to_string(),
        options: options as usize,
        transformer_name: extract_transformer_name_from_options(options),
    };
    {
        let mut g = OBJECT_BINDINGS.lock();
        let list = g.entry(bound_ptr).or_default();
        list.retain(|e| e.binding != binding);
        list.push(entry.clone());
    }
    {
        let mut g = OBSERVED_TO_BOUND.lock();
        let watchers = g.entry(obs_ptr).or_default();
        if !watchers.contains(&bound_ptr) {
            watchers.push(bound_ptr);
        }
    }
    sync_single_binding(bound_obj, &entry);
}

pub(in crate::objc) fn remove_binding(bound_ptr: usize, binding: &str) {
    let mut removed_obs = Vec::new();
    {
        let mut g = OBJECT_BINDINGS.lock();
        if let Some(list) = g.get_mut(&bound_ptr) {
            for e in list.iter() {
                if e.binding == binding {
                    removed_obs.push(e.observable);
                }
            }
            list.retain(|e| e.binding != binding);
            if list.is_empty() {
                g.remove(&bound_ptr);
            }
        }
    }
    for obs in removed_obs {
        let still_watches = OBJECT_BINDINGS
            .lock()
            .get(&bound_ptr)
            .is_some_and(|l| l.iter().any(|e| e.observable == obs));
        if !still_watches {
            if let Some(w) = OBSERVED_TO_BOUND.lock().get_mut(&obs) {
                w.retain(|&p| p != bound_ptr);
            }
        }
    }
}

pub(in crate::objc) fn binding_info_dictionary(
    bound_ptr: usize,
    binding: &str,
) -> *mut c_void {
    let entry = OBJECT_BINDINGS
        .lock()
        .get(&bound_ptr)
        .and_then(|list| list.iter().find(|e| e.binding == binding).cloned());
    let Some(entry) = entry else {
        return core::ptr::null_mut();
    };
    let dict = cf::cf_dictionary_create_mutable(
        core::ptr::null(),
        3,
        core::ptr::null(),
        core::ptr::null(),
    );
    let k_obs = cf::create_cf_string_from_str("NSObservedObject");
    let k_kp = cf::create_cf_string_from_str("NSObservedKeyPath");
    let k_opt = cf::create_cf_string_from_str("NSOptions");
    let v_kp = cf::create_cf_string_from_str(&entry.key_path);
    let v_opt = if entry.options != 0 {
        entry.options as *const c_void
    } else {
        cf::cf_dictionary_create(
            core::ptr::null(),
            core::ptr::null(),
            core::ptr::null(),
            0,
            core::ptr::null(),
            core::ptr::null(),
        ) as *const c_void
    };
    cf::cf_dictionary_set_value(dict, k_obs, entry.observable as *const c_void);
    cf::cf_dictionary_set_value(dict, k_kp, v_kp);
    cf::cf_dictionary_set_value(dict, k_opt, v_opt);
    dict
}

fn sync_single_binding(bound_obj: *mut c_void, entry: &BindingEntry) {
    if bound_obj.is_null() || !is_valid_ptr(entry.observable) {
        return;
    }
    let depth = BINDING_SYNC_DEPTH.with(|d| d.get());
    if depth >= 6 {
        return;
    }
    BINDING_SYNC_DEPTH.with(|d| d.set(depth + 1));
    let kp_cf = cf::create_cf_string_from_str(&entry.key_path);
    let vkp_sel = sel_register_name(c"valueForKeyPath:".as_ptr());
    let mut val = msg_send1(entry.observable as *mut c_void, vkp_sel, kp_cf);
    if let Some(ref tf_name) = entry.transformer_name {
        val = apply_value_transformer(tf_name, val, false);
    }
    apply_bound_value_to_target(bound_obj, &entry.binding, val);
    BINDING_SYNC_DEPTH.with(|d| d.set(depth));
}

fn apply_bound_value_to_target(bound_obj: *mut c_void, binding: &str, val: *mut c_void) {
    let ptr = bound_obj as usize;
    match binding {
        "value" => {
            let meta_info = NIB_VIEW_META
                .lock()
                .get(&ptr)
                .map(|m| (m.kind, m.class_name.clone()));
            let is_button_toggle = BUTTON_STATES.with(|m| m.contains_key(&ptr))
                || objc_opt_is_kind_of_class(
                    bound_obj,
                    (&raw const OBJC_CLASS_NSBUTTON) as *const c_void,
                ) != 0
                || meta_info.as_ref().is_some_and(|(k, cls)| {
                    *k == crate::nib::NibViewKind::Button
                        && !cls.contains("PopUp")
                        && !cls.contains("Segmented")
                });
            if is_button_toggle {
                let st: usize = if bool_from_objc_val(val) { 1 } else { 0 };
                let _ = msg_send1(
                    bound_obj,
                    sel_register_name(c"setState:".as_ptr()),
                    st as *mut c_void,
                );
            } else {
                let _ = msg_send1(
                    bound_obj,
                    sel_register_name(c"setObjectValue:".as_ptr()),
                    val,
                );
            }
        }
        "title" | "label" => {
            let s = if val.is_null() {
                empty_cf_string()
            } else if cf::read_cf_string(val).is_some() {
                val
            } else {
                msg_send0(val, c"description")
            };
            let _ = msg_send1(bound_obj, sel_register_name(c"setTitle:".as_ptr()), s);
        }
        "enabled" | "enabled2" | "enabled3" => {
            let b: usize = if bool_from_objc_val(val) { 1 } else { 0 };
            let _ = msg_send1(
                bound_obj,
                sel_register_name(c"setEnabled:".as_ptr()),
                b as *mut c_void,
            );
        }
        "hidden" | "hidden2" => {
            let b: usize = if bool_from_objc_val(val) { 1 } else { 0 };
            let _ = msg_send1(
                bound_obj,
                sel_register_name(c"setHidden:".as_ptr()),
                b as *mut c_void,
            );
        }
        "editable" => {
            let b: usize = if bool_from_objc_val(val) { 1 } else { 0 };
            let _ = msg_send1(
                bound_obj,
                sel_register_name(c"setEditable:".as_ptr()),
                b as *mut c_void,
            );
        }
        "selectedIndex" => {
            let idx = read_ns_number_f64(val).map(|v| v.max(0.0) as usize).unwrap_or(0);
            if is_object_controller(bound_obj) {
                let _ = msg_send1(
                    bound_obj,
                    sel_register_name(c"setSelectionIndex:".as_ptr()),
                    idx as *mut c_void,
                );
            } else {
                let _ = msg_send1(
                    bound_obj,
                    sel_register_name(c"selectItemAtIndex:".as_ptr()),
                    idx as *mut c_void,
                );
            }
        }
        "selectedTag" => {
            let tag = read_ns_number_f64(val).map(|v| v as isize).unwrap_or(0);
            let _ = msg_send1(
                bound_obj,
                sel_register_name(c"selectItemWithTag:".as_ptr()),
                tag as usize as *mut c_void,
            );
        }
        "selectedValue" => {
            let _ = msg_send1(
                bound_obj,
                sel_register_name(c"selectItemWithTitle:".as_ptr()),
                val,
            );
        }
        "content" | "contentObject" => {
            if is_object_controller(bound_obj) {
                controller_set_content(bound_obj, val);
            }
        }
        "contentArray" | "contentValues" => {
            if is_object_controller(bound_obj) {
                controller_set_content(bound_obj, val);
            } else if !val.is_null() && cf::cf_get_type_id(val) == cf::cf_array_get_type_id() {
                let n = cf::cf_array_get_count(val).max(0);
                if POPUP_ITEMS.with(|m| m.contains_key(&ptr))
                    || objc_opt_is_kind_of_class(
                        bound_obj,
                        (&raw const OBJC_CLASS_NSPOPUPBUTTON) as *const c_void,
                    ) != 0
                {
                    POPUP_ITEMS.lock().remove(&ptr);
                    let add_sel = sel_register_name(c"addItemWithTitle:".as_ptr());
                    for i in 0..n {
                        let elem = cf::cf_array_get_value_at_index(val, i) as *mut c_void;
                        let title = if cf::read_cf_string(elem).is_some() {
                            elem
                        } else {
                            msg_send0(elem, c"description")
                        };
                        let _ = msg_send1(bound_obj, add_sel, title);
                    }
                } else {
                    let mut texts = Vec::with_capacity(n as usize);
                    for i in 0..n {
                        let elem = cf::cf_array_get_value_at_index(val, i) as *mut c_void;
                        let s = cf::read_cf_string(elem).unwrap_or_else(|| {
                            let d = msg_send0(elem, c"description");
                            cf::read_cf_string(d).unwrap_or_default()
                        });
                        texts.push(s);
                    }
                    TABLE_ROW_COUNT.lock().insert(ptr, texts.len());
                    TABLE_ROW_TEXTS.lock().insert(ptr, texts);
                }
            }
        }
        "selectionIndexes" => {
            if is_object_controller(bound_obj) {
                let _ = msg_send1(
                    bound_obj,
                    sel_register_name(c"setSelectionIndexes:".as_ptr()),
                    val,
                );
            } else {
                let _ = msg_send2(
                    bound_obj,
                    sel_register_name(c"selectRowIndexes:byExtendingSelection:".as_ptr()),
                    val,
                    core::ptr::null_mut(),
                );
            }
        }
        other => {
            let k_cf = cf::create_cf_string_from_str(other);
            kvc_set_value_for_key(bound_obj, val, k_cf);
        }
    }
}

/// Push control edits back to the bound model/controller (`NSEditor` two-way binding sync).
pub(in crate::objc) fn propagate_reverse_binding(
    bound_obj: *mut c_void,
    binding: &str,
    new_val: *mut c_void,
) {
    if bound_obj.is_null() {
        return;
    }
    let depth = BINDING_SYNC_DEPTH.with(|d| d.get());
    if depth >= 6 {
        return;
    }
    let entry = OBJECT_BINDINGS
        .lock()
        .get(&(bound_obj as usize))
        .and_then(|list| list.iter().find(|e| e.binding == binding).cloned());
    let Some(entry) = entry else {
        return;
    };
    if !is_valid_ptr(entry.observable) {
        return;
    }
    BINDING_SYNC_DEPTH.with(|d| d.set(depth + 1));
    let mut val = new_val;
    if let Some(ref tf_name) = entry.transformer_name {
        val = apply_value_transformer(tf_name, val, true);
    }
    let svkp_sel = sel_register_name(c"setValue:forKeyPath:".as_ptr());
    let kp_cf = cf::create_cf_string_from_str(&entry.key_path);
    let _ = msg_send2(entry.observable as *mut c_void, svkp_sel, val, kp_cf);
    BINDING_SYNC_DEPTH.with(|d| d.set(depth));
}

pub(in crate::objc) fn notify_kvo_and_bindings(target: *mut c_void, key: &str) {
    if target.is_null() {
        return;
    }
    let ptr = target as usize;
    let all_obs: Vec<KvoObserver> = KVO_OBSERVERS
        .lock()
        .get(&ptr)
        .cloned()
        .unwrap_or_default();
    let mut matching: Vec<KvoObserver> = Vec::new();
    let mut dependent_keys: Vec<(String, Vec<KvoObserver>)> = Vec::new();
    let cls_ptr = if is_valid_ptr(ptr) {
        unsafe { *(target as *const *mut c_void) }
    } else {
        core::ptr::null_mut()
    };
    for o in all_obs {
        if o.key_path == key
            || o.key_path
                .strip_prefix(key)
                .is_some_and(|rest| rest.starts_with('.'))
        {
            matching.push(o);
        } else if !cls_ptr.is_null() && !o.key_path.is_empty() && !o.key_path.contains('.') {
            let mut chars = o.key_path.chars();
            if let Some(first) = chars.next() {
                let dep_sel_name = format!(
                    "keyPathsForValuesAffecting{}{}",
                    first.to_uppercase(),
                    chars.as_str()
                );
                if let Ok(cs) = std::ffi::CString::new(dep_sel_name.as_str()) {
                    let meta_cls = unsafe { *(cls_ptr as *const *const MachOObjcClass) };
                    let imp = lookup_imp_from_class(meta_cls, &dep_sel_name);
                    if imp != 0 {
                        let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
                            unsafe { core::mem::transmute(imp) };
                        let set_obj = f(cls_ptr, sel_register_name(cs.as_ptr()));
                        if !set_obj.is_null() {
                            let key_cf = cf::create_cf_string_from_str(key);
                            let contains = (msg_send1(
                                set_obj,
                                sel_register_name(c"containsObject:".as_ptr()),
                                key_cf,
                            ) as usize
                                & 0xff)
                                != 0;
                            cf::cf_release(key_cf);
                            if contains {
                                let kp = o.key_path.clone();
                                if let Some((_, list)) = dependent_keys.iter_mut().find(|(k, _)| k == &kp) {
                                    list.push(o);
                                } else {
                                    dependent_keys.push((kp, vec![o]));
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    for (dep_kp, list) in dependent_keys {
        dispatch_kvo_notify(target, &dep_kp, &list);
    }
    if !matching.is_empty() {
        dispatch_kvo_notify(target, key, &matching);
    }
    notify_bindings_for_object(ptr, Some(key));
}

pub(in crate::objc) fn notify_bindings_for_object(observed_ptr: usize, _changed_key: Option<&str>) {
    if observed_ptr == 0 {
        return;
    }
    let depth = BINDING_SYNC_DEPTH.with(|d| d.get());
    if depth >= 6 {
        return;
    }
    // Find direct watchers AND controllers managing `observed_ptr` as content or selected item.
    let mut observables = vec![observed_ptr];
    {
        let ctrls = OBJECT_CONTROLLERS.lock();
        for (&ctrl_ptr, st) in ctrls.iter() {
            if (st.content == observed_ptr || st.items.contains(&observed_ptr))
                && !observables.contains(&ctrl_ptr)
            {
                observables.push(ctrl_ptr);
            }
        }
    }
    let mut jobs: Vec<(usize, BindingEntry)> = Vec::new();
    for obs in observables {
        let watchers = OBSERVED_TO_BOUND
            .lock()
            .get(&obs)
            .cloned()
            .unwrap_or_default();
        for bound_ptr in watchers {
            if let Some(entries) = OBJECT_BINDINGS.lock().get(&bound_ptr) {
                for e in entries {
                    if e.observable == obs {
                        jobs.push((bound_ptr, e.clone()));
                    }
                }
            }
        }
    }
    for (bound_ptr, entry) in jobs {
        if is_valid_ptr(bound_ptr) {
            sync_single_binding(bound_ptr as *mut c_void, &entry);
        }
    }
}

pub(in crate::objc) fn is_object_observed_by_bindings(ptr: usize) -> bool {
    if ptr == 0 {
        return false;
    }
    if OBSERVED_TO_BOUND.lock().contains_key(&ptr) {
        return true;
    }
    let ctrls = OBJECT_CONTROLLERS.lock();
    ctrls.values().any(|st| st.content == ptr || st.items.contains(&ptr))
}

pub(in crate::objc) fn cleanup_bindings_for_object(ptr: usize) {
    if let Some(entries) = OBJECT_BINDINGS.lock().remove(&ptr) {
        let mut obs_map = OBSERVED_TO_BOUND.lock();
        for e in entries {
            if let Some(w) = obs_map.get_mut(&e.observable) {
                w.retain(|&p| p != ptr);
            }
        }
    }
    OBSERVED_TO_BOUND.lock().remove(&ptr);
    if let Some(st) = OBJECT_CONTROLLERS.lock().remove(&ptr) {
        if st.selection_proxy != 0 {
            CONTROLLER_SELECTION_PROXIES
                .lock()
                .remove(&st.selection_proxy);
        }
        if st.values_proxy != 0 {
            CONTROLLER_VALUES_PROXIES.lock().remove(&st.values_proxy);
        }
    }
    CONTROLLER_SELECTION_PROXIES.lock().remove(&ptr);
    CONTROLLER_VALUES_PROXIES.lock().remove(&ptr);
    KVC_EXTRA_PROPS.lock().retain(|&(obj, _), _| obj != ptr);
    BUILTIN_VALUE_TRANSFORMERS.lock().remove(&ptr);
    CUSTOM_VALUE_TRANSFORMERS
        .lock()
        .retain(|_, &mut vt| vt != ptr);
    NSNIB_ARCHIVES.lock().remove(&ptr);
    TABLE_REGISTERED_NIBS
        .lock()
        .retain(|(tv, _), _| *tv != ptr);
    TABLE_CACHED_ROW_VIEWS
        .lock()
        .retain(|&(tv, _), &mut rv| tv != ptr && rv != ptr);
    TABLE_CACHED_CELL_VIEWS
        .lock()
        .retain(|&(tv, _, _), &mut cv| tv != ptr && cv != ptr);
    OUTLINE_ITEM_LEVELS
        .lock()
        .retain(|&(tv, item), _| tv != ptr && item != ptr);
    OUTLINE_ITEM_PARENTS
        .lock()
        .retain(|&(tv, item), &mut parent| tv != ptr && item != ptr && parent != ptr);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cocoa_bindings_array_controller_two_way_sync_and_transformers() {
        let arr_ctrl = objc_alloc_init(
            (&raw const crate::objc_extra::OBJC_CLASS_NSARRAYCONTROLLER) as *mut c_void,
        );
        let item0 = objc_alloc_init((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
        let item1 = objc_alloc_init((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
        let svk_sel = sel_register_name(c"setValue:forKey:".as_ptr());
        let _ = msg_send2(
            item0,
            svk_sel,
            cf::create_cf_string_from_str("Opening Audio"),
            cf::create_cf_string_from_str("qName"),
        );
        let _ = msg_send2(
            item0,
            svk_sel,
            cf::K_CF_BOOLEAN_TRUE.0 as *mut c_void,
            cf::create_cf_string_from_str("armed"),
        );
        let _ = msg_send2(
            item1,
            svk_sel,
            cf::create_cf_string_from_str("Blackout Video"),
            cf::create_cf_string_from_str("qName"),
        );
        let _ = msg_send2(
            item1,
            svk_sel,
            cf::K_CF_BOOLEAN_FALSE.0 as *mut c_void,
            cf::create_cf_string_from_str("armed"),
        );

        let _ = msg_send1(arr_ctrl, sel_register_name(c"addObject:".as_ptr()), item0);
        let _ = msg_send1(arr_ctrl, sel_register_name(c"addObject:".as_ptr()), item1);
        let _ = msg_send1(
            arr_ctrl,
            sel_register_name(c"setSelectionIndex:".as_ptr()),
            0usize as *mut c_void,
        );

        let tf = objc_alloc_init((&raw const OBJC_CLASS_NSTEXTFIELD) as *mut c_void);
        let btn = objc_alloc_init((&raw const OBJC_CLASS_NSBUTTON) as *mut c_void);
        let bind_sel = sel_register_name(c"bind:toObject:withKeyPath:options:".as_ptr());
        let bind_fn: extern "C" fn(
            *mut c_void,
            *const c_char,
            *mut c_void,
            *mut c_void,
            *mut c_void,
            *mut c_void,
        ) = unsafe { core::mem::transmute(objc_msg_send as *const ()) };

        bind_fn(
            tf,
            bind_sel,
            cf::create_cf_string_from_str("value"),
            arr_ctrl,
            cf::create_cf_string_from_str("selection.qName"),
            core::ptr::null_mut(),
        );
        let opts = cf::cf_dictionary_create_mutable(
            core::ptr::null(),
            1,
            core::ptr::null(),
            core::ptr::null(),
        );
        cf::cf_dictionary_set_value(
            opts,
            cf::create_cf_string_from_str("NSValueTransformerName"),
            cf::create_cf_string_from_str("NSNegateBoolean"),
        );
        bind_fn(
            btn,
            bind_sel,
            cf::create_cf_string_from_str("hidden"),
            arr_ctrl,
            cf::create_cf_string_from_str("selection.armed"),
            opts,
        );

        assert_eq!(
            cf::read_cf_string(msg_send0(tf, c"stringValue")).as_deref(),
            Some("Opening Audio")
        );
        assert_eq!(msg_send0(btn, c"isHidden") as usize, 0);

        let _ = msg_send1(
            arr_ctrl,
            sel_register_name(c"setSelectionIndex:".as_ptr()),
            1usize as *mut c_void,
        );
        assert_eq!(
            cf::read_cf_string(msg_send0(tf, c"stringValue")).as_deref(),
            Some("Blackout Video")
        );
        assert_eq!(msg_send0(btn, c"isHidden") as usize, 1);

        // Two-way reverse binding: editing textField pushes back into item1.qName
        let _ = msg_send1(
            tf,
            sel_register_name(c"setStringValue:".as_ptr()),
            cf::create_cf_string_from_str("Finale Curtain"),
        );
        let updated = msg_send1(
            item1,
            sel_register_name(c"valueForKey:".as_ptr()),
            cf::create_cf_string_from_str("qName"),
        );
        assert_eq!(cf::read_cf_string(updated).as_deref(), Some("Finale Curtain"));

        let info = msg_send1(
            tf,
            sel_register_name(c"infoForBinding:".as_ptr()),
            cf::create_cf_string_from_str("value"),
        );
        assert!(!info.is_null());
        let _ = msg_send1(
            tf,
            sel_register_name(c"unbind:".as_ptr()),
            cf::create_cf_string_from_str("value"),
        );
        assert!(
            msg_send1(
                tf,
                sel_register_name(c"infoForBinding:".as_ptr()),
                cf::create_cf_string_from_str("value")
            )
            .is_null()
        );
    }

    #[test]
    fn table_view_register_nib_instantiates_cell_view_and_bindings() {
        use crate::nib::NibValue;
        use crate::nib::NibValue::Object as O;
        let s = |v: &str| NibValue::Data(v.as_bytes().to_vec());

        let cell_bytes = crate::nib::tests::build_archive(&[
            /* 0 */ ("NSIBObjectData", vec![
                ("NSRoot", O(1)),
                ("NSObjectsKeys", O(2)),
                ("NSObjectsValues", O(3)),
                ("NSConnections", O(4)),
            ]),
            /* 1 */ ("NSCustomObject", vec![("NSClassName", O(5))]),
            /* 2 */ ("NSArray", vec![("UINibEncoderEmptyKey", O(6))]),
            /* 3 */ ("NSArray", vec![("UINibEncoderEmptyKey", O(1))]),
            /* 4 */ ("NSArray", vec![("UINibEncoderEmptyKey", O(7))]),
            /* 5 */ ("NSString", vec![("NS.bytes", s("NSObject"))]),
            /* 6 */ ("NSTableCellView", vec![
                ("NSIdentifier", O(8)),
                ("NSFrameSize", O(9)),
                ("NSSubviews", O(10)),
            ]),
            /* 7 */ ("NSNibOutletConnector", vec![
                ("NSSource", O(6)),
                ("NSDestination", O(11)),
                ("NSLabel", O(12)),
            ]),
            /* 8  */ ("NSString", vec![("NS.bytes", s("CueTitleCell"))]),
            /* 9  */ ("NSString", vec![("NS.bytes", s("{240, 22}"))]),
            /* 10 */ ("NSArray", vec![("UINibEncoderEmptyKey", O(11))]),
            /* 11 */ ("NSTextField", vec![("NSFrame", O(13)), ("NSTitle", O(14))]),
            /* 12 */ ("NSString", vec![("NS.bytes", s("textField"))]),
            /* 13 */ ("NSString", vec![("NS.bytes", s("{{4, 2}, {232, 18}}"))]),
            /* 14 */ ("NSString", vec![("NS.bytes", s("Prototype Label"))]),
        ]);

        let ns_data = cf::cf_data_create(
            core::ptr::null(),
            cell_bytes.as_ptr(),
            cell_bytes.len() as isize,
        );
        let nib_obj = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSNIB) as *mut c_void);
        let nib_obj = msg_send2(
            nib_obj,
            sel_register_name(c"initWithNibData:bundle:".as_ptr()),
            ns_data,
            core::ptr::null_mut(),
        );
        assert!(!nib_obj.is_null());

        let tv =
            objc_alloc_init((&raw const crate::objc_extra::OBJC_CLASS_NSTABLEVIEW) as *mut c_void);
        let _ = msg_send2(
            tv,
            sel_register_name(c"registerNib:forIdentifier:".as_ptr()),
            nib_obj,
            cf::create_cf_string_from_str("CueTitleCell"),
        );

        let cell = msg_send2(
            tv,
            sel_register_name(c"makeViewWithIdentifier:owner:".as_ptr()),
            cf::create_cf_string_from_str("CueTitleCell"),
            core::ptr::null_mut(),
        );
        assert!(!cell.is_null());
        assert_eq!(
            cf::read_cf_string(msg_send0(cell, c"identifier")).as_deref(),
            Some("CueTitleCell")
        );
        let tf = msg_send0(cell, c"textField");
        assert!(!tf.is_null());
        assert_eq!(
            cf::read_cf_string(msg_send0(tf, c"stringValue")).as_deref(),
            Some("Prototype Label")
        );
    }

    #[test]
    fn outline_view_recursive_expansion_and_split_view_constraints() {
        static GROUP_PTR: AtomicUsize = AtomicUsize::new(0);
        static CHILD_PTR: AtomicUsize = AtomicUsize::new(0);
        static SPLIT_RESIZED: AtomicBool = AtomicBool::new(false);

        extern "C" fn ds_num_children(
            _self: *mut c_void,
            _sel: *const c_char,
            _ov: *mut c_void,
            item: *mut c_void,
        ) -> isize {
            if item.is_null() {
                1
            } else if item as usize == GROUP_PTR.load(Ordering::Acquire) {
                1
            } else {
                0
            }
        }
        extern "C" fn ds_child_of_item(
            _self: *mut c_void,
            _sel: *const c_char,
            _ov: *mut c_void,
            _idx: isize,
            item: *mut c_void,
        ) -> *mut c_void {
            if item.is_null() {
                GROUP_PTR.load(Ordering::Acquire) as *mut c_void
            } else {
                CHILD_PTR.load(Ordering::Acquire) as *mut c_void
            }
        }

        let ds_cls = objc_allocate_class_pair(
            &raw const OBJC_CLASS_NSOBJECT,
            c"TestOutlineDataSource27".as_ptr(),
            0,
        );
        objc_class_add_method(
            ds_cls,
            sel_register_name(c"outlineView:numberOfChildrenOfItem:".as_ptr()),
            ds_num_children as *const c_void,
            c"q@:@@".as_ptr(),
        );
        objc_class_add_method(
            ds_cls,
            sel_register_name(c"outlineView:child:ofItem:".as_ptr()),
            ds_child_of_item as *const c_void,
            c"@@:@q@".as_ptr(),
        );
        objc_register_class_pair(ds_cls);

        let group = objc_alloc_init((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
        let child = objc_alloc_init((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
        GROUP_PTR.store(group as usize, Ordering::Release);
        CHILD_PTR.store(child as usize, Ordering::Release);

        let ds = objc_alloc_init(ds_cls);
        let ov =
            objc_alloc_init((&raw const crate::objc_extra::OBJC_CLASS_NSOUTLINEVIEW) as *mut c_void);
        let _ = msg_send1(ov, sel_register_name(c"setDataSource:".as_ptr()), ds);
        let _ = msg_send0(ov, c"reloadData");
        assert_eq!(msg_send0(ov, c"numberOfRows") as usize, 1);
        assert_eq!(
            msg_send1(ov, sel_register_name(c"isExpandable:".as_ptr()), group) as usize,
            1
        );
        assert_eq!(
            msg_send1(ov, sel_register_name(c"isExpandable:".as_ptr()), child) as usize,
            0
        );

        let _ = msg_send1(ov, sel_register_name(c"expandItem:".as_ptr()), group);
        assert_eq!(msg_send0(ov, c"numberOfRows") as usize, 2);
        assert_eq!(
            msg_send1(ov, sel_register_name(c"levelForItem:".as_ptr()), group) as isize,
            0
        );
        assert_eq!(
            msg_send1(ov, sel_register_name(c"levelForItem:".as_ptr()), child) as isize,
            1
        );
        assert_eq!(
            msg_send1(ov, sel_register_name(c"levelForRow:".as_ptr()), 1usize as *mut c_void)
                as isize,
            1
        );
        assert_eq!(
            msg_send1(ov, sel_register_name(c"parentForItem:".as_ptr()), child),
            group
        );

        extern "C" fn sv_min_coord(
            _self: *mut c_void,
            _sel: *const c_char,
            _sv: *mut c_void,
            _proposed: f64,
            _idx: isize,
        ) -> f64 {
            120.0
        }
        extern "C" fn sv_max_coord(
            _self: *mut c_void,
            _sel: *const c_char,
            _sv: *mut c_void,
            _proposed: f64,
            _idx: isize,
        ) -> f64 {
            360.0
        }
        extern "C" fn sv_did_resize(_self: *mut c_void, _sel: *const c_char, _notif: *mut c_void) {
            SPLIT_RESIZED.store(true, Ordering::Release);
        }

        let sv_del_cls = objc_allocate_class_pair(
            &raw const OBJC_CLASS_NSOBJECT,
            c"TestSplitDelegate27".as_ptr(),
            0,
        );
        objc_class_add_method(
            sv_del_cls,
            sel_register_name(c"splitView:constrainMinCoordinate:ofSubviewAt:".as_ptr()),
            sv_min_coord as *const c_void,
            c"d@:@dq".as_ptr(),
        );
        objc_class_add_method(
            sv_del_cls,
            sel_register_name(c"splitView:constrainMaxCoordinate:ofSubviewAt:".as_ptr()),
            sv_max_coord as *const c_void,
            c"d@:@dq".as_ptr(),
        );
        objc_class_add_method(
            sv_del_cls,
            sel_register_name(c"splitViewDidResizeSubviews:".as_ptr()),
            sv_did_resize as *const c_void,
            c"v@:@".as_ptr(),
        );
        objc_register_class_pair(sv_del_cls);

        let sv =
            objc_alloc_init((&raw const crate::objc_extra::OBJC_CLASS_NSSPLITVIEW) as *mut c_void);
        let pane0 = objc_alloc_init((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
        let pane1 = objc_alloc_init((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
        WINDOW_FRAMES.lock().insert(
            sv as usize,
            darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                size: darwin_gui::coregraphics::CGSize {
                    width: 500.0,
                    height: 500.0,
                },
            },
        );
        let _ = msg_send1(
            sv,
            sel_register_name(c"setVertical:".as_ptr()),
            1usize as *mut c_void,
        );
        let _ = msg_send1(sv, sel_register_name(c"addSubview:".as_ptr()), pane0);
        let _ = msg_send1(sv, sel_register_name(c"addSubview:".as_ptr()), pane1);
        let sv_del = objc_alloc_init(sv_del_cls);
        let _ = msg_send1(sv, sel_register_name(c"setDelegate:".as_ptr()), sv_del);

        let set_pos_fn: extern "C" fn(*mut c_void, *const c_char, f64, isize) =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        set_pos_fn(
            sv,
            sel_register_name(c"setPosition:ofDividerAtIndex:".as_ptr()),
            40.0,
            0,
        );
        let p0_w = WINDOW_FRAMES
            .lock()
            .get(&(pane0 as usize))
            .unwrap()
            .size.width;
        assert!(
            (p0_w - 120.0).abs() < 1e-6,
            "expected clamped min 120.0, got {p0_w}"
        );
        assert!(SPLIT_RESIZED.load(Ordering::Acquire));
    }
}
