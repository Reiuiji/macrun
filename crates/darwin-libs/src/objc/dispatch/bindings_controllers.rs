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
        // --- NSKeyValueBindingCreation & NSEditor ---
        "bind:toObject:withKeyPath:options:" => {
            if let (Some(binding), Some(kp)) = (
                cf::read_cf_string(a1),
                cf::read_cf_string(a3 as *mut c_void),
            ) {
                establish_binding(
                    self_obj,
                    &binding,
                    a2 as *mut c_void,
                    &kp,
                    a4 as *mut c_void,
                );
            }
            core::ptr::null_mut()
        }
        "unbind:" => {
            if !self_obj.is_null() {
                if let Some(binding) = cf::read_cf_string(a1) {
                    remove_binding(self_obj as usize, &binding);
                }
            }
            core::ptr::null_mut()
        }
        "infoForBinding:" => {
            if self_obj.is_null() {
                return core::ptr::null_mut();
            }
            if let Some(binding) = cf::read_cf_string(a1) {
                binding_info_dictionary(self_obj as usize, &binding)
            } else {
                core::ptr::null_mut()
            }
        }
        "exposedBindings" => {
            let names = [
                "value",
                "title",
                "enabled",
                "hidden",
                "editable",
                "content",
                "contentArray",
                "contentValues",
                "selectedIndex",
                "selectedTag",
                "selectedValue",
                "selectionIndexes",
            ];
            let ptrs: Vec<*const c_void> = names
                .iter()
                .map(|n| cf::create_cf_string_from_str(n) as *const c_void)
                .collect();
            cf::cf_array_create(
                core::ptr::null(),
                ptrs.as_ptr(),
                ptrs.len() as isize,
                core::ptr::null(),
            )
        }
        "optionDescriptionsForBinding:" => cf::cf_array_create(
            core::ptr::null(),
            core::ptr::null(),
            0,
            core::ptr::null(),
        ),
        "valueClassForBinding:" => (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void,
        "commitEditing" => 1usize as *mut c_void,
        "discardEditing" | "objectDidBeginEditing:" | "objectDidEndEditing:" => {
            core::ptr::null_mut()
        }

        // --- NSObjectController / NSArrayController / NSUserDefaultsController ---
        "sharedUserDefaultsController" => shared_user_defaults_controller(),
        "initWithContent:" => {
            if !self_obj.is_null() && !is_objc_class(self_obj) {
                let kind = infer_controller_kind(self_obj).unwrap_or(ControllerKind::Object);
                let _ = init_controller_instance(self_obj as usize, kind, true, true);
                controller_set_content(self_obj, a1);
            }
            self_obj
        }
        "content" => {
            if let Some((_, content_ptr)) = USER_NOTIFICATION_REQUESTS.lock().get(&(self_obj as usize)).cloned() {
                return content_ptr as *mut c_void;
            }
            let Some(st) = ensure_controller_state(self_obj) else {
                return core::ptr::null_mut();
            };
            if matches!(st.kind, ControllerKind::Array | ControllerKind::Tree) && st.content == 0 {
                let ptrs: Vec<*const c_void> =
                    st.items.iter().map(|&p| p as *const c_void).collect();
                return cf::cf_array_create(
                    core::ptr::null(),
                    ptrs.as_ptr(),
                    ptrs.len() as isize,
                    core::ptr::null(),
                );
            }
            st.content as *mut c_void
        }
        "setContent:" => {
            controller_set_content(self_obj, a1);
            core::ptr::null_mut()
        }
        "selection" => {
            ensure_controller_state(self_obj)
                .map(|st| st.selection_proxy as *mut c_void)
                .unwrap_or(core::ptr::null_mut())
        }
        "selectedObjects" => {
            let items = if ensure_controller_state(self_obj).is_some() {
                controller_selected_items(self_obj as usize)
            } else {
                Vec::new()
            };
            let ptrs: Vec<*const c_void> = items.into_iter().map(|p| p as *const c_void).collect();
            cf::cf_array_create(
                core::ptr::null(),
                ptrs.as_ptr(),
                ptrs.len() as isize,
                core::ptr::null(),
            )
        }
        "arrangedObjects" => {
            let Some(st) = ensure_controller_state(self_obj) else {
                return cf::cf_array_create(
                    core::ptr::null(),
                    core::ptr::null(),
                    0,
                    core::ptr::null(),
                );
            };
            let arranged = compute_arranged_items(&st);
            let ptrs: Vec<*const c_void> = arranged.iter().map(|&p| p as *const c_void).collect();
            cf::cf_array_create(
                core::ptr::null(),
                ptrs.as_ptr(),
                ptrs.len() as isize,
                core::ptr::null(),
            )
        }
        "filterPredicate" => {
            ensure_controller_state(self_obj)
                .map(|st| st.filter_predicate as *mut c_void)
                .unwrap_or(core::ptr::null_mut())
        }
        "setFilterPredicate:" => {
            if let Some(mut st) = ensure_controller_state(self_obj) {
                st.filter_predicate = a1 as usize;
                OBJECT_CONTROLLERS.lock().insert(self_obj as usize, st);
                notify_kvo_and_bindings(self_obj, "arrangedObjects");
            }
            core::ptr::null_mut()
        }
        "sortDescriptors" => {
            let sds = ensure_controller_state(self_obj)
                .map(|st| st.sort_descriptors)
                .unwrap_or_default();
            let ptrs: Vec<*const c_void> = sds.iter().map(|&p| p as *const c_void).collect();
            cf::cf_array_create(
                core::ptr::null(),
                ptrs.as_ptr(),
                ptrs.len() as isize,
                core::ptr::null(),
            )
        }
        "setSortDescriptors:" => {
            if let Some(mut st) = ensure_controller_state(self_obj) {
                let mut sds = Vec::new();
                if !a1.is_null() {
                    let n = cf::cf_array_get_count(a1);
                    for i in 0..n {
                        let p = cf::cf_array_get_value_at_index(a1, i) as usize;
                        if p != 0 {
                            sds.push(p);
                        }
                    }
                }
                st.sort_descriptors = sds;
                OBJECT_CONTROLLERS.lock().insert(self_obj as usize, st);
                notify_kvo_and_bindings(self_obj, "arrangedObjects");
            }
            core::ptr::null_mut()
        }
        "selectNext:" | "selectPrevious:" => {
            if let Some(mut st) = ensure_controller_state(self_obj) {
                let len = compute_arranged_items(&st).len();
                if len > 0 {
                    let cur = st.selection_indexes.first().copied().unwrap_or(0);
                    let next = if sname == "selectNext:" {
                        (cur + 1).min(len - 1)
                    } else {
                        cur.saturating_sub(1)
                    };
                    st.selection_indexes = vec![next];
                    OBJECT_CONTROLLERS.lock().insert(self_obj as usize, st);
                    notify_kvo_and_bindings(self_obj, "selectionIndexes");
                    notify_kvo_and_bindings(self_obj, "selectedObjects");
                    notify_kvo_and_bindings(self_obj, "selection");
                }
            }
            core::ptr::null_mut()
        }
        "sortDescriptorWithKey:ascending:" | "initWithKey:ascending:" => {
            let sd = if sname == "sortDescriptorWithKey:ascending:" || is_objc_class(self_obj) {
                objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void)
            } else {
                self_obj
            };
            let key = cf::read_cf_string(a1).unwrap_or_default();
            let asc = (a2 & 0xff) != 0;
            if !sd.is_null() {
                SORT_DESCRIPTORS.lock().insert(sd as usize, (key, asc));
            }
            sd
        }
        "ascending" => {
            let asc = SORT_DESCRIPTORS
                .lock()
                .get(&(self_obj as usize))
                .map(|(_, a)| *a)
                .unwrap_or(true);
            (if asc { 1usize } else { 0usize }) as *mut c_void
        }
        "compareObject:toObject:" => {
            let ord = compare_objects_with_sort_descriptor(a1, a2 as *mut c_void, self_obj as usize);
            (ord as usize) as *mut c_void
        }
        "selectionIndexes" => {
            let idxs = ensure_controller_state(self_obj)
                .map(|st| {
                    if st.selection_indexes.is_empty()
                        && st.avoids_empty_selection
                        && !st.items.is_empty()
                    {
                        vec![0]
                    } else {
                        st.selection_indexes
                    }
                })
                .unwrap_or_default();
            let iset = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSINDEXSET) as *mut c_void);
            if !iset.is_null() {
                INDEX_SETS.lock().insert(iset as usize, idxs);
            }
            iset
        }
        "setSelectionIndexes:" => {
            let ok = if let Some(mut st) = ensure_controller_state(self_obj) {
                let mut new_idxs = INDEX_SETS
                    .lock()
                    .get(&(a1 as usize))
                    .cloned()
                    .unwrap_or_default();
                new_idxs.retain(|&idx| idx < st.items.len());
                if new_idxs.is_empty() && st.avoids_empty_selection && !st.items.is_empty() {
                    new_idxs.push(0);
                }
                st.selection_indexes = new_idxs;
                OBJECT_CONTROLLERS.lock().insert(self_obj as usize, st);
                notify_kvo_and_bindings(self_obj, "selectionIndexes");
                notify_kvo_and_bindings(self_obj, "selectionIndex");
                notify_kvo_and_bindings(self_obj, "selection");
                notify_kvo_and_bindings(self_obj, "selectedObjects");
                true
            } else {
                false
            };
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "selectionIndex" => {
            const NS_NOT_FOUND: usize = 0x7fff_ffff_ffff_ffff;
            let idx = ensure_controller_state(self_obj)
                .and_then(|st| {
                    st.selection_indexes.first().copied().or_else(|| {
                        if st.avoids_empty_selection && !st.items.is_empty() {
                            Some(0)
                        } else {
                            None
                        }
                    })
                })
                .unwrap_or(NS_NOT_FOUND);
            idx as *mut c_void
        }
        "setSelectionIndex:" => {
            let idx = a1 as usize;
            let ok = if let Some(mut st) = ensure_controller_state(self_obj) {
                if idx < st.items.len() {
                    st.selection_indexes = vec![idx];
                } else if st.avoids_empty_selection && !st.items.is_empty() {
                    st.selection_indexes = vec![0];
                } else {
                    st.selection_indexes.clear();
                }
                OBJECT_CONTROLLERS.lock().insert(self_obj as usize, st);
                notify_kvo_and_bindings(self_obj, "selectionIndexes");
                notify_kvo_and_bindings(self_obj, "selectionIndex");
                notify_kvo_and_bindings(self_obj, "selection");
                notify_kvo_and_bindings(self_obj, "selectedObjects");
                true
            } else {
                false
            };
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "addObjects:" => {
            if !a1.is_null() && cf::cf_get_type_id(a1) == cf::cf_array_get_type_id() {
                let n = cf::cf_array_get_count(a1).max(0);
                for i in 0..n {
                    let elem = cf::cf_array_get_value_at_index(a1, i) as *mut c_void;
                    controller_add_object(self_obj, elem);
                }
            }
            core::ptr::null_mut()
        }
        "removeObjects:" => {
            if !a1.is_null() && cf::cf_get_type_id(a1) == cf::cf_array_get_type_id() {
                let n = cf::cf_array_get_count(a1).max(0);
                for i in 0..n {
                    let elem = cf::cf_array_get_value_at_index(a1, i) as *mut c_void;
                    controller_remove_object(self_obj, elem);
                }
            }
            core::ptr::null_mut()
        }
        "insertObject:atArrangedObjectIndex:" => {
            if !a1.is_null() {
                if let Some(mut st) = ensure_controller_state(self_obj) {
                    let pos = a2.min(st.items.len());
                    st.items.insert(pos, a1 as usize);
                    if st.selects_inserted {
                        st.selection_indexes = vec![pos];
                    }
                    OBJECT_CONTROLLERS.lock().insert(self_obj as usize, st);
                    notify_kvo_and_bindings(self_obj, "arrangedObjects");
                    notify_kvo_and_bindings(self_obj, "selection");
                    notify_kvo_and_bindings(self_obj, "selectedObjects");
                }
            }
            core::ptr::null_mut()
        }
        "removeObjectAtArrangedObjectIndex:" => {
            if let Some(mut st) = ensure_controller_state(self_obj) {
                let idx = a1 as usize;
                if idx < st.items.len() {
                    let removed = st.items.remove(idx);
                    let _ = removed;
                    st.selection_indexes.retain(|&s| s < st.items.len());
                    if st.selection_indexes.is_empty()
                        && st.avoids_empty_selection
                        && !st.items.is_empty()
                    {
                        st.selection_indexes.push(idx.min(st.items.len() - 1));
                    }
                    OBJECT_CONTROLLERS.lock().insert(self_obj as usize, st);
                    notify_kvo_and_bindings(self_obj, "arrangedObjects");
                    notify_kvo_and_bindings(self_obj, "selection");
                    notify_kvo_and_bindings(self_obj, "selectedObjects");
                }
            }
            core::ptr::null_mut()
        }
        "newObject" => controller_new_object(self_obj),
        "add:" | "insert:" => {
            let obj = controller_new_object(self_obj);
            if !obj.is_null() {
                controller_add_object(self_obj, obj);
            }
            core::ptr::null_mut()
        }
        "remove:" => {
            let selected = controller_selected_items(self_obj as usize);
            for item in selected {
                controller_remove_object(self_obj, item as *mut c_void);
            }
            core::ptr::null_mut()
        }
        "canAdd" | "canInsert" => {
            let ok = ensure_controller_state(self_obj)
                .map(|s| s.editable)
                .unwrap_or(true);
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "canRemove" => {
            let ok = ensure_controller_state(self_obj)
                .map(|s| s.editable && !controller_selected_items(self_obj as usize).is_empty())
                .unwrap_or(false);
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "isEditable" => {
            if let Some(st) = ensure_controller_state(self_obj) {
                return (if st.editable { 1usize } else { 0usize }) as *mut c_void;
            }
            let ed = NIB_VIEW_META
                .lock()
                .get(&(self_obj as usize))
                .is_some_and(|m| {
                    matches!(
                        m.kind,
                        crate::nib::NibViewKind::TextField | crate::nib::NibViewKind::TextView
                    )
                });
            (if ed { 1usize } else { 0usize }) as *mut c_void
        }
        "setEditable:" => {
            let b = (a1 as usize & 0xff) != 0;
            if let Some(mut st) = ensure_controller_state(self_obj) {
                st.editable = b;
                OBJECT_CONTROLLERS.lock().insert(self_obj as usize, st);
            } else if let Some(m) = NIB_VIEW_META.lock().get_mut(&(self_obj as usize)) {
                if matches!(
                    m.kind,
                    crate::nib::NibViewKind::TextField | crate::nib::NibViewKind::Label
                ) {
                    m.kind = if b {
                        crate::nib::NibViewKind::TextField
                    } else {
                        crate::nib::NibViewKind::Label
                    };
                }
            }
            core::ptr::null_mut()
        }
        "avoidsEmptySelection" => {
            let b = ensure_controller_state(self_obj)
                .map(|s| s.avoids_empty_selection)
                .unwrap_or(true);
            (if b { 1usize } else { 0usize }) as *mut c_void
        }
        "setAvoidsEmptySelection:" => {
            if let Some(mut st) = ensure_controller_state(self_obj) {
                st.avoids_empty_selection = (a1 as usize & 0xff) != 0;
                OBJECT_CONTROLLERS.lock().insert(self_obj as usize, st);
            }
            core::ptr::null_mut()
        }
        "selectsInsertedObjects" => {
            let b = ensure_controller_state(self_obj)
                .map(|s| s.selects_inserted)
                .unwrap_or(true);
            (if b { 1usize } else { 0usize }) as *mut c_void
        }
        "setSelectsInsertedObjects:" => {
            if let Some(mut st) = ensure_controller_state(self_obj) {
                st.selects_inserted = (a1 as usize & 0xff) != 0;
                OBJECT_CONTROLLERS.lock().insert(self_obj as usize, st);
            }
            core::ptr::null_mut()
        }
        "preservesSelection" => {
            let b = ensure_controller_state(self_obj)
                .map(|s| s.preserves_selection)
                .unwrap_or(true);
            (if b { 1usize } else { 0usize }) as *mut c_void
        }
        "setPreservesSelection:" => {
            if let Some(mut st) = ensure_controller_state(self_obj) {
                st.preserves_selection = (a1 as usize & 0xff) != 0;
                OBJECT_CONTROLLERS.lock().insert(self_obj as usize, st);
            }
            core::ptr::null_mut()
        }
        "rearrangeObjects" => {
            notify_kvo_and_bindings(self_obj, "arrangedObjects");
            core::ptr::null_mut()
        }
        "objectClass" => {
            let name = ensure_controller_state(self_obj)
                .map(|s| s.object_class_name)
                .unwrap_or_else(|| "NSMutableDictionary".to_string());
            CString::new(name)
                .ok()
                .map(|cs| objc_look_up_class(cs.as_ptr()) as *mut c_void)
                .filter(|p| !p.is_null())
                .unwrap_or((&raw const OBJC_CLASS_NSDICTIONARY) as *mut c_void)
        }
        "setObjectClass:" => {
            if !a1.is_null() {
                if let Some(mut st) = ensure_controller_state(self_obj) {
                    let cls_name_cf = crate::objc::ns_string_from_class(a1);
                    if let Some(name) = cf::read_cf_string(cls_name_cf) {
                        if !name.is_empty() {
                            st.object_class_name = name;
                            OBJECT_CONTROLLERS.lock().insert(self_obj as usize, st);
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "values" => {
            let Some(mut st) = ensure_controller_state(self_obj) else {
                return core::ptr::null_mut();
            };
            if st.values_proxy == 0 {
                let vp = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void) as usize;
                if vp != 0 {
                    CONTROLLER_VALUES_PROXIES
                        .lock()
                        .insert(vp, self_obj as usize);
                    st.values_proxy = vp;
                    OBJECT_CONTROLLERS.lock().insert(self_obj as usize, st.clone());
                }
            }
            st.values_proxy as *mut c_void
        }
        "defaults" => (&raw const NSUSERDEFAULTS_SINGLETON) as *mut c_void,
        "initialValues" => ensure_controller_state(self_obj)
            .map(|s| s.initial_values as *mut c_void)
            .unwrap_or(core::ptr::null_mut()),
        "setInitialValues:" => {
            if let Some(mut st) = ensure_controller_state(self_obj) {
                st.initial_values = a1 as usize;
                OBJECT_CONTROLLERS.lock().insert(self_obj as usize, st);
            }
            core::ptr::null_mut()
        }

        // --- NSValueTransformer ---
        "valueTransformerForName:" => {
            if let Some(name) = cf::read_cf_string(a1) {
                get_or_create_value_transformer(&name)
            } else {
                core::ptr::null_mut()
            }
        }
        "setValueTransformer:forName:" => {
            if let Some(name) = cf::read_cf_string(a2 as *mut c_void) {
                if a1.is_null() {
                    CUSTOM_VALUE_TRANSFORMERS.lock().remove(&name);
                } else {
                    CUSTOM_VALUE_TRANSFORMERS
                        .lock()
                        .insert(name, a1 as usize);
                }
            }
            core::ptr::null_mut()
        }
        "valueTransformerNames" => {
            let mut names = vec![
                "NSNegateBoolean".to_string(),
                "NSIsNil".to_string(),
                "NSIsNotNil".to_string(),
                "NSUnarchiveFromData".to_string(),
                "NSKeyedUnarchiveFromData".to_string(),
            ];
            for k in CUSTOM_VALUE_TRANSFORMERS.lock().keys() {
                if !names.contains(k) {
                    names.push(k.clone());
                }
            }
            let ptrs: Vec<*const c_void> = names
                .iter()
                .map(|n| cf::create_cf_string_from_str(n) as *const c_void)
                .collect();
            cf::cf_array_create(
                core::ptr::null(),
                ptrs.as_ptr(),
                ptrs.len() as isize,
                core::ptr::null(),
            )
        }
        "transformedValue:" => {
            if let Some(name) = BUILTIN_VALUE_TRANSFORMERS
                .lock()
                .get(&(self_obj as usize))
                .cloned()
            {
                apply_value_transformer(&name, a1, false)
            } else {
                a1
            }
        }
        "reverseTransformedValue:" => {
            if let Some(name) = BUILTIN_VALUE_TRANSFORMERS
                .lock()
                .get(&(self_obj as usize))
                .cloned()
            {
                apply_value_transformer(&name, a1, true)
            } else {
                a1
            }
        }
        "allowsReverseTransformation" => 1usize as *mut c_void,
        "transformedValueClass" => (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void,

        // --- NSNib & NSTableView / NSOutlineView reusable cell nib APIs ---
        "initWithNibNamed:bundle:" => {
            if !self_obj.is_null() {
                if let Some(nib_name) = cf::read_cf_string(a1) {
                    let res_dir = resolve_bundle_resources_dir(a2 as *mut c_void);
                    let lang = std::env::var("LANG")
                        .ok()
                        .and_then(|l| l.split(['_', '.', '-']).next().map(str::to_string))
                        .filter(|l| !l.is_empty() && l != "C" && l != "POSIX")
                        .unwrap_or_else(|| "en".to_string());
                    if let Some(path) = crate::nib::locate_nib(&res_dir, &nib_name, &lang) {
                        if let Ok(bytes) = std::fs::read(&path) {
                            NSNIB_ARCHIVES.lock().insert(self_obj as usize, bytes);
                            return self_obj;
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "initWithNibData:bundle:" => {
            if !self_obj.is_null()
                && !a1.is_null()
                && cf::cf_get_type_id(a1) == cf::cf_data_get_type_id()
            {
                let len = cf::cf_data_get_length(a1).max(0) as usize;
                let ptr = cf::cf_data_get_byte_ptr(a1);
                if !ptr.is_null() && len > 0 {
                    let bytes = unsafe { std::slice::from_raw_parts(ptr, len) }.to_vec();
                    NSNIB_ARCHIVES.lock().insert(self_obj as usize, bytes);
                    return self_obj;
                }
            }
            core::ptr::null_mut()
        }
        "instantiateWithOwner:topLevelObjects:" | "instantiateNibWithOwner:topLevelObjects:" => {
            let bytes = NSNIB_ARCHIVES.lock().get(&(self_obj as usize)).cloned();
            let Some(bytes) = bytes else {
                return core::ptr::null_mut();
            };
            let (_, top_objs) = instantiate_nib_archive_bytes(&bytes, a1, false);
            if a2 != 0 && is_valid_ptr(a2) {
                let ptrs: Vec<*const c_void> =
                    top_objs.iter().map(|&p| p as *const c_void).collect();
                let arr = cf::cf_array_create(
                    core::ptr::null(),
                    ptrs.as_ptr(),
                    ptrs.len() as isize,
                    core::ptr::null(),
                );
                unsafe { *(a2 as *mut *mut c_void) = arr };
            }
            1usize as *mut c_void
        }
        "registerNib:forIdentifier:" => {
            if !self_obj.is_null() {
                if let Some(id) = cf::read_cf_string(a2 as *mut c_void) {
                    if !id.is_empty() {
                        if a1.is_null() {
                            TABLE_REGISTERED_NIBS
                                .lock()
                                .remove(&(self_obj as usize, id));
                        } else if let Some(bytes) =
                            NSNIB_ARCHIVES.lock().get(&(a1 as usize)).cloned()
                        {
                            TABLE_REGISTERED_NIBS
                                .lock()
                                .insert((self_obj as usize, id), bytes);
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "registeredNibsByIdentifier" => {
            let tv = self_obj as usize;
            let pairs: Vec<(String, Vec<u8>)> = TABLE_REGISTERED_NIBS
                .lock()
                .iter()
                .filter(|((t, _), _)| *t == tv)
                .map(|((_, id), b)| (id.clone(), b.clone()))
                .collect();
            let dict = cf::cf_dictionary_create_mutable(
                core::ptr::null(),
                pairs.len() as isize,
                core::ptr::null(),
                core::ptr::null(),
            );
            for (id, bytes) in pairs {
                let nib_obj =
                    objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSNIB) as *mut c_void);
                if !nib_obj.is_null() {
                    NSNIB_ARCHIVES.lock().insert(nib_obj as usize, bytes);
                    let k = cf::create_cf_string_from_str(&id);
                    cf::cf_dictionary_set_value(
                        dict,
                        k as *const c_void,
                        nib_obj as *const c_void,
                    );
                }
            }
            dict
        }
        "isExpandable:" => {
            let tv = self_obj as usize;
            let ds = TABLE_DATASOURCES
                .lock()
                .get(&tv)
                .copied()
                .or_else(|| WINDOW_DELEGATES.lock().get(&tv).copied())
                .unwrap_or(0);
            if ds == 0 {
                return core::ptr::null_mut();
            }
            let exp_sel = sel_register_name(c"outlineView:isItemExpandable:".as_ptr());
            let exp_imp = resolve_macho_imp(ds as *mut c_void, exp_sel);
            if exp_imp != 0 {
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> u8 =
                    unsafe { core::mem::transmute(exp_imp) };
                let ok = f(ds as *mut c_void, exp_sel, self_obj, a1) != 0;
                return (if ok { 1usize } else { 0usize }) as *mut c_void;
            }
            let num_sel = sel_register_name(c"outlineView:numberOfChildrenOfItem:".as_ptr());
            let num_imp = resolve_macho_imp(ds as *mut c_void, num_sel);
            if num_imp != 0 {
                let f: extern "C" fn(
                    *mut c_void,
                    *const c_char,
                    *mut c_void,
                    *mut c_void,
                ) -> isize = unsafe { core::mem::transmute(num_imp) };
                let n = f(ds as *mut c_void, num_sel, self_obj, a1);
                return (if n > 0 { 1usize } else { 0usize }) as *mut c_void;
            }
            core::ptr::null_mut()
        }

        // --- NSSplitView properties ---
        "setVertical:" => {
            let vert = (a1 as usize & 0xff) != 0;
            let mut g = NIB_VIEW_META.lock();
            let meta = g.entry(self_obj as usize).or_insert_with(|| NibViewMeta {
                kind: crate::nib::NibViewKind::Container,
                class_name: "NSSplitView".to_string(),
                title: String::new(),
                image_name: String::new(),
                bordered: false,
                is_default: false,
                is_vertical: vert,
                segments: Vec::new(),
                columns: Vec::new(),
                font_size: 0.0,
                alignment: 4,
                action: 0,
                target: 0,
            });
            meta.is_vertical = vert;
            core::ptr::null_mut()
        }
        "dividerStyle" => 2usize as *mut c_void, // NSSplitViewDividerStyleThin
        "setDividerStyle:" => core::ptr::null_mut(),

        _ => {
            *handled = false;
            core::ptr::null_mut()
        }
    }
}

fn resolve_bundle_resources_dir(bundle: *mut c_void) -> std::path::PathBuf {
    if !bundle.is_null() {
        let res_url = msg_send0(bundle, c"resourcePath");
        if let Some(p) = cf::read_cf_string(res_url) {
            let translated = darwin_sys::vfs::translate_path_str(&p);
            let pb = std::path::PathBuf::from(&translated);
            if pb.exists() {
                return pb;
            }
            let raw_pb = std::path::PathBuf::from(&p);
            if raw_pb.exists() {
                return raw_pb;
            }
        }
    }
    main_bundle_root().join("Contents/Resources")
}

pub(super) const SELECTORS: &[&str] = &[
    "bind:toObject:withKeyPath:options:",
    "unbind:",
    "infoForBinding:",
    "exposedBindings",
    "optionDescriptionsForBinding:",
    "valueClassForBinding:",
    "commitEditing",
    "discardEditing",
    "objectDidBeginEditing:",
    "objectDidEndEditing:",
    "sharedUserDefaultsController",
    "initWithContent:",
    "content",
    "setContent:",
    "selection",
    "selectedObjects",
    "arrangedObjects",
    "filterPredicate",
    "setFilterPredicate:",
    "sortDescriptors",
    "setSortDescriptors:",
    "selectNext:",
    "selectPrevious:",
    "sortDescriptorWithKey:ascending:",
    "initWithKey:ascending:",
    "ascending",
    "compareObject:toObject:",
    "selectionIndexes",
    "setSelectionIndexes:",
    "selectionIndex",
    "setSelectionIndex:",
    "addObjects:",
    "removeObjects:",
    "insertObject:atArrangedObjectIndex:",
    "removeObjectAtArrangedObjectIndex:",
    "newObject",
    "add:",
    "insert:",
    "remove:",
    "canAdd",
    "canInsert",
    "canRemove",
    "isEditable",
    "setEditable:",
    "avoidsEmptySelection",
    "setAvoidsEmptySelection:",
    "selectsInsertedObjects",
    "setSelectsInsertedObjects:",
    "preservesSelection",
    "setPreservesSelection:",
    "rearrangeObjects",
    "objectClass",
    "setObjectClass:",
    "values",
    "defaults",
    "initialValues",
    "setInitialValues:",
    "valueTransformerForName:",
    "setValueTransformer:forName:",
    "valueTransformerNames",
    "transformedValue:",
    "reverseTransformedValue:",
    "allowsReverseTransformation",
    "transformedValueClass",
    "initWithNibNamed:bundle:",
    "initWithNibData:bundle:",
    "instantiateWithOwner:topLevelObjects:",
    "instantiateNibWithOwner:topLevelObjects:",
    "registerNib:forIdentifier:",
    "registeredNibsByIdentifier",
    "isExpandable:",
    "setVertical:",
    "dividerStyle",
    "setDividerStyle:",
];
