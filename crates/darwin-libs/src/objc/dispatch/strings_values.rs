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
        "encodedData" => {
            let st = ACTIVE_ARCHIVERS.lock().remove(&(self_obj as usize));
            if let Some(st) = st {
                let aid = NEXT_ARCHIVE_ID.fetch_add(1, Ordering::Relaxed);
                KEYED_ARCHIVES.lock()
                    .insert(aid, KeyedArchive { root: 0, nodes: st.nodes });
                let mut payload = [0u8; 16];
                payload[0..8].copy_from_slice(KEYED_ARCHIVE_MAGIC);
                payload[8..16].copy_from_slice(&aid.to_le_bytes());
                cf::cf_data_create(core::ptr::null(), payload.as_ptr(), payload.len() as isize)
            } else {
                cf::cf_data_create(core::ptr::null(), core::ptr::null(), 0)
            }
        }
        "setArray:" => {
            if !self_obj.is_null() && cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                cf::cf_array_remove_all_values(self_obj);
                if !a1.is_null() && cf::cf_get_type_id(a1) == cf::cf_array_get_type_id() {
                    let n = cf::cf_array_get_count(a1).max(0);
                    for i in 0..n {
                        let v = cf::cf_array_get_value_at_index(a1, i);
                        cf::cf_array_append_value(self_obj, v);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "null" => {
            static NSNULL_OBJ: AtomicUsize = AtomicUsize::new(0);
            let mut p = NSNULL_OBJ.load(Ordering::Acquire);
            if p == 0 {
                p = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void) as usize;
                NSNULL_OBJ.store(p, Ordering::Release);
            }
            p as *mut c_void
        }
        "scannerWithString:" => objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void),
        "isAtEnd" => 1usize as *mut c_void,
        "removeAllObjects" => {
            if let Some(items) = MUTABLE_SETS.lock().get_mut(&(self_obj as usize))
            {
                items.clear();
                return core::ptr::null_mut();
            }
            if !self_obj.is_null() {
                let tid = cf::cf_get_type_id(self_obj);
                if tid == cf::cf_array_get_type_id() {
                    cf::cf_array_remove_all_values(self_obj);
                } else if tid == cf::cf_dictionary_get_type_id() {
                    let n = cf::cf_dictionary_get_count(self_obj);
                    if n > 0 {
                        let mut keys = vec![core::ptr::null::<c_void>(); n as usize];
                        cf::cf_dictionary_get_keys_and_values(
                            self_obj,
                            keys.as_mut_ptr(),
                            core::ptr::null_mut(),
                        );
                        for k in keys {
                            cf::cf_dictionary_remove_value(self_obj, k);
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "allObjects" => {
            if let Some(items) = MUTABLE_SETS.lock().get(&(self_obj as usize))
            {
                let ptrs: Vec<*const c_void> = items.iter().map(|&p| p as *const c_void).collect();
                return cf::cf_array_create(
                    core::ptr::null(),
                    ptrs.as_ptr(),
                    ptrs.len() as isize,
                    core::ptr::null(),
                );
            }
            if let Some(rem) = ENUMERATORS.lock().get_mut(&(self_obj as usize))
                .map(|(items, idx)| {
                    let slice = if *idx < items.len() { &items[*idx..] } else { &[] };
                    let out: Vec<*const c_void> = slice.iter().map(|&p| p as *const c_void).collect();
                    *idx = items.len();
                    out
                })
            {
                return cf::cf_array_create(
                    core::ptr::null(),
                    rem.as_ptr(),
                    rem.len() as isize,
                    core::ptr::null(),
                );
            }
            if !self_obj.is_null() && cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                return cf::cf_array_create_copy(core::ptr::null(), self_obj);
            }
            cf::cf_array_create(core::ptr::null(), core::ptr::null(), 0, core::ptr::null())
        }
        "allKeys" | "allValues" => {
            let want_keys = sname == "allKeys";
            let n = if self_obj.is_null() { 0 } else { cf::cf_dictionary_get_count(self_obj) };
            if n > 0 {
                let mut buf = vec![core::ptr::null::<c_void>(); n as usize];
                if want_keys {
                    cf::cf_dictionary_get_keys_and_values(
                        self_obj,
                        buf.as_mut_ptr(),
                        core::ptr::null_mut(),
                    );
                } else {
                    cf::cf_dictionary_get_keys_and_values(
                        self_obj,
                        core::ptr::null_mut(),
                        buf.as_mut_ptr(),
                    );
                }
                cf::cf_array_create(core::ptr::null(), buf.as_ptr(), n, core::ptr::null())
            } else {
                cf::cf_array_create(core::ptr::null(), core::ptr::null(), 0, core::ptr::null())
            }
        }
        "setDictionary:" => {
            if !self_obj.is_null() {
                let n = cf::cf_dictionary_get_count(self_obj);
                if n > 0 {
                    let mut keys = vec![core::ptr::null::<c_void>(); n as usize];
                    cf::cf_dictionary_get_keys_and_values(
                        self_obj,
                        keys.as_mut_ptr(),
                        core::ptr::null_mut(),
                    );
                    for k in keys {
                        cf::cf_dictionary_remove_value(self_obj, k);
                    }
                }
                if !a1.is_null() {
                    let m = cf::cf_dictionary_get_count(a1);
                    if m > 0 {
                        let mut keys = vec![core::ptr::null::<c_void>(); m as usize];
                        let mut vals = vec![core::ptr::null::<c_void>(); m as usize];
                        cf::cf_dictionary_get_keys_and_values(
                            a1,
                            keys.as_mut_ptr(),
                            vals.as_mut_ptr(),
                        );
                        for i in 0..(m as usize) {
                            cf::cf_dictionary_set_value(self_obj, keys[i], vals[i]);
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "arrayByAddingObject:" => {
            let out = if !self_obj.is_null() && cf::cf_get_type_id(self_obj) == cf::cf_array_get_type_id() {
                cf::cf_array_create_mutable_copy(core::ptr::null(), 0, self_obj)
            } else {
                cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null())
            };
            if !a1.is_null() {
                cf::cf_array_append_value(out, a1 as *const c_void);
            }
            out
        }
        "isEqualToArray:" => {
            if self_obj == a1 {
                return 1usize as *mut c_void;
            }
            if self_obj.is_null() || a1.is_null() {
                return core::ptr::null_mut();
            }
            let n1 = cf::cf_array_get_count(self_obj);
            let n2 = cf::cf_array_get_count(a1);
            if n1 != n2 {
                return core::ptr::null_mut();
            }
            for i in 0..n1 {
                let v1 = cf::cf_array_get_value_at_index(self_obj, i);
                let v2 = cf::cf_array_get_value_at_index(a1, i);
                if v1 != v2 && (v1.is_null() || v2.is_null() || cf::cf_equal(v1, v2) == 0) {
                    return core::ptr::null_mut();
                }
            }
            1usize as *mut c_void
        }
        "mutableCopy" | "mutableCopyWithZone:" => {
            if self_obj.is_null() {
                return core::ptr::null_mut();
            }
            if self_obj as usize == (&raw const crate::objc_extra::NS_ARRAY0_STRUCT) as usize {
                return cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null());
            }
            if self_obj as usize == (&raw const crate::objc_extra::NS_DICTIONARY0_STRUCT) as usize {
                return cf::cf_dictionary_create_mutable(
                    core::ptr::null(),
                    0,
                    core::ptr::null(),
                    core::ptr::null(),
                );
            }
            let set_clone = MUTABLE_SETS.lock().get(&(self_obj as usize)).cloned();
            if let Some(items) = set_clone {
                let obj = objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void);
                MUTABLE_SETS.lock()
                    .insert(obj as usize, items);
                return obj;
            }
            let attr_clone = ATTRIBUTED_STRINGS.lock().get(&(self_obj as usize)).cloned();
            if let Some(s) = attr_clone {
                let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
                ATTRIBUTED_STRINGS.lock()
                    .insert(obj as usize, s);
                return obj;
            }
            let tid = cf::cf_get_type_id(self_obj);
            if tid == cf::cf_array_get_type_id() {
                return cf::cf_array_create_mutable_copy(core::ptr::null(), 0, self_obj);
            }
            if tid == cf::cf_dictionary_get_type_id() {
                let d = cf::cf_dictionary_create_mutable(
                    core::ptr::null(),
                    0,
                    core::ptr::null(),
                    core::ptr::null(),
                );
                let n = cf::cf_dictionary_get_count(self_obj);
                if n > 0 {
                    let mut keys = vec![core::ptr::null::<c_void>(); n as usize];
                    let mut vals = vec![core::ptr::null::<c_void>(); n as usize];
                    cf::cf_dictionary_get_keys_and_values(
                        self_obj,
                        keys.as_mut_ptr(),
                        vals.as_mut_ptr(),
                    );
                    for i in 0..(n as usize) {
                        cf::cf_dictionary_set_value(d, keys[i], vals[i]);
                    }
                }
                return d;
            }
            if is_valid_ptr(self_obj as usize) && !is_objc_class(self_obj) {
                let isa = unsafe { *(self_obj as *const usize) };
                if isa == (&raw const OBJC_CLASS_NSCONSTANTARRAY) as usize {
                    let count = unsafe { *((self_obj as usize + 8) as *const usize) }.min(4096);
                    let ptrs = unsafe { *((self_obj as usize + 16) as *const *const *const c_void) };
                    let arr = cf::cf_array_create_mutable(core::ptr::null(), count as isize, core::ptr::null());
                    if !ptrs.is_null() {
                        for i in 0..count {
                            cf::cf_array_append_value(arr, unsafe { *ptrs.add(i) });
                        }
                    }
                    return arr;
                }
                if isa == (&raw const OBJC_CLASS_NSARRAY) as usize
                    || isa == (&raw const OBJC_CLASS_NSMUTABLEARRAY) as usize
                {
                    return cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null());
                }
                if isa == (&raw const OBJC_CLASS_NSDICTIONARY) as usize
                    || isa == (&raw const crate::objc_extra::OBJC_CLASS_NSMUTABLEDICTIONARY) as usize
                {
                    return cf::cf_dictionary_create_mutable(
                        core::ptr::null(),
                        0,
                        core::ptr::null(),
                        core::ptr::null(),
                    );
                }
            }
            if let Some(s) = cf::read_cf_string(self_obj) {
                return cf::create_cf_string_from_str(&s);
            }
            self_obj
        }
        "strongToWeakObjectsMapTable"
        | "weakToStrongObjectsMapTable"
        | "strongToStrongObjectsMapTable"
        | "weakToWeakObjectsMapTable"
        | "mapTableWithKeyOptions:valueOptions:" => cf::cf_dictionary_create_mutable(
            core::ptr::null(),
            0,
            core::ptr::null(),
            core::ptr::null(),
        ),
        "objectEnumerator" | "reverseObjectEnumerator" | "keyEnumerator" => {
            let want_keys = sname == "keyEnumerator";
            let mut items: Vec<usize> = Vec::new();
            if let Some(set_items) = MUTABLE_SETS.lock().get(&(self_obj as usize)).cloned()
            {
                items = set_items;
            } else if !self_obj.is_null() {
                let tid = cf::cf_get_type_id(self_obj);
                if tid == cf::cf_array_get_type_id() {
                    let n = cf::cf_array_get_count(self_obj);
                    for i in 0..n {
                        items.push(cf::cf_array_get_value_at_index(self_obj, i) as usize);
                    }
                } else if tid == cf::cf_dictionary_get_type_id() {
                    let n = cf::cf_dictionary_get_count(self_obj);
                    if n > 0 {
                        let mut buf = vec![core::ptr::null::<c_void>(); n as usize];
                        if want_keys {
                            cf::cf_dictionary_get_keys_and_values(
                                self_obj,
                                buf.as_mut_ptr(),
                                core::ptr::null_mut(),
                            );
                        } else {
                            cf::cf_dictionary_get_keys_and_values(
                                self_obj,
                                core::ptr::null_mut(),
                                buf.as_mut_ptr(),
                            );
                        }
                        items = buf.into_iter().map(|p| p as usize).collect();
                    }
                }
            }
            if sname == "reverseObjectEnumerator" {
                items.reverse();
            }
            let en = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            ENUMERATORS.lock()
                .insert(en as usize, (items, 0));
            en
        }
        "nextObject" => ENUMERATORS.lock().get_mut(&(self_obj as usize))
            .and_then(|(items, idx)| {
                if *idx < items.len() {
                    let v = items[*idx];
                    *idx += 1;
                    Some(v)
                } else {
                    None
                }
            })
            .unwrap_or(0) as *mut c_void,
        "initWithString:" | "initWithString:attributes:" => {
            let s = cf::read_cf_string(a1).unwrap_or_default();
            if !self_obj.is_null() {
                ATTRIBUTED_STRINGS.lock()
                    .insert(self_obj as usize, s);
            }
            self_obj
        }
        "initWithAttributedString:" => {
            let s = ATTRIBUTED_STRINGS.lock().get(&(a1 as usize)).cloned()
                .or_else(|| cf::read_cf_string(a1))
                .unwrap_or_default();
            if !self_obj.is_null() {
                ATTRIBUTED_STRINGS.lock()
                    .insert(self_obj as usize, s);
            }
            self_obj
        }
        "textStorage" => self_obj,
        "setAttributedString:" | "setString:" => {
            let s = ATTRIBUTED_STRINGS.lock().get(&(a1 as usize)).cloned()
                .or_else(|| cf::read_cf_string(a1))
                .unwrap_or_default();
            if !self_obj.is_null() {
                ATTRIBUTED_STRINGS.lock()
                    .insert(self_obj as usize, s.clone());
                if let Some(meta) = NIB_VIEW_META.lock().get_mut(&(self_obj as usize))
                {
                    meta.title = s;
                }
                if let Some(win) = VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied()
                {
                    mark_window_dirty(win);
                }
            }
            core::ptr::null_mut()
        }
        "replaceCharactersInRange:withString:" | "replaceCharactersInRange:withAttributedString:" => {
            // NSRange passed in (a1, a2) as 16-byte struct, string/attrString in a3
            let s = ATTRIBUTED_STRINGS.lock().get(&(a3 as usize)).cloned()
                .or_else(|| cf::read_cf_string(a3 as *mut c_void))
                .unwrap_or_default();
            if !self_obj.is_null() {
                ATTRIBUTED_STRINGS.lock()
                    .insert(self_obj as usize, s.clone());
                if let Some(meta) = NIB_VIEW_META.lock().get_mut(&(self_obj as usize))
                {
                    meta.title = s;
                }
                if let Some(win) = VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied()
                {
                    mark_window_dirty(win);
                }
            }
            core::ptr::null_mut()
        }
        "appendAttributedString:" => {
            let extra = ATTRIBUTED_STRINGS.lock().get(&(a1 as usize)).cloned()
                .or_else(|| cf::read_cf_string(a1))
                .unwrap_or_default();
            if !self_obj.is_null() {
                ATTRIBUTED_STRINGS.lock()
                    .entry(self_obj as usize)
                    .or_default()
                    .push_str(&extra);
            }
            core::ptr::null_mut()
        }
        "stringWithString:" => {
            let s = cf::read_cf_string(a1).unwrap_or_default();
            cf::create_cf_string_from_str(&s)
        }
        "lowercaseString" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            cf::create_cf_string_from_str(&s.to_lowercase())
        }
        "uppercaseString" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            cf::create_cf_string_from_str(&s.to_uppercase())
        }
        "capitalizedString" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            let mut out = String::with_capacity(s.len());
            let mut new_word = true;
            for ch in s.chars() {
                if ch.is_alphanumeric() {
                    if new_word {
                        for uc in ch.to_uppercase() {
                            out.push(uc);
                        }
                        new_word = false;
                    } else {
                        for lc in ch.to_lowercase() {
                            out.push(lc);
                        }
                    }
                } else {
                    out.push(ch);
                    new_word = true;
                }
            }
            cf::create_cf_string_from_str(&out)
        }
        "string" => {
            if let Some(s) = ATTRIBUTED_STRINGS.lock().get(&(self_obj as usize)).cloned()
            {
                cf::create_cf_string_from_str(&s)
            } else if cf::read_cf_string(self_obj).is_some() {
                self_obj
            } else {
                empty_cf_string()
            }
        }
        "stringWithUTF8String:" => {
            cf::cf_string_create_with_cstring(core::ptr::null(), a1 as *const c_char, 0x0800_0100)
        }
        "stringWithFormat:" | "localizedStringWithFormat:" | "initWithFormat:" => {
            let fmt = cf::read_cf_string(a1).unwrap_or_default();
            let sw: [usize; 4] = unsafe { core::mem::transmute(stack_rect) };
            let args = [a2, a3, a4, sw[0], sw[1], sw[2], sw[3]];
            let fargs = [xmm0, xmm1, xmm2, xmm3];
            let formatted = format_ns_string(&fmt, &args, &fargs);
            if trace_objc() {
                eprintln!("[macrun-objc]   format {fmt:?} -> {formatted:?}");
            }
            cf::create_cf_string_from_str(&formatted)
        }
        "stringByAppendingFormat:" => {
            let base = cf::read_cf_string(self_obj).unwrap_or_default();
            let fmt = cf::read_cf_string(a1).unwrap_or_default();
            let sw: [usize; 4] = unsafe { core::mem::transmute(stack_rect) };
            let args = [a2, a3, a4, sw[0], sw[1], sw[2], sw[3]];
            let fargs = [xmm0, xmm1, xmm2, xmm3];
            let formatted = format!("{base}{}", format_ns_string(&fmt, &args, &fargs));
            cf::create_cf_string_from_str(&formatted)
        }
        "stringWithCharacters:length:" | "initWithCharacters:length:" => {
            cf::cf_string_create_with_characters(core::ptr::null(), a1 as *const u16, a2 as isize)
        }
        "characterAtIndex:" => {
            let mut ch: u16 = 0;
            cf::cf_string_get_characters(
                self_obj,
                cf::CfRange {
                    location: a1 as isize,
                    length: 1,
                },
                &raw mut ch,
            );
            (ch as usize) as *mut c_void
        }
        "isEqualToString:" => {
            let eq = match (cf::read_cf_string(self_obj), cf::read_cf_string(a1)) {
                (Some(a), Some(b)) => a == b,
                _ => self_obj == a1,
            };
            (if eq { 1usize } else { 0usize }) as *mut c_void
        }
        "stringByAppendingString:" => {
            let mut s = cf::read_cf_string(self_obj).unwrap_or_default();
            if let Some(ext) = cf::read_cf_string(a1) {
                s.push_str(&ext);
            }
            cf::create_cf_string_from_str(&s)
        }
        "caseInsensitiveCompare:" | "localizedCaseInsensitiveCompare:" => {
            let a = cf::read_cf_string(self_obj).unwrap_or_default().to_lowercase();
            let b = cf::read_cf_string(a1).unwrap_or_default().to_lowercase();
            let ord: isize = match a.cmp(&b) {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            };
            (ord as usize) as *mut c_void
        }
        "compare:" | "localizedCompare:" | "localizedStandardCompare:" => {
            if let (Some(a), Some(b)) = (
                ns_date_abs_time(self_obj as usize),
                ns_date_abs_time(a1 as usize),
            ) {
                let ord: isize = if a < b {
                    -1
                } else if a > b {
                    1
                } else {
                    0
                };
                return (ord as usize) as *mut c_void;
            }
            let a = cf::read_cf_string(self_obj).unwrap_or_default();
            let b = cf::read_cf_string(a1).unwrap_or_default();
            let ord: isize = match a.cmp(&b) {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            };
            (ord as usize) as *mut c_void
        }
        "isEqualToDate:" => {
            let eq = match (
                ns_date_abs_time(self_obj as usize),
                ns_date_abs_time(a1 as usize),
            ) {
                (Some(a), Some(b)) => (a - b).abs() < 1e-9,
                _ => self_obj == a1,
            };
            (if eq { 1usize } else { 0usize }) as *mut c_void
        }
        "dictionaryWithObjects:forKeys:count:" => cf::cf_dictionary_create(
            core::ptr::null(),
            a2 as *const *const c_void,
            a1 as *const *const c_void,
            a3 as isize,
            core::ptr::null(),
            core::ptr::null(),
        ),
        "objectForKey:" | "objectForKeyedSubscript:" => {
            if self_obj == (&raw const NSUSERDEFAULTS_SINGLETON) as *mut c_void {
                cf::cf_preferences_copy_app_value(a1, core::ptr::null())
            } else {
                cf::cf_dictionary_get_value(self_obj, a1) as *mut c_void
            }
        }
        "valueForKey:" => kvc_value_for_key(self_obj, a1),
        "setObject:forKey:" | "setObject:forKeyedSubscript:" => {
            if self_obj == (&raw const NSUSERDEFAULTS_SINGLETON) as *mut c_void {
                cf::cf_preferences_set_value(
                    a2 as *const c_void,
                    a1,
                    core::ptr::null(),
                    core::ptr::null(),
                    core::ptr::null(),
                );
                let _ = cf::cf_preferences_synchronize(
                    core::ptr::null(),
                    core::ptr::null(),
                    core::ptr::null(),
                );
            } else {
                cf::cf_dictionary_set_value(self_obj, a2 as *const c_void, a1 as *const c_void);
            }
            core::ptr::null_mut()
        }
        "stringForKey:" => {
            let v = cf::cf_preferences_copy_app_value(a1, core::ptr::null());
            if !v.is_null() && cf::read_cf_string(v).is_some() {
                v
            } else {
                core::ptr::null_mut()
            }
        }
        "boolForKey:" => {
            let v = cf::cf_preferences_copy_app_value(a1, core::ptr::null());
            let b = if v.is_null() {
                false
            } else if cf::cf_get_type_id(v) == cf::cf_boolean_get_type_id() {
                cf::cf_boolean_get_value(v) != 0
            } else if let Some(s) = cf::read_cf_string(v) {
                matches!(s.to_ascii_lowercase().as_str(), "1" | "true" | "yes")
            } else {
                let mut n: i64 = 0;
                cf::cf_number_get_value(v, 4, (&raw mut n) as *mut c_void) != 0 && n != 0
            };
            (if b { 1usize } else { 0usize }) as *mut c_void
        }
        "setBool:forKey:" => {
            let bval = if (a1 as usize & 0xff) != 0 {
                cf::K_CF_BOOLEAN_TRUE.0
            } else {
                cf::K_CF_BOOLEAN_FALSE.0
            };
            cf::cf_preferences_set_value(
                a2 as *const c_void,
                bval,
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
            );
            let _ = cf::cf_preferences_synchronize(
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
            );
            core::ptr::null_mut()
        }
        "integerForKey:" => {
            let v = cf::cf_preferences_copy_app_value(a1, core::ptr::null());
            let mut n: i64 = 0;
            if !v.is_null() {
                if cf::cf_number_get_value(v, 4, (&raw mut n) as *mut c_void) == 0 {
                    if let Some(s) = cf::read_cf_string(v) {
                        n = s.trim().parse::<i64>().unwrap_or(0);
                    }
                }
            }
            (n as isize as usize) as *mut c_void
        }
        "setInteger:forKey:" => {
            let n = (a1 as isize) as i64;
            let num = cf::cf_number_create(core::ptr::null(), 4, (&raw const n) as *const c_void);
            cf::cf_preferences_set_value(
                a2 as *const c_void,
                num,
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
            );
            let _ = cf::cf_preferences_synchronize(
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
            );
            core::ptr::null_mut()
        }
        "arrayForKey:" => {
            let v = cf::cf_preferences_copy_app_value(a1, core::ptr::null());
            if !v.is_null() && cf::cf_get_type_id(v) == cf::cf_array_get_type_id() {
                v
            } else {
                core::ptr::null_mut()
            }
        }
        "dictionaryForKey:" => {
            let v = cf::cf_preferences_copy_app_value(a1, core::ptr::null());
            if !v.is_null() && cf::cf_get_type_id(v) == cf::cf_dictionary_get_type_id() {
                v
            } else {
                core::ptr::null_mut()
            }
        }
        "dataForKey:" => {
            let v = cf::cf_preferences_copy_app_value(a1, core::ptr::null());
            if !v.is_null() && cf::cf_get_type_id(v) == cf::cf_data_get_type_id() {
                v
            } else {
                core::ptr::null_mut()
            }
        }
        "URLForKey:" => {
            let v = cf::cf_preferences_copy_app_value(a1, core::ptr::null());
            if !v.is_null() {
                if let Some(s) = cf::read_cf_string(v) {
                    if !s.is_empty() {
                        let nsurl_cls = (&raw const OBJC_CLASS_NSURL) as *mut c_void;
                        let sel = if s.starts_with('/') {
                            sel_register_name(c"fileURLWithPath:".as_ptr())
                        } else {
                            sel_register_name(c"URLWithString:".as_ptr())
                        };
                        return msg_send1(nsurl_cls, sel, v);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "dictionaryRepresentation" => {
            let keys = cf::cf_preferences_copy_key_list(
                core::ptr::null(),
                core::ptr::null(),
                core::ptr::null(),
            );
            let dict = cf::cf_dictionary_create_mutable(
                core::ptr::null(),
                0,
                core::ptr::null(),
                core::ptr::null(),
            );
            if !keys.is_null() && !dict.is_null() {
                let n = cf::cf_array_get_count(keys);
                for i in 0..n {
                    let k = cf::cf_array_get_value_at_index(keys, i);
                    if !k.is_null() {
                        let val = cf::cf_preferences_copy_app_value(k, core::ptr::null());
                        if !val.is_null() {
                            cf::cf_dictionary_set_value(dict, k, val);
                        }
                    }
                }
            }
            dict
        }
        "removeObjectForKey:" => {
            if self_obj == (&raw const NSUSERDEFAULTS_SINGLETON) as *mut c_void {
                cf::cf_preferences_set_value(
                    a1,
                    core::ptr::null(),
                    core::ptr::null(),
                    core::ptr::null(),
                    core::ptr::null(),
                );
                let _ = cf::cf_preferences_synchronize(
                    core::ptr::null(),
                    core::ptr::null(),
                    core::ptr::null(),
                );
            } else if !self_obj.is_null() {
                cf::cf_dictionary_remove_value(self_obj, a1);
            }
            core::ptr::null_mut()
        }
        "registerDefaults:" => {
            if self_obj == (&raw const NSUSERDEFAULTS_SINGLETON) as *mut c_void {
                cf::register_user_defaults(a1);
            }
            core::ptr::null_mut()
        }
        "synchronize" => {
            (cf::cf_preferences_synchronize(core::ptr::null(), core::ptr::null(), core::ptr::null())
                as usize) as *mut c_void
        }
        "arrayWithObjects:" => {
            let mut ptrs: Vec<*const c_void> = Vec::with_capacity(8);
            let reg_args = [a1 as usize, a2, a3, a4];
            let mut hit_nil = false;
            for v in reg_args {
                if v == 0 {
                    hit_nil = true;
                    break;
                }
                ptrs.push(v as *const c_void);
            }
            if !hit_nil {
                let stack_words: [usize; 4] = unsafe { core::mem::transmute(stack_rect) };
                for v in stack_words {
                    if v == 0 {
                        break;
                    }
                    ptrs.push(v as *const c_void);
                }
            }
            cf::cf_array_create(
                core::ptr::null(),
                ptrs.as_ptr(),
                ptrs.len() as isize,
                core::ptr::null(),
            )
        }
        "arrayWithObjects:count:" | "initWithObjects:count:" => cf::cf_array_create(
            core::ptr::null(),
            a1 as *const *const c_void,
            a2 as isize,
            core::ptr::null(),
        ),
        "arrayWithObject:" => {
            if a1.is_null() {
                cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null())
            } else {
                let p = a1 as *const c_void;
                cf::cf_array_create(core::ptr::null(), &raw const p, 1, core::ptr::null())
            }
        }
        "arrayWithArray:" | "initWithArray:" | "initWithArray:copyItems:" => {
            let is_set_cls = self_obj as usize == (&raw const crate::objc_extra::OBJC_CLASS_NSSET) as usize
                || self_obj as usize == (&raw const OBJC_CLASS_NSMUTABLESET) as usize;
            let is_set = is_set_cls
                || MUTABLE_SETS.with(|m| m.contains_key(&(self_obj as usize)));
            if is_set {
                let obj = if self_obj.is_null() || is_set_cls {
                    objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void)
                } else {
                    self_obj
                };
                let mut items = Vec::new();
                if !a1.is_null() {
                    let n = cf::cf_array_get_count(a1 as *const c_void);
                    for i in 0..n {
                        let v = cf::cf_array_get_value_at_index(a1 as *const c_void, i) as usize;
                        if v != 0 && !items.contains(&v) {
                            items.push(v);
                        }
                    }
                }
                MUTABLE_SETS.lock()
                    .insert(obj as usize, items);
                obj
            } else if a1.is_null() {
                cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null())
            } else {
                cf::cf_array_create_mutable_copy(core::ptr::null(), 0, a1 as *const c_void)
            }
        }
        "setWithArray:" | "setWithSet:" | "setWithObject:" => {
            let obj = objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void);
            let mut items = Vec::new();
            if sname == "setWithObject:" {
                if !a1.is_null() {
                    items.push(a1 as usize);
                }
            } else if sname == "setWithSet:" {
                if let Some(src) = MUTABLE_SETS.lock().get(&(a1 as usize)).cloned()
                {
                    items = src;
                }
            } else if !a1.is_null() {
                let n = cf::cf_array_get_count(a1 as *const c_void);
                for i in 0..n {
                    let v = cf::cf_array_get_value_at_index(a1 as *const c_void, i) as usize;
                    if v != 0 && !items.contains(&v) {
                        items.push(v);
                    }
                }
            }
            MUTABLE_SETS.lock()
                .insert(obj as usize, items);
            obj
        }
        "dictionaryWithObject:forKey:" => {
            let d = cf::cf_dictionary_create_mutable(
                core::ptr::null(),
                0,
                core::ptr::null(),
                core::ptr::null(),
            );
            if !a1.is_null() && a2 != 0 {
                cf::cf_dictionary_set_value(d, a2 as *const c_void, a1 as *const c_void);
            }
            d
        }
        "dictionaryWithDictionary:" | "initWithDictionary:" | "initWithDictionary:copyItems:" => {
            let d = cf::cf_dictionary_create_mutable(
                core::ptr::null(),
                0,
                core::ptr::null(),
                core::ptr::null(),
            );
            if !a1.is_null() {
                let n = cf::cf_dictionary_get_count(a1 as *const c_void);
                if n > 0 {
                    let mut keys = vec![core::ptr::null::<c_void>(); n as usize];
                    let mut vals = vec![core::ptr::null::<c_void>(); n as usize];
                    cf::cf_dictionary_get_keys_and_values(
                        a1 as *const c_void,
                        keys.as_mut_ptr(),
                        vals.as_mut_ptr(),
                    );
                    for i in 0..(n as usize) {
                        cf::cf_dictionary_set_value(d, keys[i], vals[i]);
                    }
                }
            }
            d
        }
        "numberWithInt:" => {
            let v = (a1 as usize as u32 as i32) as i64;
            cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
        }
        "numberWithUnsignedInt:" => {
            let v = (a1 as usize as u32) as i64;
            cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
        }
        "numberWithShort:" => {
            let v = (a1 as usize as u16 as i16) as i64;
            cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
        }
        "numberWithUnsignedShort:" => {
            let v = (a1 as usize as u16) as i64;
            cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
        }
        "numberWithChar:" => {
            let v = (a1 as usize as u8 as i8) as i64;
            cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
        }
        "numberWithUnsignedChar:" => {
            let v = (a1 as usize as u8) as i64;
            cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
        }
        "numberWithDouble:" | "initWithDouble:" => {
            let v = xmm0;
            cf::cf_number_create(core::ptr::null(), 13, (&raw const v) as *const c_void)
        }
        "numberWithFloat:" | "initWithFloat:" => {
            let v = f32::from_bits(xmm0.to_bits() as u32) as f64;
            cf::cf_number_create(core::ptr::null(), 13, (&raw const v) as *const c_void)
        }
        "stringFromNumber:" => {
            if let Some(v) = read_ns_number_f64(a1) {
                let txt = if v.fract().abs() < 1e-9 {
                    format!("{}", v.round() as i64)
                } else {
                    format!("{v}")
                };
                cf::create_cf_string_from_str(&txt)
            } else {
                empty_cf_string()
            }
        }
        "numberFromString:" => {
            if let Some(st) = cf::read_cf_string(a1) {
                let trimmed = st.trim();
                if let Ok(iv) = trimmed.parse::<i64>() {
                    return cf::cf_number_create(core::ptr::null(), 4, (&raw const iv) as *const c_void);
                }
                if let Ok(fv) = trimmed.parse::<f64>() {
                    return cf::cf_number_create(core::ptr::null(), 13, (&raw const fv) as *const c_void);
                }
            }
            core::ptr::null_mut()
        }
        "isEqualToNumber:" => {
            let eq = match (read_ns_number_f64(self_obj), read_ns_number_f64(a1)) {
                (Some(a), Some(b)) => a == b,
                _ => self_obj == a1,
            };
            (if eq { 1usize } else { 0usize }) as *mut c_void
        }
        "valueWithNonretainedObject:" => {
            let val = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            NONRETAINED_VALUES.lock()
                .insert(val as usize, a1 as usize);
            val
        }
        "nonretainedObjectValue" => NONRETAINED_VALUES.lock().get(&(self_obj as usize)).copied()
            .unwrap_or(0) as *mut c_void,
        "numberWithInteger:"
        | "numberWithLong:"
        | "numberWithLongLong:"
        | "numberWithUnsignedInteger:"
        | "numberWithUnsignedLong:"
        | "numberWithUnsignedLongLong:" => {
            let v = a1 as usize as i64;
            cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
        }
        "numberWithBool:" => {
            let v: i64 = if (a1 as usize & 0xff) != 0 { 1 } else { 0 };
            cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void)
        }
        "intValue"
        | "integerValue"
        | "longValue"
        | "longLongValue"
        | "unsignedIntValue"
        | "unsignedIntegerValue"
        | "unsignedLongValue"
        | "boolValue" => {
            let mut out: i64 = 0;
            if cf::cf_number_get_value(self_obj, 4, (&raw mut out) as *mut c_void) != 0 {
                if sname == "boolValue" {
                    return (if out != 0 { 1usize } else { 0usize }) as *mut c_void;
                }
                return out as usize as *mut c_void;
            }
            if is_valid_ptr(self_obj as usize) && !is_objc_class(self_obj) {
                let isa = unsafe { *(self_obj as *const usize) };
                if isa == (&raw const OBJC_CLASS_NSCONSTANTINTNUM) as usize {
                    let v = unsafe { *((self_obj as *const u8).add(16) as *const i64) };
                    return if sname == "boolValue" {
                        (if v != 0 { 1usize } else { 0usize }) as *mut c_void
                    } else {
                        v as usize as *mut c_void
                    };
                }
                if isa == (&raw const crate::objc_extra::OBJC_CLASS_NSCONSTANTDOUBLENUMBER) as usize {
                    let v = unsafe { *((self_obj as *const u8).add(8) as *const f64) };
                    return if sname == "boolValue" {
                        (if v != 0.0 { 1usize } else { 0usize }) as *mut c_void
                    } else {
                        (v as i64) as usize as *mut c_void
                    };
                }
                if isa == (&raw const crate::objc_extra::OBJC_CLASS_NSCONSTANTFLOATNUMBER) as usize {
                    let v = unsafe { *((self_obj as *const u8).add(8) as *const f32) };
                    return if sname == "boolValue" {
                        (if v != 0.0 { 1usize } else { 0usize }) as *mut c_void
                    } else {
                        (v as i64) as usize as *mut c_void
                    };
                }
            }
            if let Some(s) = cf::read_cf_string(self_obj) {
                let trimmed = s.trim_start();
                if sname == "boolValue" {
                    let b = trimmed
                        .chars()
                        .find(|c| *c != '+' && *c != '-' && *c != '0')
                        .is_some_and(|c| matches!(c, 'Y' | 'y' | 'T' | 't' | '1'..='9'));
                    return (if b { 1usize } else { 0usize }) as *mut c_void;
                }
                let v = trimmed
                    .split(|c: char| !c.is_ascii_digit() && c != '-' && c != '+')
                    .next()
                    .and_then(|tok| tok.parse::<i64>().ok())
                    .unwrap_or(0);
                return v as usize as *mut c_void;
            }
            let key = CELL_TO_CONTROL
                .lock()
                .get(&(self_obj as usize))
                .copied()
                .unwrap_or(self_obj as usize);
            if let Some(num) = CONTROL_NUMERIC_VALUES.lock().get(&key).copied() {
                return if sname == "boolValue" {
                    (if num != 0.0 { 1usize } else { 0usize }) as *mut c_void
                } else {
                    (num as i64) as usize as *mut c_void
                };
            }
            if let Some(t) = NIB_VIEW_META.lock().get(&key).map(|m| m.title.clone()) {
                if let Ok(num) = t.trim().parse::<f64>() {
                    return if sname == "boolValue" {
                        (if num != 0.0 { 1usize } else { 0usize }) as *mut c_void
                    } else {
                        (num as i64) as usize as *mut c_void
                    };
                }
            }
            core::ptr::null_mut()
        }
        "description" => cf::create_cf_string_from_str("<ObjCObject>"),
        "beginActivityWithOptions:reason:" => (&raw const NSPROCESSINFO_SINGLETON) as *mut c_void,
        "sharedApplication" => shared_application(self_obj),
        "mainScreen" | "screen" => {
            let screens = ensure_nsscreens();
            screens
                .first()
                .map(|(p, _, _)| *p as *mut c_void)
                .unwrap_or_else(|| (&raw const NSSCREEN_MAIN_SINGLETON) as *mut c_void)
        }
        "localizedName" => {
            let screens = ensure_nsscreens();
            let name = screens
                .iter()
                .find(|(p, _, _)| *p == self_obj as usize)
                .or_else(|| screens.first())
                .map(|(_, d, _)| d.name.as_str())
                .unwrap_or("Built-in Display");
            cf::create_cf_string_from_str(name)
        }
        "screens" => {
            let screens = ensure_nsscreens();
            let ptrs: Vec<*const c_void> = screens.iter().map(|(p, _, _)| *p as *const c_void).collect();
            cf::cf_array_create(core::ptr::null(), ptrs.as_ptr(), ptrs.len() as isize, core::ptr::null())
        }
        "deviceDescription" => {
            let screens = ensure_nsscreens();
            screens
                .iter()
                .find(|(p, _, _)| *p == self_obj as usize)
                .or_else(|| screens.first())
                .map(|(_, _, dict)| *dict as *mut c_void)
                .unwrap_or(core::ptr::null_mut())
        }
        "depth" => 520usize as *mut c_void, // NSWindowDepth 32-bit ARGB (24-bit color)
        "colorSpace" => (&raw const OBJC_CLASS_NSCOLORSPACE) as *mut c_void,
        "alloc" | "allocWithZone:" => objc_alloc(self_obj),
        "new" => objc_alloc_init(self_obj),
        "init" | "initWithCapacity:" => {
            if !self_obj.is_null() && !is_objc_class(self_obj) {
                let isa = unsafe { *(self_obj as *const usize) };
                if isa == (&raw const crate::objc_extra::OBJC_CLASS_NSMUTABLEDICTIONARY) as usize
                    || isa == (&raw const OBJC_CLASS_NSDICTIONARY) as usize
                {
                    return cf::cf_dictionary_create_mutable(
                        core::ptr::null(),
                        0,
                        core::ptr::null(),
                        core::ptr::null(),
                    );
                }
                if isa == (&raw const OBJC_CLASS_NSMUTABLEARRAY) as usize
                    || isa == (&raw const OBJC_CLASS_NSARRAY) as usize
                {
                    return cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null());
                }
                if isa == (&raw const OBJC_CLASS_NSMUTABLESET) as usize
                    || isa == (&raw const crate::objc_extra::OBJC_CLASS_NSSET) as usize
                {
                    MUTABLE_SETS.lock()
                        .entry(self_obj as usize)
                        .or_default();
                    return self_obj;
                }
                if isa == (&raw const OBJC_CLASS_NSSTRING) as usize
                    || isa == (&raw const OBJC_CLASS_NSMUTABLESTRING) as usize
                {
                    return cf::create_cf_string_from_str("");
                }
            }
            if is_ns_menu(self_obj) {
                menubar::register_menu(self_obj as usize, "");
            } else if is_ns_menu_item(self_obj) {
                menubar::register_menu_item(self_obj as usize, false);
            } else if is_ns_date_receiver(self_obj) && !is_objc_class(self_obj) {
                let now = current_cf_absolute_time();
                let mut guard = NSDATES.lock();
                guard
                    .entry(self_obj as usize)
                    .or_insert(now);
            } else if !is_objc_class(self_obj)
                && objc_opt_is_kind_of_class(
                    self_obj as *const c_void,
                    (&raw const OBJC_CLASS_NSVIEW) as *const c_void,
                ) != 0
            {
                WINDOW_FRAMES.lock()
                    .entry(self_obj as usize)
                    .or_insert_with(darwin_gui::coregraphics::CGRect::default);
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
    "encodedData",
    "setArray:",
    "null",
    "scannerWithString:",
    "isAtEnd",
    "removeAllObjects",
    "allObjects",
    "allKeys",
    "allValues",
    "setDictionary:",
    "arrayByAddingObject:",
    "isEqualToArray:",
    "mutableCopy",
    "mutableCopyWithZone:",
    "strongToWeakObjectsMapTable",
    "weakToStrongObjectsMapTable",
    "strongToStrongObjectsMapTable",
    "weakToWeakObjectsMapTable",
    "mapTableWithKeyOptions:valueOptions:",
    "objectEnumerator",
    "reverseObjectEnumerator",
    "keyEnumerator",
    "nextObject",
    "initWithString:",
    "initWithString:attributes:",
    "initWithAttributedString:",
    "textStorage",
    "setAttributedString:",
    "setString:",
    "replaceCharactersInRange:withString:",
    "replaceCharactersInRange:withAttributedString:",
    "appendAttributedString:",
    "stringWithString:",
    "lowercaseString",
    "uppercaseString",
    "capitalizedString",
    "string",
    "stringWithUTF8String:",
    "stringWithFormat:",
    "localizedStringWithFormat:",
    "initWithFormat:",
    "stringByAppendingFormat:",
    "stringWithCharacters:length:",
    "initWithCharacters:length:",
    "characterAtIndex:",
    "isEqualToString:",
    "stringByAppendingString:",
    "caseInsensitiveCompare:",
    "localizedCaseInsensitiveCompare:",
    "compare:",
    "localizedCompare:",
    "localizedStandardCompare:",
    "isEqualToDate:",
    "dictionaryWithObjects:forKeys:count:",
    "objectForKey:",
    "objectForKeyedSubscript:",
    "valueForKey:",
    "setObject:forKey:",
    "setObject:forKeyedSubscript:",
    "stringForKey:",
    "boolForKey:",
    "setBool:forKey:",
    "integerForKey:",
    "setInteger:forKey:",
    "arrayForKey:",
    "dictionaryForKey:",
    "dataForKey:",
    "URLForKey:",
    "dictionaryRepresentation",
    "removeObjectForKey:",
    "registerDefaults:",
    "synchronize",
    "arrayWithObjects:",
    "arrayWithObjects:count:",
    "initWithObjects:count:",
    "arrayWithObject:",
    "arrayWithArray:",
    "initWithArray:",
    "initWithArray:copyItems:",
    "setWithArray:",
    "setWithSet:",
    "setWithObject:",
    "dictionaryWithObject:forKey:",
    "dictionaryWithDictionary:",
    "initWithDictionary:",
    "initWithDictionary:copyItems:",
    "numberWithInt:",
    "numberWithUnsignedInt:",
    "numberWithShort:",
    "numberWithUnsignedShort:",
    "numberWithChar:",
    "numberWithUnsignedChar:",
    "numberWithDouble:",
    "initWithDouble:",
    "numberWithFloat:",
    "initWithFloat:",
    "stringFromNumber:",
    "numberFromString:",
    "isEqualToNumber:",
    "valueWithNonretainedObject:",
    "nonretainedObjectValue",
    "numberWithInteger:",
    "numberWithLong:",
    "numberWithLongLong:",
    "numberWithUnsignedInteger:",
    "numberWithUnsignedLong:",
    "numberWithUnsignedLongLong:",
    "numberWithBool:",
    "intValue",
    "integerValue",
    "longValue",
    "longLongValue",
    "unsignedIntValue",
    "unsignedIntegerValue",
    "unsignedLongValue",
    "boolValue",
    "description",
    "beginActivityWithOptions:reason:",
    "sharedApplication",
    "mainScreen",
    "screen",
    "localizedName",
    "screens",
    "deviceDescription",
    "depth",
    "colorSpace",
    "alloc",
    "allocWithZone:",
    "new",
    "init",
    "initWithCapacity:",
];
