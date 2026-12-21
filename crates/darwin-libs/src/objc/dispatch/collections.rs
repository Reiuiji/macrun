use crate::objc::*;
use super::MsgArgs;

fn objc_items_equal(a: usize, b: usize) -> bool {
    if a == b {
        return true;
    }
    if a == 0 || b == 0 {
        return false;
    }
    let nv = {
        let g = NONRETAINED_VALUES.lock();
        match (g.get(&a), g.get(&b)) {
            (Some(&va), Some(&vb)) => Some(va == vb),
            _ => None,
        }
    };
    if let Some(same_ptr) = nv {
        return same_ptr;
    }
    cf::cf_equal(a as *const c_void, b as *const c_void) != 0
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
        "getCharacters:range:" => {
            cf::cf_string_get_characters(
                self_obj,
                cf::CfRange {
                    location: a2 as isize,
                    length: a3 as isize,
                },
                a1 as *mut u16,
            );
            core::ptr::null_mut()
        }
        "processInfo" => (&raw const NSPROCESSINFO_SINGLETON) as *mut c_void,
        "operatingSystemVersionString" => {
            cf::create_cf_string_from_str(darwin_sys::os_version::active_os_strings().os_version_str())
        }
        "mainBundle" => (&raw const NSBUNDLE_MAIN_SINGLETON) as *mut c_void,
        "bundleForClass:" => bundle_for_macho_class(a1),
        "localizedStringForKey:value:table:" => {
            let val_ptr = a2 as *mut c_void;
            if let Some(s) = cf::read_cf_string(val_ptr) {
                if !s.is_empty() {
                    return val_ptr;
                }
            }
            a1
        }
        "defaultCenter" => (&raw const NSNOTIFICATIONCENTER_SINGLETON) as *mut c_void,
        "standardUserDefaults" => (&raw const NSUSERDEFAULTS_SINGLETON) as *mut c_void,
        "defaultManager" => (&raw const NSFILEMANAGER_SINGLETON) as *mut c_void,
        "bundlePath" => {
            let root = bundle_root_for(self_obj);
            cf::create_cf_string_from_str(&root.to_string_lossy())
        }
        "bundleIdentifier" => {
            let root = bundle_root_for(self_obj);
            let info = bundle_info_plist_for(&root)
                .and_then(|p| std::fs::read_to_string(p).ok())
                .unwrap_or_default();
            let id = info_plist_string(&info, "CFBundleIdentifier")
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "dev.macrun.app".to_string());
            cf::create_cf_string_from_str(&id)
        }
        "infoDictionary" => {
            let url = if NSBUNDLE_PATHS.lock().contains_key(&(self_obj as usize)) {
                let s = cf::create_cf_string_from_str(&bundle_root_for(self_obj).to_string_lossy());
                cf::cf_url_create_with_file_system_path(core::ptr::null(), s, 0, 1)
            } else {
                cf::cf_bundle_copy_bundle_url(self_obj)
            };
            let dict = cf::cf_bundle_copy_info_dictionary_in_directory(url);
            if dict.is_null() {
                cf::cf_dictionary_create(
                    core::ptr::null(),
                    core::ptr::null(),
                    core::ptr::null(),
                    0,
                    core::ptr::null(),
                    core::ptr::null(),
                )
            } else {
                dict
            }
        }
        "objectForInfoDictionaryKey:" => {
            let url = if NSBUNDLE_PATHS.lock().contains_key(&(self_obj as usize)) {
                let s = cf::create_cf_string_from_str(&bundle_root_for(self_obj).to_string_lossy());
                cf::cf_url_create_with_file_system_path(core::ptr::null(), s, 0, 1)
            } else {
                cf::cf_bundle_copy_bundle_url(self_obj)
            };
            let dict = cf::cf_bundle_copy_info_dictionary_in_directory(url);
            if !dict.is_null() {
                let v = cf::cf_dictionary_get_value(dict, a1);
                if !v.is_null() {
                    return v as *mut c_void;
                }
            }
            if !NSBUNDLE_PATHS.lock().contains_key(&(self_obj as usize)) {
                cf::cf_bundle_get_value_for_info_key(self_obj, a1) as *mut c_void
            } else {
                core::ptr::null_mut()
            }
        }
        "executablePath" => cf::create_cf_string_from_str(&crate::get_executable_path()),
        "resourcePath" => {
            let res = bundle_resources_dir_for(&bundle_root_for(self_obj));
            cf::create_cf_string_from_str(&res.to_string_lossy())
        }
        "bundleURL" => {
            if NSBUNDLE_PATHS.lock().contains_key(&(self_obj as usize)) {
                let s = cf::create_cf_string_from_str(&bundle_root_for(self_obj).to_string_lossy());
                cf::cf_url_create_with_file_system_path(core::ptr::null(), s, 0, 1)
            } else {
                cf::cf_bundle_copy_bundle_url(self_obj)
            }
        }
        "executableURL" => cf::cf_bundle_copy_executable_url(self_obj),
        "resourceURL" => {
            let res = bundle_resources_dir_for(&bundle_root_for(self_obj));
            let s = cf::create_cf_string_from_str(&res.to_string_lossy());
            cf::cf_url_create_with_file_system_path(core::ptr::null(), s, 0, 1)
        }
        "path" => cf::cf_url_copy_file_system_path(self_obj, 0),
        "absoluteString" => cf::cf_url_get_string(self_obj),
        "fileSystemRepresentation" => {
            if cf::read_cf_string(self_obj).is_some() {
                return cf::cf_string_get_cstring_ptr(self_obj, 0x0800_0100) as *mut c_void;
            }
            let s = cf::cf_url_copy_file_system_path(self_obj, 0);
            cf::cf_string_get_cstring_ptr(s, 0x0800_0100) as *mut c_void
        }
        "UTF8String" => cf::cf_string_get_cstring_ptr(self_obj, 0x0800_0100) as *mut c_void,
        "length" => {
            let tid = cf::cf_get_type_id(self_obj);
            if tid == cf::cf_data_get_type_id() {
                cf::cf_data_get_length(self_obj) as usize as *mut c_void
            } else if tid == cf::cf_attributed_string_get_type_id() {
                cf::cf_attributed_string_get_length(self_obj) as usize as *mut c_void
            } else {
                cf::cf_string_get_length(self_obj) as usize as *mut c_void
            }
        }
        "appendBytes:length:" => {
            cf::cf_data_append_bytes(self_obj, a1 as *const u8, a2 as isize);
            core::ptr::null_mut()
        }
        "appendData:" => {
            if !a1.is_null() {
                let len = cf::cf_data_get_length(a1 as *const c_void);
                let ptr = cf::cf_data_get_byte_ptr(a1 as *const c_void);
                if !ptr.is_null() && len > 0 {
                    if a1 == self_obj {
                        let copy = unsafe { core::slice::from_raw_parts(ptr, len as usize) }.to_vec();
                        cf::cf_data_append_bytes(self_obj, copy.as_ptr(), copy.len() as isize);
                    } else {
                        cf::cf_data_append_bytes(self_obj, ptr, len);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "data" => {
            if is_objc_class(self_obj) {
                cf::cf_data_create_mutable(core::ptr::null(), 0)
            } else {
                core::ptr::null_mut()
            }
        }
        "isEqualToDictionary:" => {
            (cf::cf_equal(self_obj, a1) as usize) as *mut c_void
        }
        "bytes" | "mutableBytes" => cf::cf_data_get_byte_ptr(self_obj) as *mut c_void,
        "dataWithBytes:length:" | "initWithBytes:length:" => {
            cf::cf_data_create(core::ptr::null(), a1 as *const u8, a2 as isize)
        }
        "initWithBytesNoCopy:length:deallocator:" => {
            let d = cf::cf_data_create(core::ptr::null(), a1 as *const u8, a2 as isize);
            if a3 != 0 && is_valid_ptr(a3) {
                let invoke = unsafe { *((a3 + 16) as *const usize) };
                if invoke != 0 {
                    let f: extern "C" fn(*mut c_void, *mut c_void, usize) =
                        unsafe { core::mem::transmute(invoke) };
                    f(a3 as *mut c_void, a1, a2);
                }
            }
            d
        }
        "initWithBytesNoCopy:length:freeWhenDone:"
        | "dataWithBytesNoCopy:length:freeWhenDone:" => {
            let d = cf::cf_data_create(core::ptr::null(), a1 as *const u8, a2 as isize);
            if a3 != 0 && !a1.is_null() {
                unsafe { crate::free(a1) };
            }
            d
        }
        "initWithBytesNoCopy:length:" | "dataWithBytesNoCopy:length:" => {
            let d = cf::cf_data_create(core::ptr::null(), a1 as *const u8, a2 as isize);
            if !a1.is_null() {
                unsafe { crate::free(a1) };
            }
            d
        }
        "dataWithLength:" | "initWithLength:" => {
            let len = (a1 as usize).min(256 * 1024 * 1024) as isize;
            let d = cf::cf_data_create_mutable(core::ptr::null(), len);
            cf::cf_data_set_length(d, len);
            d
        }
        "setLength:" => {
            cf::cf_data_set_length(self_obj, (a1 as usize).min(256 * 1024 * 1024) as isize);
            core::ptr::null_mut()
        }
        "subdataWithRange:" => {
            // NSRange { location: usize, length: usize } passed in (a1, a2) on x86_64 SysV ABI.
            let loc = a1 as usize;
            let len = a2;
            let total = cf::cf_data_get_length(self_obj).max(0) as usize;
            let ptr = cf::cf_data_get_byte_ptr(self_obj);
            if ptr.is_null() || loc >= total || len == 0 {
                cf::cf_data_create(core::ptr::null(), core::ptr::null(), 0)
            } else {
                let take = len.min(total - loc);
                cf::cf_data_create(core::ptr::null(), unsafe { ptr.add(loc) }, take as isize)
            }
        }
        "getBytes:" => {
            let total = cf::cf_data_get_length(self_obj).max(0) as usize;
            let ptr = cf::cf_data_get_byte_ptr(self_obj);
            if !a1.is_null() && !ptr.is_null() && total > 0 {
                unsafe { core::ptr::copy_nonoverlapping(ptr, a1 as *mut u8, total) };
            }
            core::ptr::null_mut()
        }
        "getBytes:length:" => {
            let total = cf::cf_data_get_length(self_obj).max(0) as usize;
            let ptr = cf::cf_data_get_byte_ptr(self_obj);
            let take = a2.min(total);
            if !a1.is_null() && !ptr.is_null() && take > 0 {
                unsafe { core::ptr::copy_nonoverlapping(ptr, a1 as *mut u8, take) };
            }
            core::ptr::null_mut()
        }
        "getBytes:range:" => {
            // a1 = buffer, a2 = range.location, a3 = range.length
            let total = cf::cf_data_get_length(self_obj).max(0) as usize;
            let ptr = cf::cf_data_get_byte_ptr(self_obj);
            let loc = a2;
            let len = a3;
            if !a1.is_null() && !ptr.is_null() && loc < total && len > 0 {
                let take = len.min(total - loc);
                unsafe { core::ptr::copy_nonoverlapping(ptr.add(loc), a1 as *mut u8, take) };
            }
            core::ptr::null_mut()
        }
        "replaceBytesInRange:withBytes:length:" => {
            // SysV x86_64: a1 = range.location, a2 = range.length, a3 = bytes, a4 = replacementLength
            cf::cf_data_replace_bytes(
                self_obj,
                a1 as isize,
                a2 as isize,
                a3 as *const u8,
                a4 as isize,
            );
            core::ptr::null_mut()
        }
        "countByEnumeratingWithState:objects:count:" => {
            // NSFastEnumerationState: { state: usize, itemsPtr: *const *const c_void, mutationsPtr: *const usize, extra: [usize; 5] }
            #[repr(C)]
            struct FastEnumState {
                state: usize,
                items_ptr: *const *const c_void,
                mutations_ptr: *const usize,
                extra: [usize; 5],
            }
            static MUTATION_SENTINEL: usize = 1;
            if a1.is_null() {
                return core::ptr::null_mut();
            }
            let st = unsafe { &mut *(a1 as *mut FastEnumState) };
            let set_items: Option<Vec<usize>> = MUTABLE_SETS.lock().get(&(self_obj as usize)).cloned()
                .or_else(|| {
                    ENUMERATORS.lock().get(&(self_obj as usize)).map(|(v, _)| v.clone())
                })
                .or_else(|| {
                    if !self_obj.is_null()
                        && cf::cf_get_type_id(self_obj) == cf::cf_dictionary_get_type_id()
                    {
                        let n = cf::cf_dictionary_get_count(self_obj).max(0) as usize;
                        if n == 0 {
                            return Some(Vec::new());
                        }
                        let mut keys = vec![core::ptr::null::<c_void>(); n];
                        cf::cf_dictionary_get_keys_and_values(
                            self_obj,
                            keys.as_mut_ptr(),
                            core::ptr::null_mut(),
                        );
                        Some(keys.into_iter().map(|p| p as usize).collect())
                    } else {
                        None
                    }
                });
            let total = if let Some(ref items) = set_items {
                items.len()
            } else {
                cf::cf_array_get_count(self_obj).max(0) as usize
            };
            if st.state >= total || total == 0 {
                return core::ptr::null_mut();
            }
            let buf = a2 as *mut *const c_void;
            let cap = a3;
            if buf.is_null() || cap == 0 {
                return core::ptr::null_mut();
            }
            let take = (total - st.state).min(cap);
            for i in 0..take {
                let item = if let Some(ref items) = set_items {
                    items[st.state + i] as *const c_void
                } else {
                    cf::cf_array_get_value_at_index(self_obj, (st.state + i) as isize)
                };
                unsafe { *buf.add(i) = item };
            }
            st.items_ptr = buf;
            st.mutations_ptr = &raw const MUTATION_SENTINEL;
            st.state += take;
            take as *mut c_void
        }
        "count" => {
            let set_len = MUTABLE_SETS.lock().get(&(self_obj as usize)).map(|v| v.len());
            let idx_len = if set_len.is_none() {
                INDEX_SETS.lock().get(&(self_obj as usize)).map(|v| v.len())
            } else {
                None
            };
            set_len
                .or(idx_len)
                .unwrap_or_else(|| {
                    if !self_obj.is_null()
                        && cf::cf_get_type_id(self_obj) == cf::cf_dictionary_get_type_id()
                    {
                        cf::cf_dictionary_get_count(self_obj).max(0) as usize
                    } else {
                        cf::cf_array_get_count(self_obj).max(0) as usize
                    }
                }) as *mut c_void
        }
        "indexOfObjectWithOptions:passingTest:" => {
            const NS_NOT_FOUND: usize = 0x7fff_ffff_ffff_ffff;
            #[repr(C)]
            struct ObjcBlockLiteral {
                _isa: *const c_void,
                _flags: i32,
                _reserved: i32,
                invoke: usize,
            }
            let block_ptr = a2;
            if !is_valid_ptr(block_ptr) {
                return NS_NOT_FOUND as *mut c_void;
            }
            let invoke = unsafe { (*(block_ptr as *const ObjcBlockLiteral)).invoke };
            if invoke == 0 {
                return NS_NOT_FOUND as *mut c_void;
            }
            let count = cf::cf_array_get_count(self_obj).max(0) as usize;
            if count == 0 {
                return NS_NOT_FOUND as *mut c_void;
            }
            let predicate: extern "C" fn(*mut c_void, *const c_void, usize, *mut u8) -> u8 =
                unsafe { core::mem::transmute(invoke) };
            let reverse = ((a1 as usize) & 2) != 0;
            let mut stop: u8 = 0;
            if reverse {
                for idx in (0..count).rev() {
                    let elem = cf::cf_array_get_value_at_index(self_obj, idx as isize);
                    if predicate(block_ptr as *mut c_void, elem, idx, &mut stop) != 0 {
                        return idx as *mut c_void;
                    }
                    if stop != 0 {
                        break;
                    }
                }
            } else {
                for idx in 0..count {
                    let elem = cf::cf_array_get_value_at_index(self_obj, idx as isize);
                    if predicate(block_ptr as *mut c_void, elem, idx, &mut stop) != 0 {
                        return idx as *mut c_void;
                    }
                    if stop != 0 {
                        break;
                    }
                }
            }
            NS_NOT_FOUND as *mut c_void
        }
        "set" | "setWithCapacity:" => {
            if sname == "set" {
                if let Some([r, g, b, a]) = read_ns_color_rgba(self_obj) {
                    let ctx = current_cg_context();
                    if !ctx.is_null() {
                        darwin_gui::coregraphics::cg_context_set_rgb_fill_color(ctx, r, g, b, a);
                        darwin_gui::coregraphics::cg_context_set_rgb_stroke_color(ctx, r, g, b, a);
                    }
                    return core::ptr::null_mut();
                }
            }
            let obj = objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void);
            if !obj.is_null() {
                MUTABLE_SETS.lock()
                    .insert(obj as usize, Vec::new());
            }
            obj
        }
        "array" | "arrayWithCapacity:" => {
            if sname == "array" && !self_obj.is_null() && !is_objc_class(self_obj) {
                if let Some(items) = MUTABLE_SETS.lock().get(&(self_obj as usize))
                {
                    let ptrs: Vec<*const c_void> =
                        items.iter().map(|&p| p as *const c_void).collect();
                    return cf::cf_array_create(
                        core::ptr::null(),
                        ptrs.as_ptr(),
                        ptrs.len() as isize,
                        core::ptr::null(),
                    );
                }
            }
            cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null())
        }
        "dictionary" | "dictionaryWithCapacity:" => cf::cf_dictionary_create_mutable(
            core::ptr::null(),
            0,
            core::ptr::null(),
            core::ptr::null(),
        ),
        "addObject:" => {
            if is_object_controller(self_obj) {
                controller_add_object(self_obj, a1);
                return core::ptr::null_mut();
            }
            let existing_set = MUTABLE_SETS.lock().get(&(self_obj as usize)).cloned();
            let handled_set = if let Some(items) = existing_set {
                let item = a1 as usize;
                let already = item == 0 || items.iter().any(|&x| objc_items_equal(x, item));
                if !already {
                    if let Some(m) = MUTABLE_SETS.lock().get_mut(&(self_obj as usize)) {
                        m.push(item);
                    }
                }
                true
            } else {
                false
            };
            if !handled_set {
                cf::cf_array_append_value(self_obj, a1 as *const c_void);
            }
            core::ptr::null_mut()
        }
        "removeObject:" | "removeObjectIdenticalTo:" => {
            if is_object_controller(self_obj) {
                controller_remove_object(self_obj, a1);
                return core::ptr::null_mut();
            }
            let set_snapshot = MUTABLE_SETS.lock().get(&(self_obj as usize)).cloned();
            if let Some(items) = set_snapshot {
                let identical = sname == "removeObjectIdenticalTo:";
                let kept: Vec<usize> = items
                    .into_iter()
                    .filter(|&x| {
                        !(x == a1 as usize
                            || (!identical && objc_items_equal(x, a1 as usize)))
                    })
                    .collect();
                if let Some(m) = MUTABLE_SETS.lock().get_mut(&(self_obj as usize)) {
                    *m = kept;
                }
                return core::ptr::null_mut();
            }
            let identical = sname == "removeObjectIdenticalTo:";
            let mut i = cf::cf_array_get_count(self_obj).max(0) as isize - 1;
            while i >= 0 {
                let v = cf::cf_array_get_value_at_index(self_obj, i);
                if v == a1 as *const c_void || (!identical && !v.is_null() && !a1.is_null() && cf::cf_equal(v, a1) != 0) {
                    cf::cf_array_remove_value_at_index(self_obj, i);
                }
                i -= 1;
            }
            core::ptr::null_mut()
        }
        // NSMutableArray / NSMutableOrderedSet mutators (QLab GroupCue/CueList storage).
        "insertObject:atIndex:" => {
            if let Some(items) = MUTABLE_SETS.lock().get_mut(&(self_obj as usize))
            {
                let v = a1 as usize;
                let idx = a2.min(items.len());
                if !items.contains(&v) {
                    items.insert(idx, v);
                }
                return core::ptr::null_mut();
            }
            let n = cf::cf_array_get_count(self_obj).max(0) as usize;
            let idx = a2.min(n);
            cf::cf_array_insert_value_at_index(self_obj, idx as isize, a1 as *const c_void);
            core::ptr::null_mut()
        }
        "insertObjects:atIndexes:" => {
            if !a1.is_null() && a2 != 0 {
                let mut src_objs: Vec<*const c_void> = Vec::new();
                if cf::cf_get_type_id(a1) == cf::cf_array_get_type_id() {
                    let n = cf::cf_array_get_count(a1).max(0);
                    for i in 0..n {
                        src_objs.push(cf::cf_array_get_value_at_index(a1, i));
                    }
                } else if let Some(s_items) = MUTABLE_SETS.lock().get(&(a1 as usize)).cloned()
                {
                    src_objs = s_items.into_iter().map(|p| p as *const c_void).collect();
                }
                let idxs = INDEX_SETS.lock().get(&a2).cloned()
                    .unwrap_or_default();
                if let Some(items) = MUTABLE_SETS.lock().get_mut(&(self_obj as usize))
                {
                    for (obj, idx) in src_objs.into_iter().zip(idxs.into_iter()) {
                        let v = obj as usize;
                        if !items.contains(&v) {
                            let pos = idx.min(items.len());
                            items.insert(pos, v);
                        }
                    }
                } else {
                    for (obj, idx) in src_objs.into_iter().zip(idxs.into_iter()) {
                        let n = cf::cf_array_get_count(self_obj).max(0) as usize;
                        let pos = idx.min(n);
                        cf::cf_array_insert_value_at_index(self_obj, pos as isize, obj);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "removeObjectAtIndex:" => {
            if let Some(items) = MUTABLE_SETS.lock().get_mut(&(self_obj as usize))
            {
                let idx = a1 as usize;
                if idx < items.len() {
                    items.remove(idx);
                }
                return core::ptr::null_mut();
            }
            let n = cf::cf_array_get_count(self_obj);
            let idx = a1 as isize;
            if idx >= 0 && idx < n {
                cf::cf_array_remove_value_at_index(self_obj, idx);
            }
            core::ptr::null_mut()
        }
        "removeObjectsAtIndexes:" => {
            let mut idxs = INDEX_SETS.lock().get(&(a1 as usize)).cloned()
                .unwrap_or_default();
            idxs.sort_unstable();
            idxs.dedup();
            if let Some(items) = MUTABLE_SETS.lock().get_mut(&(self_obj as usize))
            {
                for idx in idxs.into_iter().rev() {
                    if idx < items.len() {
                        items.remove(idx);
                    }
                }
                return core::ptr::null_mut();
            }
            let n = cf::cf_array_get_count(self_obj).max(0) as usize;
            for idx in idxs.into_iter().rev() {
                if idx < n {
                    cf::cf_array_remove_value_at_index(self_obj, idx as isize);
                }
            }
            core::ptr::null_mut()
        }
        "removeObjectsInRange:" => {
            let loc = a1 as usize;
            let len = a2;
            if let Some(items) = MUTABLE_SETS.lock().get_mut(&(self_obj as usize))
            {
                let start = loc.min(items.len());
                let end = loc.saturating_add(len).min(items.len());
                if start < end {
                    items.drain(start..end);
                }
                return core::ptr::null_mut();
            }
            let n = cf::cf_array_get_count(self_obj).max(0) as usize;
            let start = loc.min(n);
            let end = loc.saturating_add(len).min(n);
            for idx in (start..end).rev() {
                cf::cf_array_remove_value_at_index(self_obj, idx as isize);
            }
            core::ptr::null_mut()
        }
        "objectsAtIndexes:" => {
            let idxs = INDEX_SETS.lock().get(&(a1 as usize)).cloned()
                .unwrap_or_default();
            let mut out: Vec<*const c_void> = Vec::with_capacity(idxs.len());
            if let Some(items) = MUTABLE_SETS.lock().get(&(self_obj as usize)).cloned()
            {
                for idx in idxs {
                    if let Some(&v) = items.get(idx) {
                        out.push(v as *const c_void);
                    }
                }
            } else {
                let n = cf::cf_array_get_count(self_obj).max(0) as usize;
                for idx in idxs {
                    if idx < n {
                        out.push(cf::cf_array_get_value_at_index(self_obj, idx as isize));
                    }
                }
            }
            cf::cf_array_create(
                core::ptr::null(),
                out.as_ptr(),
                out.len() as isize,
                core::ptr::null(),
            )
        }
        "removeLastObject" => {
            if let Some(items) = MUTABLE_SETS.lock().get_mut(&(self_obj as usize))
            {
                items.pop();
                return core::ptr::null_mut();
            }
            let n = cf::cf_array_get_count(self_obj);
            if n > 0 {
                cf::cf_array_remove_value_at_index(self_obj, n - 1);
            }
            core::ptr::null_mut()
        }
        "replaceObjectAtIndex:withObject:" | "setObject:atIndexedSubscript:" => {
            let (idx, obj) = if sname == "setObject:atIndexedSubscript:" {
                (a2 as isize, a1 as *const c_void)
            } else {
                (a1 as isize, a2 as *const c_void)
            };
            let n = cf::cf_array_get_count(self_obj);
            if idx >= 0 && idx < n {
                let p = obj;
                cf::cf_array_replace_values(
                    self_obj,
                    cf::CfRange { location: idx, length: 1 },
                    &raw const p,
                    1,
                );
            } else if idx == n {
                cf::cf_array_append_value(self_obj, obj);
            }
            core::ptr::null_mut()
        }
        "exchangeObjectAtIndex:withObjectAtIndex:" => {
            cf::cf_array_exchange_values_at_indices(self_obj, a1 as isize, a2 as isize);
            core::ptr::null_mut()
        }
        "addObjectsFromArray:" => {
            if !a1.is_null() {
                let n = cf::cf_array_get_count(a1 as *const c_void);
                for i in 0..n {
                    let v = cf::cf_array_get_value_at_index(a1 as *const c_void, i);
                    msg_send1(self_obj, sel_register_name(c"addObject:".as_ptr()), v as *mut c_void);
                }
            }
            core::ptr::null_mut()
        }
        "removeObjectsInArray:" => {
            if !a1.is_null() {
                let n = cf::cf_array_get_count(a1 as *const c_void);
                for i in 0..n {
                    let v = cf::cf_array_get_value_at_index(a1 as *const c_void, i);
                    msg_send1(self_obj, sel_register_name(c"removeObject:".as_ptr()), v as *mut c_void);
                }
            }
            core::ptr::null_mut()
        }
        "sortedArrayUsingFunction:context:" | "sortUsingFunction:context:" => {
            let cmp_ptr = a1 as usize;
            let ctx = a2 as *mut c_void;
            let mut items: Vec<*const c_void> = Vec::new();
            let is_set = MUTABLE_SETS.lock().get(&(self_obj as usize)).cloned()
                .map(|v| {
                    items = v.into_iter().map(|p| p as *const c_void).collect();
                })
                .is_some();
            if !is_set {
                if cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                    let n = cf::cf_array_get_count(self_obj).max(0);
                    for i in 0..n {
                        items.push(cf::cf_array_get_value_at_index(self_obj, i));
                    }
                } else if is_valid_ptr(self_obj as usize)
                    && unsafe { *(self_obj as *const usize) } == (&raw const OBJC_CLASS_NSCONSTANTARRAY) as usize
                {
                    let count = unsafe { *((self_obj as usize + 8) as *const usize) }.min(4096);
                    let ptrs = unsafe { *((self_obj as usize + 16) as *const *const *const c_void) };
                    if !ptrs.is_null() {
                        for i in 0..count {
                            items.push(unsafe { *ptrs.add(i) });
                        }
                    }
                }
            }
            if cmp_ptr != 0 && items.len() > 1 {
                let cmp_fn: extern "C" fn(*const c_void, *const c_void, *mut c_void) -> isize =
                    unsafe { core::mem::transmute(cmp_ptr) };
                items.sort_by(|&x, &y| cmp_fn(x, y, ctx).cmp(&0));
            }
            if sname == "sortUsingFunction:context:" {
                if is_set {
                    if let Some(v) = MUTABLE_SETS.lock().get_mut(&(self_obj as usize))
                    {
                        *v = items.into_iter().map(|p| p as usize).collect();
                    }
                } else if cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                    cf::cf_array_remove_all_values(self_obj);
                    for p in items {
                        cf::cf_array_append_value(self_obj, p);
                    }
                }
                return core::ptr::null_mut();
            }
            cf::cf_array_create(
                core::ptr::null(),
                items.as_ptr(),
                items.len() as isize,
                core::ptr::null(),
            )
        }
        "sortedArrayUsingSelector:" | "sortUsingSelector:" => {
            let cmp_sel = a1 as *const c_char;
            let mut items: Vec<*const c_void> = Vec::new();
            let is_set = MUTABLE_SETS
                .lock()
                .get(&(self_obj as usize))
                .cloned()
                .map(|v| {
                    items = v.into_iter().map(|p| p as *const c_void).collect();
                })
                .is_some();
            if !is_set {
                if cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                    let n = cf::cf_array_get_count(self_obj).max(0);
                    for i in 0..n {
                        items.push(cf::cf_array_get_value_at_index(self_obj, i));
                    }
                } else if is_valid_ptr(self_obj as usize)
                    && unsafe { *(self_obj as *const usize) }
                        == (&raw const OBJC_CLASS_NSCONSTANTARRAY) as usize
                {
                    let count = unsafe { *((self_obj as usize + 8) as *const usize) }.min(4096);
                    let ptrs =
                        unsafe { *((self_obj as usize + 16) as *const *const *const c_void) };
                    if !ptrs.is_null() {
                        for i in 0..count {
                            items.push(unsafe { *ptrs.add(i) });
                        }
                    }
                }
            }
            if !cmp_sel.is_null() && items.len() > 1 {
                items.sort_by(|&x, &y| {
                    if x.is_null() || y.is_null() {
                        return (x as usize).cmp(&(y as usize));
                    }
                    let ord = msg_send1(x as *mut c_void, cmp_sel, y as *mut c_void) as isize;
                    ord.cmp(&0)
                });
            }
            if sname == "sortUsingSelector:" {
                if is_set {
                    if let Some(v) = MUTABLE_SETS.lock().get_mut(&(self_obj as usize)) {
                        *v = items.into_iter().map(|p| p as usize).collect();
                    }
                } else if cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                    cf::cf_array_remove_all_values(self_obj);
                    for p in items {
                        cf::cf_array_append_value(self_obj, p);
                    }
                }
                return core::ptr::null_mut();
            }
            cf::cf_array_create(
                core::ptr::null(),
                items.as_ptr(),
                items.len() as isize,
                core::ptr::null(),
            )
        }
        "sortedArrayUsingComparator:" | "sortUsingComparator:" => {
            let block = a1 as usize;
            let mut items: Vec<*const c_void> = Vec::new();
            let is_set = MUTABLE_SETS.lock().get(&(self_obj as usize)).cloned()
                .map(|v| {
                    items = v.into_iter().map(|p| p as *const c_void).collect();
                })
                .is_some();
            if !is_set && cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                let n = cf::cf_array_get_count(self_obj).max(0);
                for i in 0..n {
                    items.push(cf::cf_array_get_value_at_index(self_obj, i));
                }
            }
            if is_valid_ptr(block) && items.len() > 1 {
                let invoke = unsafe { *((block + 16) as *const usize) };
                if invoke != 0 {
                    let cmp_fn: extern "C" fn(*mut c_void, *const c_void, *const c_void) -> isize =
                        unsafe { core::mem::transmute(invoke) };
                    items.sort_by(|&x, &y| cmp_fn(block as *mut c_void, x, y).cmp(&0));
                }
            }
            if sname == "sortUsingComparator:" {
                if is_set {
                    if let Some(v) = MUTABLE_SETS.lock().get_mut(&(self_obj as usize))
                    {
                        *v = items.into_iter().map(|p| p as usize).collect();
                    }
                } else if cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                    cf::cf_array_remove_all_values(self_obj);
                    for p in items {
                        cf::cf_array_append_value(self_obj, p);
                    }
                }
                return core::ptr::null_mut();
            }
            cf::cf_array_create(
                core::ptr::null(),
                items.as_ptr(),
                items.len() as isize,
                core::ptr::null(),
            )
        }
        "indexOfObject:" | "indexOfObjectIdenticalTo:" => {
            const NS_NOT_FOUND: usize = 0x7fff_ffff_ffff_ffff;
            let identical = sname == "indexOfObjectIdenticalTo:";
            let n = cf::cf_array_get_count(self_obj).max(0) as isize;
            for i in 0..n {
                let v = cf::cf_array_get_value_at_index(self_obj, i);
                if v == a1 as *const c_void || (!identical && !v.is_null() && !a1.is_null() && cf::cf_equal(v, a1) != 0) {
                    return i as usize as *mut c_void;
                }
            }
            NS_NOT_FOUND as *mut c_void
        }
        "containsObject:" => {
            if let Some(items) = MUTABLE_SETS.lock().get(&(self_obj as usize)).cloned() {
                let has = items.iter().any(|&x| objc_items_equal(x, a1 as usize));
                return (if has { 1usize } else { 0usize }) as *mut c_void;
            }
            let cnt = cf::cf_array_get_count(self_obj).max(0) as isize;
            for i in 0..cnt {
                let v = cf::cf_array_get_value_at_index(self_obj, i);
                if v == a1 as *const c_void
                    || (!v.is_null() && !a1.is_null() && cf::cf_equal(v, a1 as *const c_void) != 0)
                {
                    return 1usize as *mut c_void;
                }
            }
            core::ptr::null_mut()
        }
        "objectAtIndex:" | "objectAtIndexedSubscript:" => {
            cf::cf_array_get_value_at_index(self_obj, a1 as isize) as *mut c_void
        }
        "firstObject" => cf::cf_array_get_value_at_index(self_obj, 0) as *mut c_void,
        "lastObject" => {
            let n = cf::cf_array_get_count(self_obj);
            if n > 0 {
                cf::cf_array_get_value_at_index(self_obj, n - 1) as *mut c_void
            } else {
                core::ptr::null_mut()
            }
        }
        "containsString:" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            let sub = cf::read_cf_string(a1).unwrap_or_default();
            let ok = !sub.is_empty() && s.contains(&sub);
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "hasPrefix:" => {
            let ok = match (cf::read_cf_string(self_obj), cf::read_cf_string(a1)) {
                (Some(s), Some(p)) => !p.is_empty() && s.starts_with(&p),
                _ => false,
            };
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "hasSuffix:" => {
            let ok = match (cf::read_cf_string(self_obj), cf::read_cf_string(a1)) {
                (Some(s), Some(p)) => !p.is_empty() && s.ends_with(&p),
                _ => false,
            };
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "componentsJoinedByString:" => {
            let sep = cf::read_cf_string(a1).unwrap_or_default();
            let n = cf::cf_array_get_count(self_obj).max(0) as isize;
            let mut joined = String::new();
            for i in 0..n {
                let item = cf::cf_array_get_value_at_index(self_obj, i);
                if let Some(s) = cf::read_cf_string(item) {
                    if !joined.is_empty() {
                        joined.push_str(&sep);
                    }
                    joined.push_str(&s);
                }
            }
            cf::create_cf_string_from_str(&joined)
        }
        "componentsSeparatedByString:" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            let sep = cf::read_cf_string(a1).unwrap_or_default();
            let parts: Vec<*const c_void> = if sep.is_empty() {
                vec![cf::create_cf_string_from_str(&s) as *const c_void]
            } else {
                s.split(&sep)
                    .map(|p| cf::create_cf_string_from_str(p) as *const c_void)
                    .collect()
            };
            cf::cf_array_create(
                core::ptr::null(),
                parts.as_ptr(),
                parts.len() as isize,
                core::ptr::null(),
            )
        }
        "setWithObjects:" => {
            let sw: [usize; 4] = unsafe { core::mem::transmute(stack_rect) };
            let raw = [a1 as usize, a2, a3, a4, sw[0], sw[1], sw[2], sw[3]];
            let mut items = Vec::new();
            for p in raw {
                if p == 0 {
                    break;
                }
                if !items.contains(&p) {
                    items.push(p);
                }
            }
            let obj = objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void);
            MUTABLE_SETS.lock()
                .insert(obj as usize, items);
            obj
        }
        "weakObjectsHashTable" | "hashTableWithOptions:" => {
            let obj = objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void);
            MUTABLE_SETS.lock()
                .insert(obj as usize, Vec::new());
            obj
        }
        "initWithOptions:capacity:" => {
            if !self_obj.is_null() {
                MUTABLE_SETS.lock()
                    .insert(self_obj as usize, Vec::new());
            }
            self_obj
        }
        "indexSet" | "mutableIndexSet" => {
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            INDEX_SETS.lock()
                .insert(obj as usize, Vec::new());
            obj
        }
        "indexSetWithIndex:" | "initWithIndex:" => {
            let obj = if sname == "initWithIndex:" && !self_obj.is_null() {
                self_obj
            } else {
                objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void)
            };
            INDEX_SETS.lock()
                .insert(obj as usize, vec![a1 as usize]);
            obj
        }
        "indexSetWithIndexesInRange:" | "initWithIndexesInRange:" => {
            let obj = if sname == "initWithIndexesInRange:" && !self_obj.is_null() {
                self_obj
            } else {
                objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void)
            };
            let loc = a1 as usize;
            let len = a2.min(4096);
            let vals: Vec<usize> = (loc..loc.saturating_add(len)).collect();
            INDEX_SETS.lock()
                .insert(obj as usize, vals);
            obj
        }
        "firstIndex" => {
            const NS_NOT_FOUND: usize = 0x7fff_ffff_ffff_ffff;
            INDEX_SETS.lock().get(&(self_obj as usize))
                .and_then(|v| v.first().copied())
                .unwrap_or(NS_NOT_FOUND) as *mut c_void
        }
        "lastIndex" => {
            const NS_NOT_FOUND: usize = 0x7fff_ffff_ffff_ffff;
            INDEX_SETS.lock().get(&(self_obj as usize))
                .and_then(|v| v.last().copied())
                .unwrap_or(NS_NOT_FOUND) as *mut c_void
        }
        "indexGreaterThanIndex:" => {
            const NS_NOT_FOUND: usize = 0x7fff_ffff_ffff_ffff;
            let val = a1 as usize;
            INDEX_SETS.lock().get(&(self_obj as usize))
                .and_then(|v| v.iter().copied().find(|&x| x > val))
                .unwrap_or(NS_NOT_FOUND) as *mut c_void
        }
        "indexLessThanIndex:" => {
            const NS_NOT_FOUND: usize = 0x7fff_ffff_ffff_ffff;
            let val = a1 as usize;
            INDEX_SETS.lock().get(&(self_obj as usize))
                .and_then(|v| v.iter().rev().copied().find(|&x| x < val))
                .unwrap_or(NS_NOT_FOUND) as *mut c_void
        }
        "indexGreaterThanOrEqualToIndex:" => {
            const NS_NOT_FOUND: usize = 0x7fff_ffff_ffff_ffff;
            let val = a1 as usize;
            INDEX_SETS.lock().get(&(self_obj as usize))
                .and_then(|v| v.iter().copied().find(|&x| x >= val))
                .unwrap_or(NS_NOT_FOUND) as *mut c_void
        }
        "indexLessThanOrEqualToIndex:" => {
            const NS_NOT_FOUND: usize = 0x7fff_ffff_ffff_ffff;
            let val = a1 as usize;
            INDEX_SETS.lock().get(&(self_obj as usize))
                .and_then(|v| v.iter().rev().copied().find(|&x| x <= val))
                .unwrap_or(NS_NOT_FOUND) as *mut c_void
        }
        "addIndexes:" => {
            let other = INDEX_SETS.lock().get(&(a1 as usize)).cloned()
                .unwrap_or_default();
            if let Some(v) = INDEX_SETS.lock().get_mut(&(self_obj as usize))
            {
                for idx in other {
                    if let Err(pos) = v.binary_search(&idx) {
                        v.insert(pos, idx);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "removeIndexes:" => {
            let other = INDEX_SETS.lock().get(&(a1 as usize)).cloned()
                .unwrap_or_default();
            if let Some(v) = INDEX_SETS.lock().get_mut(&(self_obj as usize))
            {
                v.retain(|idx| !other.contains(idx));
            }
            core::ptr::null_mut()
        }
        "addIndexesInRange:" => {
            let loc = a1 as usize;
            let len = a2;
            if let Some(v) = INDEX_SETS.lock().get_mut(&(self_obj as usize))
            {
                for idx in loc..loc.saturating_add(len) {
                    if let Err(pos) = v.binary_search(&idx) {
                        v.insert(pos, idx);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "removeIndexesInRange:" => {
            let loc = a1 as usize;
            let end = loc.saturating_add(a2);
            if let Some(v) = INDEX_SETS.lock().get_mut(&(self_obj as usize))
            {
                v.retain(|&idx| idx < loc || idx >= end);
            }
            core::ptr::null_mut()
        }
        "containsIndex:" => {
            let has = INDEX_SETS.lock().get(&(self_obj as usize))
                .is_some_and(|v| v.contains(&(a1 as usize)));
            (if has { 1usize } else { 0usize }) as *mut c_void
        }
        "addIndex:" => {
            if let Some(v) = INDEX_SETS.lock().get_mut(&(self_obj as usize))
            {
                let idx = a1 as usize;
                if let Err(pos) = v.binary_search(&idx) {
                    v.insert(pos, idx);
                }
            }
            core::ptr::null_mut()
        }
        "removeIndex:" => {
            if let Some(v) = INDEX_SETS.lock().get_mut(&(self_obj as usize))
            {
                if let Ok(pos) = v.binary_search(&(a1 as usize)) {
                    v.remove(pos);
                }
            }
            core::ptr::null_mut()
        }
        "removeAllIndexes" => {
            if let Some(v) = INDEX_SETS.lock().get_mut(&(self_obj as usize))
            {
                v.clear();
            }
            core::ptr::null_mut()
        }
        "enumerateIndexesUsingBlock:" | "enumerateIndexesWithOptions:usingBlock:" => {
            let (reverse, block) = if sname == "enumerateIndexesWithOptions:usingBlock:" {
                (((a1 as usize) & 2) != 0, a2)
            } else {
                (false, a1 as usize)
            };
            if is_valid_ptr(block) {
                let invoke = unsafe { *((block + 16) as *const usize) };
                if invoke != 0 {
                    let mut vals = INDEX_SETS.lock().get(&(self_obj as usize)).cloned()
                        .unwrap_or_default();
                    if reverse {
                        vals.reverse();
                    }
                    let f: extern "C" fn(*mut c_void, usize, *mut u8) =
                        unsafe { core::mem::transmute(invoke) };
                    let mut stop: u8 = 0;
                    for idx in vals {
                        f(block as *mut c_void, idx, &raw mut stop);
                        if stop != 0 {
                            break;
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "orderedSet" | "orderedSetWithCapacity:" => {
            let obj = objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void);
            MUTABLE_SETS.lock()
                .insert(obj as usize, Vec::new());
            obj
        }
        "orderedSetWithArray:" | "orderedSetWithSet:" | "orderedSetWithObject:" => {
            let mut items: Vec<usize> = Vec::new();
            if sname == "orderedSetWithObject:" {
                if !a1.is_null() {
                    items.push(a1 as usize);
                }
            } else if !a1.is_null() {
                if let Some(existing) = MUTABLE_SETS.lock().get(&(a1 as usize)).cloned()
                {
                    items = existing;
                } else {
                    let n = cf::cf_array_get_count(a1).max(0);
                    for i in 0..n {
                        let v = cf::cf_array_get_value_at_index(a1, i) as usize;
                        if v != 0 && !items.iter().any(|&x| x == v || cf::cf_equal(x as *const c_void, v as *const c_void) != 0) {
                            items.push(v);
                        }
                    }
                }
            }
            let obj = objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void);
            MUTABLE_SETS.lock()
                .insert(obj as usize, items);
            obj
        }
        "indexesOfObjectsPassingTest:" | "indexesOfObjectsWithOptions:passingTest:" => {
            let block = if sname == "indexesOfObjectsPassingTest:" {
                a1 as usize
            } else {
                a2
            };
            let mut matched: Vec<usize> = Vec::new();
            if !self_obj.is_null() && is_valid_ptr(block) {
                let invoke = unsafe { *((block + 16) as *const usize) };
                if invoke != 0 {
                    let mut items: Vec<*mut c_void> = Vec::new();
                    if cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                        let n = cf::cf_array_get_count(self_obj).max(0);
                        for i in 0..n {
                            items.push(cf::cf_array_get_value_at_index(self_obj, i) as *mut c_void);
                        }
                    } else if is_valid_ptr(self_obj as usize)
                        && unsafe { *(self_obj as *const usize) } == (&raw const OBJC_CLASS_NSCONSTANTARRAY) as usize
                    {
                        let count = unsafe { *((self_obj as usize + 8) as *const usize) }.min(4096);
                        let ptrs = unsafe { *((self_obj as usize + 16) as *const *const *mut c_void) };
                        if !ptrs.is_null() {
                            for i in 0..count {
                                items.push(unsafe { *ptrs.add(i) });
                            }
                        }
                    }
                    let f: extern "C" fn(*mut c_void, *mut c_void, usize, *mut u8) -> u8 =
                        unsafe { core::mem::transmute(invoke) };
                    let mut stop: u8 = 0;
                    for (idx, item) in items.into_iter().enumerate() {
                        if f(block as *mut c_void, item, idx, &raw mut stop) != 0 {
                            matched.push(idx);
                        }
                        if stop != 0 {
                            break;
                        }
                    }
                }
            }
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            INDEX_SETS.lock()
                .insert(obj as usize, matched);
            obj
        }
        "indexOfObjectPassingTest:" => {
            let block = a1 as usize;
            if !self_obj.is_null() && is_valid_ptr(block) {
                let invoke = unsafe { *((block + 16) as *const usize) };
                if invoke != 0 {
                    let mut items: Vec<*mut c_void> = Vec::new();
                    if cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                        let n = cf::cf_array_get_count(self_obj).max(0);
                        for i in 0..n {
                            items.push(cf::cf_array_get_value_at_index(self_obj, i) as *mut c_void);
                        }
                    } else if is_valid_ptr(self_obj as usize)
                        && unsafe { *(self_obj as *const usize) } == (&raw const OBJC_CLASS_NSCONSTANTARRAY) as usize
                    {
                        let count = unsafe { *((self_obj as usize + 8) as *const usize) }.min(4096);
                        let ptrs = unsafe { *((self_obj as usize + 16) as *const *const *mut c_void) };
                        if !ptrs.is_null() {
                            for i in 0..count {
                                items.push(unsafe { *ptrs.add(i) });
                            }
                        }
                    }
                    let f: extern "C" fn(*mut c_void, *mut c_void, usize, *mut u8) -> u8 =
                        unsafe { core::mem::transmute(invoke) };
                    let mut stop: u8 = 0;
                    for (idx, item) in items.into_iter().enumerate() {
                        if f(block as *mut c_void, item, idx, &raw mut stop) != 0 {
                            return idx as *mut c_void;
                        }
                        if stop != 0 {
                            break;
                        }
                    }
                }
            }
            usize::MAX as *mut c_void
        }
        "enumerateObjectsUsingBlock:" | "enumerateObjectsWithOptions:usingBlock:" => {
            let block = if sname == "enumerateObjectsUsingBlock:" {
                a1 as usize
            } else {
                a2
            };
            if !self_obj.is_null() && is_valid_ptr(block) {
                let invoke = unsafe { *((block + 16) as *const usize) };
                if invoke != 0 {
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
                    let f: extern "C" fn(*mut c_void, *mut c_void, usize, *mut u8) =
                        unsafe { core::mem::transmute(invoke) };
                    let mut stop: u8 = 0;
                    for (idx, item) in items.into_iter().enumerate() {
                        f(block as *mut c_void, item, idx, &raw mut stop);
                        if stop != 0 {
                            break;
                        }
                    }
                }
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
    "getCharacters:range:",
    "processInfo",
    "operatingSystemVersionString",
    "mainBundle",
    "bundleForClass:",
    "localizedStringForKey:value:table:",
    "defaultCenter",
    "standardUserDefaults",
    "defaultManager",
    "bundlePath",
    "bundleIdentifier",
    "infoDictionary",
    "objectForInfoDictionaryKey:",
    "executablePath",
    "resourcePath",
    "bundleURL",
    "executableURL",
    "resourceURL",
    "path",
    "absoluteString",
    "fileSystemRepresentation",
    "UTF8String",
    "length",
    "appendBytes:length:",
    "appendData:",
    "data",
    "isEqualToDictionary:",
    "bytes",
    "mutableBytes",
    "dataWithBytes:length:",
    "dataWithLength:",
    "initWithLength:",
    "setLength:",
    "initWithBytes:length:",
    "initWithBytesNoCopy:length:deallocator:",
    "initWithBytesNoCopy:length:freeWhenDone:",
    "dataWithBytesNoCopy:length:freeWhenDone:",
    "initWithBytesNoCopy:length:",
    "dataWithBytesNoCopy:length:",
    "subdataWithRange:",
    "getBytes:",
    "getBytes:length:",
    "getBytes:range:",
    "replaceBytesInRange:withBytes:length:",
    "countByEnumeratingWithState:objects:count:",
    "count",
    "indexOfObjectWithOptions:passingTest:",
    "set",
    "setWithCapacity:",
    "array",
    "arrayWithCapacity:",
    "dictionary",
    "dictionaryWithCapacity:",
    "addObject:",
    "removeObject:",
    "removeObjectIdenticalTo:",
    "insertObject:atIndex:",
    "insertObjects:atIndexes:",
    "removeObjectAtIndex:",
    "removeObjectsAtIndexes:",
    "removeObjectsInRange:",
    "objectsAtIndexes:",
    "removeLastObject",
    "replaceObjectAtIndex:withObject:",
    "setObject:atIndexedSubscript:",
    "exchangeObjectAtIndex:withObjectAtIndex:",
    "addObjectsFromArray:",
    "removeObjectsInArray:",
    "sortedArrayUsingFunction:context:",
    "sortUsingFunction:context:",
    "sortedArrayUsingComparator:",
    "sortUsingComparator:",
    "sortedArrayUsingSelector:",
    "sortUsingSelector:",
    "indexOfObject:",
    "indexOfObjectIdenticalTo:",
    "containsObject:",
    "objectAtIndex:",
    "objectAtIndexedSubscript:",
    "firstObject",
    "lastObject",
    "containsString:",
    "hasPrefix:",
    "hasSuffix:",
    "componentsJoinedByString:",
    "componentsSeparatedByString:",
    "setWithObjects:",
    "weakObjectsHashTable",
    "hashTableWithOptions:",
    "initWithOptions:capacity:",
    "indexSet",
    "mutableIndexSet",
    "indexSetWithIndex:",
    "initWithIndex:",
    "indexSetWithIndexesInRange:",
    "initWithIndexesInRange:",
    "firstIndex",
    "lastIndex",
    "indexGreaterThanIndex:",
    "indexLessThanIndex:",
    "indexGreaterThanOrEqualToIndex:",
    "indexLessThanOrEqualToIndex:",
    "addIndexes:",
    "removeIndexes:",
    "addIndexesInRange:",
    "removeIndexesInRange:",
    "containsIndex:",
    "addIndex:",
    "removeIndex:",
    "removeAllIndexes",
    "enumerateIndexesUsingBlock:",
    "enumerateIndexesWithOptions:usingBlock:",
    "orderedSet",
    "orderedSetWithCapacity:",
    "orderedSetWithArray:",
    "orderedSetWithSet:",
    "orderedSetWithObject:",
    "indexesOfObjectsPassingTest:",
    "indexesOfObjectsWithOptions:passingTest:",
    "indexOfObjectPassingTest:",
    "enumerateObjectsUsingBlock:",
    "enumerateObjectsWithOptions:usingBlock:",
];
