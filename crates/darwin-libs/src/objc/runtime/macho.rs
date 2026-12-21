use crate::objc::*;

#[repr(C)]
pub(in crate::objc) struct MachOObjcClass {
    pub(in crate::objc) isa: *const MachOObjcClass,
    pub(in crate::objc) superclass: *const MachOObjcClass,
    pub(in crate::objc) cache: *const c_void,
    pub(in crate::objc) vtable: *const c_void,
    pub(in crate::objc) data: usize,
}

#[repr(C)]
pub(in crate::objc) struct MachOClassRo {
    pub(in crate::objc) flags: u32,
    pub(in crate::objc) instance_start: u32,
    pub(in crate::objc) instance_size: u32,
    pub(in crate::objc) reserved: u32,
    pub(in crate::objc) ivar_layout: *const c_void,
    pub(in crate::objc) name: *const c_char,
    pub(in crate::objc) base_methods: *const c_void,
    pub(in crate::objc) base_protocols: *const c_void,
    pub(in crate::objc) ivars: *const c_void,
}

#[repr(C)]
pub(in crate::objc) struct MachOCategory {
    pub(in crate::objc) _name: *const c_char,
    pub(in crate::objc) cls: *const MachOObjcClass,
    pub(in crate::objc) instance_methods: *const c_void,
    pub(in crate::objc) class_methods: *const c_void,
    pub(in crate::objc) _protocols: *const c_void,
    pub(in crate::objc) _instance_properties: *const c_void,
}

#[repr(C)]
pub(in crate::objc) struct MachOObjcSuper {
    pub(in crate::objc) receiver: *mut c_void,
    pub(in crate::objc) current_class: *const MachOObjcClass,
}

/// `(messageText, informativeText, buttonTitles)` per live `NSAlert`.
pub(in crate::objc) static NS_ALERTS: crate::StateMap<usize, (String, String, Vec<String>)> = crate::StateMap::new();

pub(in crate::objc) fn is_class_named_obj(obj: *mut c_void, name: &str) -> bool {
    if obj.is_null() || is_objc_class(obj) {
        return false;
    }
    let target = match name {
        "NSAlert" => (&raw const OBJC_CLASS_NSALERT) as *const c_void,
        _ => return false,
    };
    objc_opt_is_kind_of_class(obj as *const c_void, target) != 0
}

pub(in crate::objc) static BITMAP_IMAGE_REPS: crate::StateMap<usize, (usize, usize, usize, usize)> = crate::StateMap::new();
pub(in crate::objc) static RECONCILED_IVAR_CLASSES: crate::StateMap<usize, usize> = crate::StateMap::new();

/// Reconcile Objective-C 2.0 non-fragile ivar offsets for `cls` and its superclass chain.
/// When a Mach-O subclass was compiled with `ro.instance_start < superclass.instance_size`
/// (e.g. QLab's `Cue -> VideoCue -> TextCue`), Apple's `libobjc` slides the subclass's
/// `__objc_ivar` offsets upward so subclass ivars never overwrite superclass ivars such as
/// `os_unfair_lock` fields.
pub(in crate::objc) fn reconcile_nonfragile_ivars(cls: *const c_void) -> usize {
    let cls_addr = cls as usize;
    if !is_valid_ptr(cls_addr) {
        return 8;
    }
    if let Some(&sz) = RECONCILED_IVAR_CLASSES.lock().get(&cls_addr)
    {
        return sz;
    }

    // Walk up to build [topmost_macho_super, ..., cls].
    let mut chain: Vec<usize> = Vec::with_capacity(8);
    let mut cur = cls as *const MachOObjcClass;
    for _ in 0..64 {
        let addr = cur as usize;
        if !is_valid_ptr(addr) {
            break;
        }
        let mc = unsafe { &*cur };
        if mc.vtable as usize == OBJC_CLASS_MAGIC {
            break;
        }
        chain.push(addr);
        if mc.superclass == cur {
            break;
        }
        cur = mc.superclass;
    }
    chain.reverse();

    let mut guard = RECONCILED_IVAR_CLASSES.lock();
    let map = &mut *guard;
    let mut super_size: usize = 8; // built-in root classes only occupy `isa` in guest memory
    for addr in chain {
        if let Some(&existing) = map.get(&addr) {
            super_size = existing;
            continue;
        }
        let mc = unsafe { &*(addr as *const MachOObjcClass) };
        if (mc.data & 3) != 0 {
            let swift_sz = unsafe { *((addr + 56) as *const u32) } as usize;
            let sz = if swift_sz <= 65536 {
                swift_sz.max(super_size)
            } else {
                super_size
            };
            map.insert(addr, sz);
            super_size = sz;
            continue;
        }
        let ro_addr = mc.data & !7usize;
        if !is_valid_ptr(ro_addr) {
            map.insert(addr, super_size);
            continue;
        }
        let ro = unsafe { &*(ro_addr as *const MachOClassRo) };
        let inst_start = ro.instance_start as usize;
        let inst_size = ro.instance_size as usize;
        if inst_start > inst_size || inst_size > 65536 {
            map.insert(addr, super_size);
            continue;
        }
        let reconciled = if inst_start < super_size {
            // Round delta up to 16 bytes so any 16-byte SIMD/GLKMatrix4 ivars preserve alignment.
            let delta = ((super_size - inst_start) + 15) & !15;
            let ivars = unsafe { *((ro_addr + CLASS_RO_IVARS_OFFSET) as *const usize) };
            if is_valid_ptr(ivars) {
                let entsize = (unsafe { *(ivars as *const u32) } & 0xffff) as usize;
                let count = unsafe { *((ivars + 4) as *const u32) } as usize;
                if entsize >= 32 && count <= 65536 {
                    for i in 0..count {
                        let ent = ivars + 8 + i * entsize;
                        let off_ptr = unsafe { *(ent as *const usize) };
                        if (0x10000..0x0000_7fff_ffff_ffff).contains(&off_ptr) {
                            let cur_off = unsafe { *(off_ptr as *const u32) };
                            unsafe { *(off_ptr as *mut u32) = cur_off.wrapping_add(delta as u32) };
                        }
                    }
                }
            }
            (inst_size + delta).min(65536)
        } else {
            inst_size.max(super_size)
        };
        map.insert(addr, reconciled);
        super_size = reconciled;
    }
    super_size
}

pub(in crate::objc) fn macho_instance_size(cls: *const c_void) -> usize {
    let mut max_sz: usize = reconcile_nonfragile_ivars(cls).max(64);
    let mut cur = cls as *const MachOObjcClass;
    for _ in 0..64 {
        let addr = cur as usize;
        if !is_valid_ptr(addr) {
            break;
        }
        let mc = unsafe { &*cur };
        let dyn_sz = crate::objc::runtime_ext::dynamic_class_instance_size(addr);
        if dyn_sz > 0 && dyn_sz <= 65536 {
            max_sz = max_sz.max(dyn_sz);
        }
        if mc.vtable as usize == OBJC_CLASS_MAGIC {
            if mc.superclass.is_null() || mc.superclass == cur {
                break;
            }
            cur = mc.superclass;
            continue;
        }
        // Swift class metadata (`(data & 3) != 0`) stores `instanceSize: u32` at offset 56.
        if (mc.data & 3) != 0 {
            let swift_sz = unsafe { *((addr + 56) as *const u32) } as usize;
            if swift_sz <= 65536 {
                max_sz = max_sz.max(swift_sz);
            }
        }
        let ro_addr = mc.data & !7usize;
        if is_valid_ptr(ro_addr) {
            let ro = unsafe { &*(ro_addr as *const MachOClassRo) };
            let sz = ro.instance_size as usize;
            if sz <= 65536 {
                max_sz = max_sz.max(sz);
            }
            // Also scan ivar offsets in case runtime ivar sliding or subclassing placed an ivar past `ro.instance_size`.
            let ivars = unsafe { *((ro_addr + CLASS_RO_IVARS_OFFSET) as *const usize) };
            if is_valid_ptr(ivars) {
                let entsize = (unsafe { *(ivars as *const u32) } & 0xffff) as usize;
                let count = unsafe { *((ivars + 4) as *const u32) } as usize;
                if entsize >= 32 && count <= 65536 {
                    for i in 0..count {
                        let ent = ivars + 8 + i * entsize;
                        let off_ptr = unsafe { *(ent as *const usize) };
                        let ivar_sz = unsafe { *((ent + 28) as *const u32) } as usize;
                        if (0x10000..0x0000_7fff_ffff_ffff).contains(&off_ptr) {
                            let off = unsafe { *(off_ptr as *const u32) } as usize;
                            let end = off.saturating_add(ivar_sz.max(8));
                            if end <= 65536 {
                                max_sz = max_sz.max(end);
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
    max_sz.saturating_add(64).clamp(64, 65536)
}

/// Look up a Mach-O `ivar_t*` entry by name inside a single Mach-O class (non-recursive).
pub(in crate::objc) fn macho_lookup_ivar_in_class(cls: *const c_void, name: &str) -> *mut c_void {
    let addr = cls as usize;
    if !is_valid_ptr(addr) {
        return core::ptr::null_mut();
    }
    let mc = unsafe { &*(cls as *const MachOObjcClass) };
    if mc.vtable as usize == OBJC_CLASS_MAGIC {
        return core::ptr::null_mut();
    }
    let ro_addr = mc.data & !7usize;
    if !is_valid_ptr(ro_addr) {
        return core::ptr::null_mut();
    }
    let ivars = unsafe { *((ro_addr + CLASS_RO_IVARS_OFFSET) as *const usize) };
    if !is_valid_ptr(ivars) {
        return core::ptr::null_mut();
    }
    let entsize = (unsafe { *(ivars as *const u32) } & 0xffff) as usize;
    let count = unsafe { *((ivars + 4) as *const u32) } as usize;
    if entsize < 32 || count > 65536 {
        return core::ptr::null_mut();
    }
    for i in 0..count {
        let ent = ivars + 8 + i * entsize;
        let name_ptr = unsafe { *((ent + 8) as *const *const c_char) };
        if is_valid_ptr(name_ptr as usize) {
            if let Ok(s) = unsafe { CStr::from_ptr(name_ptr) }.to_str() {
                if s == name {
                    return ent as *mut c_void;
                }
            }
        }
    }
    core::ptr::null_mut()
}

/// Return the superclass pointer for either a dynamic (`ObjcClass`) or Mach-O class.
pub(in crate::objc) fn class_superclass_ptr(cls: *const c_void) -> *const c_void {
    if !is_valid_ptr(cls as usize) {
        return core::ptr::null();
    }
    unsafe { (*(cls as *const MachOObjcClass)).superclass as *const c_void }
}

pub(in crate::objc) fn for_each_method_in_list(list_ptr: *const c_void, mut f: impl FnMut(&str, usize)) {
    let addr = list_ptr as usize;
    if addr < 0x10000 || addr >= 0x0000_7fff_ffff_ffff || (addr & 3) != 0 {
        return;
    }
    let entsize_and_flags = unsafe { *(list_ptr as *const u32) };
    let count = unsafe { *((list_ptr as *const u32).add(1)) } as usize;
    if count == 0 || count > 65536 {
        return;
    }
    let is_small = (entsize_and_flags & 0x8000_0000) != 0;
    let is_direct_sel = (entsize_and_flags & 0x4000_0000) != 0;
    let entsize = (entsize_and_flags & 0x0000_ffff) as usize;
    let entries_base = addr + 8;

    if is_small {
        if entsize < 12 {
            return;
        }
        for i in 0..count {
            let entry = entries_base + i * entsize;
            let name_off = unsafe { *(entry as *const i32) };
            let imp_off = unsafe { *((entry + 8) as *const i32) };
            let name_target = entry.wrapping_add(name_off as isize as usize);
            let sel_ptr: *const c_char = if is_direct_sel {
                name_target as *const c_char
            } else {
                if !is_valid_ptr(name_target) {
                    continue;
                }
                unsafe { *(name_target as *const *const c_char) }
            };
            if (sel_ptr as usize) < 0x10000 || (sel_ptr as usize) >= 0x0000_7fff_ffff_ffff {
                continue;
            }
            let imp = (entry + 8).wrapping_add(imp_off as isize as usize);
            if !(0x10000..0x0000_7fff_ffff_ffff).contains(&imp) {
                continue;
            }
            if let Ok(sel_name) = unsafe { CStr::from_ptr(sel_ptr) }.to_str() {
                f(sel_name, imp);
            }
        }
    } else if entsize >= 24 {
        for i in 0..count {
            let entry = entries_base + i * entsize;
            let sel_ptr = unsafe { *(entry as *const *const c_char) };
            let imp = unsafe { *((entry + 16) as *const usize) };
            if (sel_ptr as usize) < 0x10000 || (sel_ptr as usize) >= 0x0000_7fff_ffff_ffff {
                continue;
            }
            if !(0x10000..0x0000_7fff_ffff_ffff).contains(&imp) {
                continue;
            }
            if let Ok(sel_name) = unsafe { CStr::from_ptr(sel_ptr) }.to_str() {
                f(sel_name, imp);
            }
        }
    }
}

pub(in crate::objc) fn lookup_method_in_list(list_ptr: *const c_void, target_sel: &str) -> usize {
    let mut found = 0usize;
    for_each_method_in_list(list_ptr, |sel_name, imp| {
        if found == 0 && sel_name == target_sel {
            found = imp;
        }
    });
    found
}

pub(in crate::objc) fn lookup_method_with_ret_type_in_list(list_ptr: *const c_void, target_sel: &str) -> Option<(usize, u8)> {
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

    if is_small {
        if entsize < 12 {
            return None;
        }
        for i in 0..count {
            let entry = entries_base + i * entsize;
            let name_off = unsafe { *(entry as *const i32) };
            let types_off = unsafe { *((entry + 4) as *const i32) };
            let imp_off = unsafe { *((entry + 8) as *const i32) };
            let name_target = entry.wrapping_add(name_off as isize as usize);
            let sel_ptr: *const c_char = if is_direct_sel {
                name_target as *const c_char
            } else {
                if !is_valid_ptr(name_target) {
                    continue;
                }
                unsafe { *(name_target as *const *const c_char) }
            };
            if (sel_ptr as usize) < 0x10000 || (sel_ptr as usize) >= 0x0000_7fff_ffff_ffff {
                continue;
            }
            if unsafe { CStr::from_ptr(sel_ptr) }.to_str().ok() != Some(target_sel) {
                continue;
            }
            let imp = (entry + 8).wrapping_add(imp_off as isize as usize);
            if !(0x10000..0x0000_7fff_ffff_ffff).contains(&imp) {
                continue;
            }
            let types_ptr = (entry + 4).wrapping_add(types_off as isize as usize) as *const u8;
            let ret_ch = if (0x10000..0x0000_7fff_ffff_ffff).contains(&(types_ptr as usize)) {
                unsafe { *types_ptr }
            } else {
                b'@'
            };
            return Some((imp, ret_ch));
        }
    } else if entsize >= 24 {
        for i in 0..count {
            let entry = entries_base + i * entsize;
            let sel_ptr = unsafe { *(entry as *const *const c_char) };
            if (sel_ptr as usize) < 0x10000 || (sel_ptr as usize) >= 0x0000_7fff_ffff_ffff {
                continue;
            }
            if unsafe { CStr::from_ptr(sel_ptr) }.to_str().ok() != Some(target_sel) {
                continue;
            }
            let types_ptr = unsafe { *((entry + 8) as *const *const u8) };
            let imp = unsafe { *((entry + 16) as *const usize) };
            if !(0x10000..0x0000_7fff_ffff_ffff).contains(&imp) {
                continue;
            }
            let ret_ch = if (0x10000..0x0000_7fff_ffff_ffff).contains(&(types_ptr as usize)) {
                unsafe { *types_ptr }
            } else {
                b'@'
            };
            return Some((imp, ret_ch));
        }
    }
    None
}

pub(in crate::objc) fn lookup_imp_and_ret_type(self_obj: *mut c_void, target_sel: &str) -> Option<(usize, u8)> {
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
                if let Some(res) = lookup_method_with_ret_type_in_list(ro.base_methods, target_sel) {
                    return Some(res);
                }
            }
        }
        { let guard = DYNAMIC_METHODS.lock();
            { let map = &*guard;
                if let Some(&imp) = map.get(&(caddr, target_sel.to_string())) {
                    return Some((imp, b'@'));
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

pub(in crate::objc) fn kvc_value_for_key(self_obj: *mut c_void, key_obj: *mut c_void) -> *mut c_void {
    if self_obj.is_null() {
        return core::ptr::null_mut();
    }
    if let Some(v) = selection_proxy_value_for_key(self_obj as usize, key_obj) {
        return v;
    }
    if let Some(v) = values_proxy_value_for_key(self_obj as usize, key_obj) {
        return v;
    }
    if self_obj == (&raw const NSUSERDEFAULTS_SINGLETON) as *mut c_void {
        return cf::cf_preferences_copy_app_value(key_obj, core::ptr::null());
    }
    let tid = cf::cf_get_type_id(self_obj);
    if tid == cf::cf_dictionary_get_type_id() {
        return cf::cf_dictionary_get_value(self_obj, key_obj) as *mut c_void;
    }
    if tid == cf::cf_array_get_type_id() {
        let count = cf::cf_array_get_count(self_obj);
        let out = cf::cf_array_create_mutable(core::ptr::null(), count.max(0), core::ptr::null());
        for i in 0..count {
            let elem = cf::cf_array_get_value_at_index(self_obj, i) as *mut c_void;
            let val = kvc_value_for_key(elem, key_obj);
            if !val.is_null() {
                cf::cf_array_append_value(out, val);
            }
        }
        return out;
    }
    if tid == cf::cf_set_get_type_id() {
        let count = cf::cf_set_get_count(self_obj).max(0) as usize;
        let out = cf::cf_set_create_mutable(core::ptr::null(), count as isize, core::ptr::null());
        if count > 0 {
            let mut vals: Vec<*const c_void> = vec![core::ptr::null(); count];
            cf::cf_set_get_values(self_obj, vals.as_mut_ptr());
            for elem in vals {
                let val = kvc_value_for_key(elem as *mut c_void, key_obj);
                if !val.is_null() {
                    cf::cf_set_add_value(out, val);
                }
            }
        }
        return out;
    }
    let Some(key) = cf::read_cf_string(key_obj) else {
        return core::ptr::null_mut();
    };
    if key.is_empty() {
        return core::ptr::null_mut();
    }
    let mut candidates = vec![key.clone()];
    let mut chars = key.chars();
    if let Some(first) = chars.next() {
        candidates.push(format!("is{}{}", first.to_uppercase(), chars.as_str()));
    }
    for cand in candidates {
        let Ok(cs) = CString::new(cand.as_str()) else { continue };
        if let Some((imp, ret_ch)) = lookup_imp_and_ret_type(self_obj, &cand) {
            let gsel = sel_register_name(cs.as_ptr());
            match ret_ch {
                b'c' | b'B' => {
                    let f: extern "C" fn(*mut c_void, *const c_char) -> u8 =
                        unsafe { core::mem::transmute(imp) };
                    let b = f(self_obj, gsel) != 0;
                    return (if b { cf::K_CF_BOOLEAN_TRUE.0 } else { cf::K_CF_BOOLEAN_FALSE.0 }) as *mut c_void;
                }
                b's' | b'i' | b'l' | b'q' | b'S' | b'I' | b'L' | b'Q' => {
                    let f: extern "C" fn(*mut c_void, *const c_char) -> i64 =
                        unsafe { core::mem::transmute(imp) };
                    let v = f(self_obj, gsel);
                    return cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void);
                }
                b'f' => {
                    let f: extern "C" fn(*mut c_void, *const c_char) -> f32 =
                        unsafe { core::mem::transmute(imp) };
                    let v = f(self_obj, gsel) as f64;
                    return cf::cf_number_create(core::ptr::null(), 6, (&raw const v) as *const c_void);
                }
                b'd' => {
                    let f: extern "C" fn(*mut c_void, *const c_char) -> f64 =
                        unsafe { core::mem::transmute(imp) };
                    let v = f(self_obj, gsel);
                    return cf::cf_number_create(core::ptr::null(), 6, (&raw const v) as *const c_void);
                }
                b'v' => return core::ptr::null_mut(),
                _ => {
                    let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
                        unsafe { core::mem::transmute(imp) };
                    return f(self_obj, gsel);
                }
            }
        }
        if crate::objc::dispatch::has_builtin_selector(&cand) {
            let gsel = sel_register_name(cs.as_ptr());
            let raw = msg_send1(self_obj, gsel, core::ptr::null_mut());
            return match cand.as_str() {
                "isHidden"
                | "isEnabled"
                | "isEditable"
                | "canAdd"
                | "canRemove"
                | "canInsert"
                | "avoidsEmptySelection"
                | "selectsInsertedObjects"
                | "preservesSelection" => {
                    let b = (raw as usize & 0xff) != 0;
                    (if b {
                        cf::K_CF_BOOLEAN_TRUE.0
                    } else {
                        cf::K_CF_BOOLEAN_FALSE.0
                    }) as *mut c_void
                }
                "state"
                | "tag"
                | "selectedRow"
                | "selectionIndex"
                | "selectedSegment"
                | "indexOfSelectedItem" => {
                    let n = raw as isize as i64;
                    cf::cf_number_create(core::ptr::null(), 4, (&raw const n) as *const c_void)
                }
                _ => raw,
            };
        }
    }
    if !is_objc_class(self_obj) {
        let cls = unsafe { *(self_obj as *const *const c_void) };
        let raw_k = key.strip_prefix('_').unwrap_or(&key);
        let underscored = format!("_{raw_k}");
        if let Some(off) = find_ivar_offset(cls, &[raw_k, underscored.as_str()]) {
            if off >= core::mem::size_of::<usize>() && off < macho_instance_size(cls) {
                return unsafe { *((self_obj as usize + off) as *const *mut c_void) };
            }
        }
        if let Some(&stored) = KVC_EXTRA_PROPS
            .lock()
            .get(&(self_obj as usize, raw_k.to_string()))
        {
            return stored as *mut c_void;
        }
    }
    core::ptr::null_mut()
}

/// Attach methods from Mach-O `__objc_catlist` categories (for both startup and `dlopen` images)
/// into `DYNAMIC_METHODS` so categories on built-in or guest classes resolve via `objc_msgSend`.
pub fn register_objc_categories(cat_ptrs: &[usize]) {
    if cat_ptrs.is_empty() {
        return;
    }
    let mut guard = DYNAMIC_METHODS.lock();
    let map = &mut *guard;
    for &cat_addr in cat_ptrs {
        if !is_valid_ptr(cat_addr) {
            continue;
        }
        let cat = unsafe { &*(cat_addr as *const MachOCategory) };
        if !is_valid_ptr(cat.cls as usize) {
            continue;
        }
        if !cat.instance_methods.is_null() {
            for_each_method_in_list(cat.instance_methods, |sel_name, imp| {
                map.insert((cat.cls as usize, sel_name.to_string()), imp);
            });
        }
        if !cat.class_methods.is_null() {
            let meta_cls = unsafe { (*cat.cls).isa };
            if is_valid_ptr(meta_cls as usize) {
                for_each_method_in_list(cat.class_methods, |sel_name, imp| {
                    map.insert((meta_cls as usize, sel_name.to_string()), imp);
                });
            }
        }
    }
}

pub(in crate::objc) fn lookup_imp_from_class(start_cls: *const MachOObjcClass, target_sel: &str) -> usize {
    let mut cur = start_cls;
    for _ in 0..16 {
        let caddr = cur as usize;
        if !is_valid_ptr(caddr) {
            break;
        }
        { let guard = DYNAMIC_METHODS.lock();
            { let map = &*guard;
                if let Some(&imp) = map.get(&(caddr, target_sel.to_string())) {
                    return imp;
                }
            }
        }
        let mc = unsafe { &*cur };
        if mc.vtable as usize != OBJC_CLASS_MAGIC {
            let ro_addr = mc.data & !7usize;
            if is_valid_ptr(ro_addr) {
                let ro = unsafe { &*(ro_addr as *const MachOClassRo) };
                let imp = lookup_method_in_list(ro.base_methods, target_sel);
                if imp != 0 {
                    return imp;
                }
            }
        }
        if mc.superclass == cur {
            break;
        }
        cur = mc.superclass;
    }
    0
}


// ============================================================================
// Guest (Mach-O `__objc_classlist`) class registry
// ============================================================================

/// Name -> class pointer for every class compiled into a loaded guest image, plus the number of
/// dyld images already indexed (new `dlopen`ed images are indexed incrementally on lookup miss).
pub(in crate::objc) static GUEST_CLASS_INDEX: Mutex<(usize, Option<HashMap<String, usize>>)> = Mutex::new((0, None));

pub(in crate::objc) const MH_MAGIC_64_LE: u32 = 0xfeed_facf;
pub(in crate::objc) const LC_SEGMENT_64_CMD: u32 = 0x19;
/// `class_ro_t::ivars` (after flags/instanceStart/instanceSize/reserved/ivarLayout/name/baseMethods/baseProtocols).
pub(in crate::objc) const CLASS_RO_IVARS_OFFSET: usize = 48;

pub(in crate::objc) fn macho_class_name(cls: usize) -> Option<&'static str> {
    if !is_valid_ptr(cls) {
        return None;
    }
    let mc = unsafe { &*(cls as *const MachOObjcClass) };
    if mc.vtable as usize == OBJC_CLASS_MAGIC {
        let name = unsafe { (*(cls as *const ObjcClass)).name };
        return (!name.is_null())
            .then(|| unsafe { CStr::from_ptr(name) }.to_str().ok())
            .flatten();
    }
    let ro = mc.data & !7usize;
    if !is_valid_ptr(ro) {
        return None;
    }
    let name = unsafe { (*(ro as *const MachOClassRo)).name };
    if (name as usize) < 0x10000 || (name as usize) >= 0x0000_7fff_ffff_ffff {
        return None;
    }
    unsafe { CStr::from_ptr(name) }.to_str().ok()
}

/// Collect `(class name, class ptr)` from every `__objc_classlist` section of a mapped image.
pub(in crate::objc) fn scan_image_classlist(header: usize, slide: isize, out: &mut HashMap<String, usize>) {
    if !is_valid_ptr(header) || unsafe { *(header as *const u32) } != MH_MAGIC_64_LE {
        return;
    }
    let ncmds = unsafe { *((header + 16) as *const u32) } as usize;
    let sizeofcmds = unsafe { *((header + 20) as *const u32) } as usize;
    let mut cmd = header + 32;
    let cmds_end = cmd + sizeofcmds;
    for _ in 0..ncmds.min(4096) {
        if cmd + 8 > cmds_end {
            break;
        }
        let (lc, lc_size) = unsafe { (*(cmd as *const u32), *((cmd + 4) as *const u32) as usize) };
        if lc_size < 8 {
            break;
        }
        if lc == LC_SEGMENT_64_CMD && lc_size >= 72 {
            let nsects = unsafe { *((cmd + 64) as *const u32) } as usize;
            for i in 0..nsects.min((lc_size - 72) / 80) {
                let sect = cmd + 72 + i * 80;
                let sectname = unsafe { core::slice::from_raw_parts(sect as *const u8, 16) };
                if !sectname.starts_with(b"__objc_classlist") {
                    continue;
                }
                let addr = unsafe { *((sect + 32) as *const u64) } as isize;
                let size = unsafe { *((sect + 40) as *const u64) } as usize;
                let base = addr.wrapping_add(slide) as usize;
                if !is_valid_ptr(base) {
                    continue;
                }
                for j in 0..size / 8 {
                    let cls = unsafe { core::ptr::read_unaligned((base + j * 8) as *const usize) };
                    if let Some(name) = macho_class_name(cls) {
                        out.entry(name.to_string()).or_insert(cls);
                    }
                }
            }
        }
        cmd += lc_size;
    }
}

/// Scan any newly loaded dyld images into `GUEST_CLASS_INDEX` without holding the index lock
/// across `rt_dyld_*` calls.
fn refresh_guest_class_index() {
    let count = darwin_dyld::runtime::rt_dyld_image_count() as usize;
    let start = GUEST_CLASS_INDEX.lock().unwrap().0;
    if count <= start {
        return;
    }
    // Query dyld before taking our own lock (dyld locks its runtime per call).
    let images: Vec<(usize, isize)> = (start..count)
        .map(|i| {
            (
                darwin_dyld::runtime::rt_dyld_get_image_header(i as u32) as usize,
                darwin_dyld::runtime::rt_dyld_get_image_vmaddr_slide(i as u32),
            )
        })
        .collect();
    let mut found = HashMap::new();
    for (hdr, slide) in images {
        scan_image_classlist(hdr, slide, &mut found);
    }
    let mut guard = GUEST_CLASS_INDEX.lock().unwrap();
    guard.0 = guard.0.max(count);
    let map = guard.1.get_or_insert_with(HashMap::new);
    for (k, v) in found {
        map.entry(k).or_insert(v);
    }
}

/// Resolve a class defined by a loaded guest image (main executable, bundled frameworks, plugins).
/// Main executables rarely export `_OBJC_CLASS_$_*`, so `objc_getClass("AppDelegate")`,
/// `NSClassFromString(...)` and `NSPrincipalClass` lookups go through `__objc_classlist` instead.
pub(crate) fn lookup_guest_class(name: &str) -> *const c_void {
    if name.is_empty() {
        return core::ptr::null();
    }
    {
        let guard = GUEST_CLASS_INDEX.lock().unwrap();
        if let Some(&p) = guard.1.as_ref().and_then(|m| m.get(name)) {
            return p as *const c_void;
        }
    }
    refresh_guest_class_index();
    let guard = GUEST_CLASS_INDEX.lock().unwrap();
    guard
        .1
        .as_ref()
        .and_then(|m| m.get(name))
        .map(|&p| p as *const c_void)
        .unwrap_or(core::ptr::null())
}

/// Return all unique non-null Objective-C class pointers from loaded guest images and
/// dynamically registered runtime classes (`objc_registerClassPair`).
pub(crate) fn all_registered_classes() -> Vec<*const c_void> {
    refresh_guest_class_index();
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    if let Some(map) = GUEST_CLASS_INDEX.lock().unwrap().1.as_ref() {
        for &p in map.values() {
            if p != 0 && seen.insert(p) {
                out.push(p as *const c_void);
            }
        }
    }
    for &p in CLASSES.lock().values() {
        if p != 0 && seen.insert(p) {
            out.push(p as *const c_void);
        }
    }
    out
}

/// True when `cls` is a class object that is (or inherits from) `ancestor`.
pub(in crate::objc) fn class_inherits_from(cls: *const c_void, ancestor: *const c_void) -> bool {
    let mut cur = cls as *const MachOObjcClass;
    for _ in 0..64 {
        if !is_valid_ptr(cur as usize) {
            return false;
        }
        if cur as *const c_void == ancestor {
            return true;
        }
        let next = unsafe { (*cur).superclass };
        if next == cur {
            return false;
        }
        cur = next;
    }
    false
}

/// Byte offset of the first ivar named one of `names`, searching guest classes from `cls` upward.
pub(in crate::objc) fn find_ivar_offset(cls: *const c_void, names: &[&str]) -> Option<usize> {
    let mut cur = cls as *const MachOObjcClass;
    for _ in 0..64 {
        if !is_valid_ptr(cur as usize) {
            return None;
        }
        let mc = unsafe { &*cur };
        if mc.vtable as usize != OBJC_CLASS_MAGIC {
            let ro = mc.data & !7usize;
            if is_valid_ptr(ro) {
                let ivars = unsafe { *((ro + CLASS_RO_IVARS_OFFSET) as *const usize) };
                if is_valid_ptr(ivars) {
                    let entsize = (unsafe { *(ivars as *const u32) } & 0xffff) as usize;
                    let count = unsafe { *((ivars + 4) as *const u32) } as usize;
                    if entsize >= 32 && count <= 65536 {
                        for i in 0..count {
                            let ent = ivars + 8 + i * entsize;
                            let off_ptr = unsafe { *(ent as *const usize) };
                            let name_ptr = unsafe { *((ent + 8) as *const usize) };
                            if !(0x10000..0x0000_7fff_ffff_ffff).contains(&name_ptr)
                                || !(0x10000..0x0000_7fff_ffff_ffff).contains(&off_ptr)
                            {
                                continue;
                            }
                            let ivar_name = unsafe { CStr::from_ptr(name_ptr as *const c_char) };
                            if names.iter().any(|n| ivar_name.to_bytes() == n.as_bytes()) {
                                return Some(unsafe { *(off_ptr as *const u32) } as usize);
                            }
                        }
                    }
                }
            }
        }
        if mc.superclass == cur {
            return None;
        }
        cur = mc.superclass;
    }
    None
}
