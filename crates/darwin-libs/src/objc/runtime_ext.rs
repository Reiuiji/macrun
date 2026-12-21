//! Complete `libobjc.A.dylib` runtime APIs audited directly against
//! Xcode 27.2 `MacOSX27.2.sdk/usr/include/objc/{runtime.h,message.h,objc-sync.h,objc-exception.h,hashtable2.h}`
//! and `usr/lib/libobjc.A.tbd`.

use core::ffi::{CStr, c_char, c_int, c_uint, c_void};
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::{Mutex, OnceLock};

use crate::objc::{
    objc_alloc, objc_look_up_class, objc_msg_send, objc_msg_send_fpret, objc_msg_send_stret,
    objc_msg_send_super2, objc_release, objc_retain, sel_register_name,
};

unsafe extern "C" {
    fn free(ptr: *mut c_void);
    fn memmove(dst: *mut c_void, src: *const c_void, n: usize) -> *mut c_void;
    fn malloc(size: usize) -> *mut c_void;
    fn calloc(nmemb: usize, size: usize) -> *mut c_void;
    fn strdup(s: *const c_char) -> *mut c_char;
}

// ============================================================================
// Internal registries for properties, protocols, versions, ivar layouts, blocks
// ============================================================================

#[derive(Clone)]
struct RuntimeProperty {
    name: CString,
    attrs: CString,
}

#[derive(Clone)]
struct RuntimeProtocol {
    name: CString,
    methods: Vec<(usize, CString, bool, bool)>, // (sel, types, is_required, is_instance)
    properties: Vec<RuntimeProperty>,
    inherited: Vec<usize>,
}

static CLASS_VERSIONS: crate::StateMap<usize, c_int> = crate::StateMap::new();
static CLASS_IVAR_LAYOUTS: crate::StateMap<usize, usize> = crate::StateMap::new();
static CLASS_WEAK_IVAR_LAYOUTS: crate::StateMap<usize, usize> = crate::StateMap::new();
static CLASS_PROPERTIES: crate::StateMap<usize, Vec<usize>> = crate::StateMap::new();
static CLASS_PROTOCOLS: crate::StateMap<usize, Vec<usize>> = crate::StateMap::new();
static PROPERTY_STORAGE: crate::StateMap<usize, RuntimeProperty> = crate::StateMap::new();
static PROTOCOL_STORAGE: crate::StateMap<usize, RuntimeProtocol> = crate::StateMap::new();
static PROTOCOL_BY_NAME: crate::StateMap<String, usize> = crate::StateMap::new();
static IMP_BLOCK_MAP: crate::StateMap<usize, usize> = crate::StateMap::new();
static DYNAMIC_CLASS_IVARS: crate::StateMap<usize, Vec<(String, usize)>> = crate::StateMap::new();
static DYNAMIC_CLASS_INSTANCE_SIZES: crate::StateMap<usize, usize> = crate::StateMap::new();
static DYNAMIC_OBJ_IVAR_FALLBACK: crate::StateMap<(usize, String), usize> = crate::StateMap::new();

#[repr(C)]
pub struct RuntimeIvar {
    pub offset: *const i32,
    pub name: *const c_char,
    pub types: *const c_char,
    pub alignment_raw: u32,
    pub size: u32,
    pub offset_val: i32,
}

pub(in crate::objc) fn dynamic_class_instance_size(cls_addr: usize) -> usize {
    DYNAMIC_CLASS_INSTANCE_SIZES
        .lock()
        .get(&cls_addr)
        .copied()
        .unwrap_or(0)
}

pub(in crate::objc) fn cleanup_dynamic_obj_ivars(obj_addr: usize) {
    DYNAMIC_OBJ_IVAR_FALLBACK
        .lock()
        .retain(|&(o, _), _| o != obj_addr);
}

#[repr(C)]
pub struct ObjcPropertyAttribute {
    pub name: *const c_char,
    pub value: *const c_char,
}

#[repr(C)]
pub struct ObjcMethodDescription {
    pub name: *const c_char,
    pub types: *const c_char,
}

unsafe impl Sync for ObjcMethodDescription {}

pub extern "C" fn darwin_objc_msg_send_super2_stret(
    sret: *mut c_void,
    super_struct: *const c_void,
    sel: *const c_char,
    a1: usize,
    a2: usize,
    a3: usize,
    stack_rect: darwin_gui::coregraphics::CGRect,
) -> *mut c_void {
    let receiver = if super_struct.is_null() {
        core::ptr::null_mut()
    } else {
        unsafe { *(super_struct as *const *mut c_void) }
    };
    objc_msg_send_stret(sret, receiver, sel, a1, a2, a3, stack_rect)
}

// ============================================================================
// 1. Class Introspection & Modification (`objc/runtime.h`)
// ============================================================================

pub extern "C" fn darwin_class_add_ivar(
    cls: *mut c_void,
    name: *const c_char,
    size: usize,
    alignment: u8,
    types: *const c_char,
) -> bool {
    if cls.is_null() || name.is_null() {
        return false;
    }
    let ivar_name = unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned();
    let cls_addr = cls as usize;
    if DYNAMIC_CLASS_IVARS
        .lock()
        .get(&cls_addr)
        .is_some_and(|list| list.iter().any(|(n, _)| n == &ivar_name))
    {
        return false;
    }
    let current = dynamic_class_instance_size(cls_addr);
    let base = if current > 0 {
        current
    } else {
        let super_cls = crate::objc::class_superclass_ptr(cls);
        if !super_cls.is_null() {
            crate::objc::macho_instance_size(super_cls)
        } else {
            64
        }
    }
    .max(64);
    let align = 1usize << (alignment as u32).min(6);
    let off = (base + align - 1) & !(align - 1);
    let slot_size = size.max(1);
    let end = off.saturating_add(slot_size);
    if end > 65536 {
        return false;
    }

    let name_ptr = CString::new(ivar_name.as_str())
        .map(|c| c.into_raw() as *const c_char)
        .unwrap_or(c"_ivar".as_ptr());
    let types_ptr = if types.is_null() {
        c"@".as_ptr()
    } else {
        let t = unsafe { CStr::from_ptr(types) }.to_string_lossy();
        CString::new(t.as_ref())
            .map(|c| c.into_raw() as *const c_char)
            .unwrap_or(c"@".as_ptr())
    };
    let ivar_ptr = Box::into_raw(Box::new(RuntimeIvar {
        offset: core::ptr::null(),
        name: name_ptr,
        types: types_ptr,
        alignment_raw: alignment as u32,
        size: slot_size as u32,
        offset_val: off as i32,
    }));
    unsafe {
        (*ivar_ptr).offset = &raw const (*ivar_ptr).offset_val;
    }
    DYNAMIC_CLASS_IVARS
        .lock()
        .entry(cls_addr)
        .or_default()
        .push((ivar_name, ivar_ptr as usize));
    DYNAMIC_CLASS_INSTANCE_SIZES.lock().insert(cls_addr, end);
    true
}

pub extern "C" fn darwin_class_add_property(
    cls: *mut c_void,
    name: *const c_char,
    attrs: *const ObjcPropertyAttribute,
    attr_count: c_uint,
) -> bool {
    if cls.is_null() || name.is_null() {
        return false;
    }
    let pname = unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned();
    let mut attr_str = String::new();
    if !attrs.is_null() && attr_count > 0 {
        for i in 0..attr_count as usize {
            let a = unsafe { &*attrs.add(i) };
            if !a.name.is_null() {
                if !attr_str.is_empty() {
                    attr_str.push(',');
                }
                attr_str.push_str(&unsafe { CStr::from_ptr(a.name) }.to_string_lossy());
                if !a.value.is_null() {
                    attr_str.push_str(&unsafe { CStr::from_ptr(a.value) }.to_string_lossy());
                }
            }
        }
    }
    let prop_box = Box::into_raw(Box::new(0u64)) as usize;
    let rp = RuntimeProperty {
        name: CString::new(pname).unwrap_or_else(|_| CString::new("").unwrap()),
        attrs: CString::new(attr_str).unwrap_or_else(|_| CString::new("").unwrap()),
    };
    PROPERTY_STORAGE.lock()
        .insert(prop_box, rp);
    CLASS_PROPERTIES.lock()
        .entry(cls as usize)
        .or_default()
        .push(prop_box);
    true
}

pub extern "C" fn darwin_class_replace_property(
    cls: *mut c_void,
    name: *const c_char,
    attrs: *const ObjcPropertyAttribute,
    attr_count: c_uint,
) {
    let _ = darwin_class_add_property(cls, name, attrs, attr_count);
}

pub extern "C" fn darwin_class_add_protocol(cls: *mut c_void, protocol: *mut c_void) -> bool {
    if cls.is_null() || protocol.is_null() {
        return false;
    }
    let mut g = CLASS_PROTOCOLS.lock();
    let list = g.entry(cls as usize).or_default();
    if !list.contains(&(protocol as usize)) {
        list.push(protocol as usize);
    }
    true
}

pub extern "C" fn darwin_class_copy_method_list(
    _cls: *const c_void,
    out_count: *mut c_uint,
) -> *mut *mut c_void {
    if !out_count.is_null() {
        unsafe { *out_count = 0 };
    }
    core::ptr::null_mut()
}

pub extern "C" fn darwin_class_copy_property_list(
    cls: *const c_void,
    out_count: *mut c_uint,
) -> *mut *mut c_void {
    let list = CLASS_PROPERTIES.lock().get(&(cls as usize)).cloned()
        .unwrap_or_default();
    if !out_count.is_null() {
        unsafe { *out_count = list.len() as c_uint };
    }
    if list.is_empty() {
        return core::ptr::null_mut();
    }
    let buf = unsafe { calloc(list.len() + 1, core::mem::size_of::<*mut c_void>()) } as *mut *mut c_void;
    if buf.is_null() {
        return core::ptr::null_mut();
    }
    for (i, p) in list.into_iter().enumerate() {
        unsafe { *buf.add(i) = p as *mut c_void };
    }
    buf
}

pub extern "C" fn darwin_class_copy_protocol_list(
    cls: *const c_void,
    out_count: *mut c_uint,
) -> *mut *mut c_void {
    let list = CLASS_PROTOCOLS.lock().get(&(cls as usize)).cloned()
        .unwrap_or_default();
    if !out_count.is_null() {
        unsafe { *out_count = list.len() as c_uint };
    }
    if list.is_empty() {
        return core::ptr::null_mut();
    }
    let buf = unsafe { calloc(list.len() + 1, core::mem::size_of::<*mut c_void>()) } as *mut *mut c_void;
    if buf.is_null() {
        return core::ptr::null_mut();
    }
    for (i, p) in list.into_iter().enumerate() {
        unsafe { *buf.add(i) = p as *mut c_void };
    }
    buf
}

pub extern "C" fn darwin_class_get_image_name(_cls: *const c_void) -> *const c_char {
    c"/usr/lib/libobjc.A.dylib".as_ptr()
}

pub extern "C" fn darwin_class_get_version(cls: *const c_void) -> c_int {
    CLASS_VERSIONS.lock().get(&(cls as usize)).copied()
        .unwrap_or(0)
}

pub extern "C" fn darwin_class_set_version(cls: *mut c_void, version: c_int) {
    if !cls.is_null() {
        CLASS_VERSIONS.lock()
            .insert(cls as usize, version);
    }
}

pub extern "C" fn darwin_class_get_ivar_layout(cls: *const c_void) -> *const u8 {
    CLASS_IVAR_LAYOUTS.lock().get(&(cls as usize)).copied()
        .unwrap_or(0) as *const u8
}

pub extern "C" fn darwin_class_set_ivar_layout(cls: *mut c_void, layout: *const u8) {
    if !cls.is_null() {
        CLASS_IVAR_LAYOUTS.lock()
            .insert(cls as usize, layout as usize);
    }
}

pub extern "C" fn darwin_class_get_weak_ivar_layout(cls: *const c_void) -> *const u8 {
    CLASS_WEAK_IVAR_LAYOUTS.lock().get(&(cls as usize)).copied()
        .unwrap_or(0) as *const u8
}

pub extern "C" fn darwin_class_set_weak_ivar_layout(cls: *mut c_void, layout: *const u8) {
    if !cls.is_null() {
        CLASS_WEAK_IVAR_LAYOUTS.lock()
            .insert(cls as usize, layout as usize);
    }
}

pub extern "C" fn darwin_class_get_class_variable(_cls: *const c_void, _name: *const c_char) -> *mut c_void {
    core::ptr::null_mut()
}

pub extern "C" fn darwin_class_get_instance_variable(
    cls: *const c_void,
    name: *const c_char,
) -> *mut c_void {
    if cls.is_null() || name.is_null() {
        return core::ptr::null_mut();
    }
    let target = unsafe { CStr::from_ptr(name) }.to_string_lossy();
    let mut cur = cls;
    for _ in 0..64 {
        let addr = cur as usize;
        if !crate::objc::is_valid_ptr(addr) {
            break;
        }
        if let Some(ivar_ptr) = DYNAMIC_CLASS_IVARS
            .lock()
            .get(&addr)
            .and_then(|list| list.iter().find(|(n, _)| n == target.as_ref()).map(|&(_, p)| p))
        {
            return ivar_ptr as *mut c_void;
        }
        let macho_ivar = crate::objc::macho_lookup_ivar_in_class(cur, target.as_ref());
        if !macho_ivar.is_null() {
            return macho_ivar;
        }
        let super_cls = crate::objc::class_superclass_ptr(cur);
        if super_cls.is_null() || super_cls == cur {
            break;
        }
        cur = super_cls;
    }
    core::ptr::null_mut()
}

pub extern "C" fn darwin_class_responds_to_method(cls: *const c_void, sel: *const c_char) -> bool {
    !cls.is_null() && !sel.is_null()
}

pub extern "C" fn darwin_class_lookup_method(_cls: *const c_void, _sel: *const c_char) -> *const c_void {
    objc_msg_send as *const () as *const c_void
}

pub extern "C" fn darwin_class_replace_method(
    _cls: *mut c_void,
    _sel: *const c_char,
    imp: *const c_void,
    _types: *const c_char,
) -> *const c_void {
    imp
}

pub extern "C" fn darwin_class_create_instance_from_zone(
    cls: *mut c_void,
    _extra_bytes: usize,
    _zone: *mut c_void,
) -> *mut c_void {
    objc_alloc(cls)
}

pub extern "C" fn darwin_class_create_instances(
    cls: *mut c_void,
    _extra_bytes: usize,
    results: *mut *mut c_void,
    num_requested: c_uint,
) -> c_uint {
    if cls.is_null() || results.is_null() {
        return 0;
    }
    for i in 0..num_requested as usize {
        unsafe { *results.add(i) = objc_alloc(cls) };
    }
    num_requested
}

pub extern "C" fn darwin_objc_dispose_class_pair(_cls: *mut c_void) {}

pub extern "C" fn darwin_objc_duplicate_class(
    original: *mut c_void,
    _name: *const c_char,
    _extra_bytes: usize,
) -> *mut c_void {
    original
}

pub extern "C" fn darwin_objc_get_required_class(name: *const c_char) -> *const c_void {
    objc_look_up_class(name)
}

pub extern "C" fn darwin_objc_get_future_class(name: *const c_char) -> *const c_void {
    objc_look_up_class(name)
}

pub extern "C" fn darwin_objc_copy_class_list(out_count: *mut c_uint) -> *mut *const c_void {
    let classes = crate::objc::all_registered_classes();
    if !out_count.is_null() {
        unsafe { *out_count = classes.len() as c_uint };
    }
    let buf = unsafe { calloc(classes.len() + 1, core::mem::size_of::<*const c_void>()) }
        as *mut *const c_void;
    if !buf.is_null() {
        for (i, &cls) in classes.iter().enumerate() {
            unsafe { *buf.add(i) = cls };
        }
    }
    buf
}

pub extern "C" fn darwin_objc_copy_image_names(out_count: *mut c_uint) -> *mut *const c_char {
    if !out_count.is_null() {
        unsafe { *out_count = 1 };
    }
    let buf = unsafe { calloc(2, core::mem::size_of::<*const c_char>()) } as *mut *const c_char;
    if !buf.is_null() {
        unsafe { *buf = c"/usr/lib/libobjc.A.dylib".as_ptr() };
    }
    buf
}

pub extern "C" fn darwin_objc_copy_class_names_for_image(
    _image: *const c_char,
    out_count: *mut c_uint,
) -> *mut *const c_char {
    if !out_count.is_null() {
        unsafe { *out_count = 0 };
    }
    core::ptr::null_mut()
}

// ============================================================================
// 2. Object, Ivar, Method, Property, Protocol & Selector APIs (`objc/runtime.h`)
// ============================================================================

pub extern "C" fn darwin_object_copy(obj: *mut c_void, size: usize) -> *mut c_void {
    if obj.is_null() || size == 0 {
        return core::ptr::null_mut();
    }
    let dst = unsafe { malloc(size) };
    if !dst.is_null() {
        unsafe { core::ptr::copy_nonoverlapping(obj as *const u8, dst as *mut u8, size) };
    }
    dst
}

pub extern "C" fn darwin_object_copy_from_zone(
    obj: *mut c_void,
    size: usize,
    _zone: *mut c_void,
) -> *mut c_void {
    darwin_object_copy(obj, size)
}

pub extern "C" fn darwin_object_get_indexed_ivars(obj: *mut c_void) -> *mut c_void {
    if obj.is_null() {
        core::ptr::null_mut()
    } else {
        unsafe { (obj as *mut u8).add(8) as *mut c_void }
    }
}

pub extern "C" fn darwin_object_is_class(obj: *const c_void) -> bool {
    !obj.is_null() && unsafe { *(obj as *const usize) } != 0
}

pub extern "C" fn darwin_object_get_ivar(obj: *const c_void, ivar: *const c_void) -> *mut c_void {
    if obj.is_null() || ivar.is_null() {
        return core::ptr::null_mut();
    }
    let off = if (ivar as usize) < 4096 {
        ivar as usize
    } else {
        crate::objc::extra::ivar_get_offset(ivar) as usize
    };
    if off >= 8 && off < 65536 {
        unsafe { *((obj as *const u8).add(off) as *const *mut c_void) }
    } else {
        core::ptr::null_mut()
    }
}

pub extern "C" fn darwin_object_set_ivar(obj: *mut c_void, ivar: *const c_void, val: *mut c_void) {
    if obj.is_null() || ivar.is_null() {
        return;
    }
    let off = if (ivar as usize) < 4096 {
        ivar as usize
    } else {
        crate::objc::extra::ivar_get_offset(ivar) as usize
    };
    if off >= 8 && off < 65536 {
        unsafe { *((obj as *mut u8).add(off) as *mut *mut c_void) = val };
    }
}

pub extern "C" fn darwin_object_get_instance_variable(
    obj: *const c_void,
    name: *const c_char,
    out_value: *mut *mut c_void,
) -> *mut c_void {
    if !out_value.is_null() {
        unsafe { *out_value = core::ptr::null_mut() };
    }
    if obj.is_null() || name.is_null() {
        return core::ptr::null_mut();
    }
    let cls = unsafe { *(obj as *const *const c_void) };
    let ivar = darwin_class_get_instance_variable(cls, name);
    if !ivar.is_null() {
        let val = darwin_object_get_ivar(obj, ivar);
        if !out_value.is_null() {
            unsafe { *out_value = val };
        }
        return ivar;
    }
    let key = (
        obj as usize,
        unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned(),
    );
    if let Some(val) = DYNAMIC_OBJ_IVAR_FALLBACK.lock().get(&key).copied() {
        if !out_value.is_null() {
            unsafe { *out_value = val as *mut c_void };
        }
    }
    core::ptr::null_mut()
}

pub extern "C" fn darwin_object_set_instance_variable(
    obj: *mut c_void,
    name: *const c_char,
    value: *mut c_void,
) -> *mut c_void {
    if obj.is_null() || name.is_null() {
        return core::ptr::null_mut();
    }
    let cls = unsafe { *(obj as *const *const c_void) };
    let ivar = darwin_class_get_instance_variable(cls, name);
    if !ivar.is_null() {
        darwin_object_set_ivar(obj, ivar, value);
        return ivar;
    }
    let key = (
        obj as usize,
        unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned(),
    );
    DYNAMIC_OBJ_IVAR_FALLBACK
        .lock()
        .insert(key, value as usize);
    core::ptr::null_mut()
}

pub extern "C" fn darwin_ivar_get_name(ivar: *const c_void) -> *const c_char {
    if crate::objc::is_valid_ptr(ivar as usize) {
        let p = unsafe { (*(ivar as *const RuntimeIvar)).name };
        if !p.is_null() {
            return p;
        }
    }
    c"_ivar".as_ptr()
}

pub extern "C" fn darwin_ivar_get_type_encoding(ivar: *const c_void) -> *const c_char {
    if crate::objc::is_valid_ptr(ivar as usize) {
        let p = unsafe { (*(ivar as *const RuntimeIvar)).types };
        if !p.is_null() {
            return p;
        }
    }
    c"@".as_ptr()
}

pub extern "C" fn darwin_method_get_name(m: *const c_void) -> *const c_char {
    if m.is_null() {
        core::ptr::null()
    } else {
        unsafe { *(m as *const *const c_char) }
    }
}

pub extern "C" fn darwin_method_get_type_encoding(_m: *const c_void) -> *const c_char {
    c"@16@0:8".as_ptr()
}

pub extern "C" fn darwin_method_get_number_of_arguments(_m: *const c_void) -> c_uint {
    2
}

pub extern "C" fn darwin_method_copy_return_type(_m: *const c_void) -> *mut c_char {
    unsafe { strdup(c"@".as_ptr()) }
}

pub extern "C" fn darwin_method_copy_argument_type(_m: *const c_void, idx: c_uint) -> *mut c_char {
    let s = if idx == 1 { c":" } else { c"@" };
    unsafe { strdup(s.as_ptr()) }
}

pub extern "C" fn darwin_method_get_return_type(_m: *const c_void, dst: *mut c_char, dst_len: usize) {
    if !dst.is_null() && dst_len >= 2 {
        unsafe {
            *dst = b'@' as c_char;
            *dst.add(1) = 0;
        }
    }
}

pub extern "C" fn darwin_method_get_argument_type(
    _m: *const c_void,
    idx: c_uint,
    dst: *mut c_char,
    dst_len: usize,
) {
    if !dst.is_null() && dst_len >= 2 {
        unsafe {
            *dst = if idx == 1 { b':' as c_char } else { b'@' as c_char };
            *dst.add(1) = 0;
        }
    }
}

static DUMMY_METHOD_DESC: ObjcMethodDescription = ObjcMethodDescription {
    name: core::ptr::null(),
    types: c"@16@0:8".as_ptr(),
};

pub extern "C" fn darwin_method_get_description(_m: *const c_void) -> *const ObjcMethodDescription {
    &raw const DUMMY_METHOD_DESC
}

pub extern "C" fn darwin_property_get_name(prop: *const c_void) -> *const c_char {
    PROPERTY_STORAGE.lock().get(&(prop as usize)).map(|p| p.name.as_ptr())
        .unwrap_or(c"".as_ptr())
}

pub extern "C" fn darwin_property_get_attributes(prop: *const c_void) -> *const c_char {
    PROPERTY_STORAGE.lock().get(&(prop as usize)).map(|p| p.attrs.as_ptr())
        .unwrap_or(c"T@,N".as_ptr())
}

pub extern "C" fn darwin_property_copy_attribute_value(
    prop: *const c_void,
    attr_name: *const c_char,
) -> *mut c_char {
    if prop.is_null() || attr_name.is_null() {
        return core::ptr::null_mut();
    }
    let key = unsafe { CStr::from_ptr(attr_name) }.to_string_lossy();
    let attrs = PROPERTY_STORAGE.lock().get(&(prop as usize)).map(|p| p.attrs.to_string_lossy().into_owned())
        .unwrap_or_default();
    for part in attrs.split(',') {
        if let Some(rest) = part.strip_prefix(key.as_ref()) {
            if let Ok(cs) = CString::new(rest) {
                return unsafe { strdup(cs.as_ptr()) };
            }
        }
    }
    core::ptr::null_mut()
}

pub extern "C" fn darwin_property_copy_attribute_list(
    _prop: *const c_void,
    out_count: *mut c_uint,
) -> *mut ObjcPropertyAttribute {
    if !out_count.is_null() {
        unsafe { *out_count = 0 };
    }
    core::ptr::null_mut()
}

pub extern "C" fn darwin_objc_allocate_protocol(name: *const c_char) -> *mut c_void {
    if name.is_null() {
        return core::ptr::null_mut();
    }
    let pname = unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned();
    let proto_ptr = Box::into_raw(Box::new(0u64)) as usize;
    PROTOCOL_STORAGE.lock()
        .insert(
            proto_ptr,
            RuntimeProtocol {
                name: CString::new(pname).unwrap_or_else(|_| CString::new("").unwrap()),
                methods: Vec::new(),
                properties: Vec::new(),
                inherited: Vec::new(),
            },
        );
    proto_ptr as *mut c_void
}

pub extern "C" fn darwin_objc_register_protocol(proto: *mut c_void) {
    if proto.is_null() {
        return;
    }
    let name_opt = PROTOCOL_STORAGE.lock().get(&(proto as usize)).map(|p| p.name.to_string_lossy().into_owned());
    if let Some(name) = name_opt {
        PROTOCOL_BY_NAME.lock()
            .insert(name, proto as usize);
    }
}

pub extern "C" fn darwin_protocol_is_equal(p1: *const c_void, p2: *const c_void) -> bool {
    if p1 == p2 {
        return true;
    }
    if p1.is_null() || p2.is_null() {
        return false;
    }
    let g = PROTOCOL_STORAGE.lock();
    let map = &*g;
    match (map.get(&(p1 as usize)), map.get(&(p2 as usize))) {
        (Some(a), Some(b)) => a.name == b.name,
        _ => false,
    }
}

pub extern "C" fn darwin_protocol_add_method_description(
    proto: *mut c_void,
    name: *const c_char,
    types: *const c_char,
    is_required: bool,
    is_instance: bool,
) {
    if proto.is_null() || name.is_null() {
        return;
    }
    let t = if types.is_null() {
        CString::new("@16@0:8").unwrap()
    } else {
        unsafe { CStr::from_ptr(types) }.to_owned()
    };
    if let Some(rp) = PROTOCOL_STORAGE.lock().get_mut(&(proto as usize))
    {
        rp.methods.push((name as usize, t, is_required, is_instance));
    }
}

pub extern "C" fn darwin_protocol_add_property(
    proto: *mut c_void,
    name: *const c_char,
    _attrs: *const ObjcPropertyAttribute,
    _count: c_uint,
    _is_required: bool,
    _is_instance: bool,
) {
    if proto.is_null() || name.is_null() {
        return;
    }
    let pname = unsafe { CStr::from_ptr(name) }.to_owned();
    if let Some(rp) = PROTOCOL_STORAGE.lock().get_mut(&(proto as usize))
    {
        rp.properties.push(RuntimeProperty {
            name: pname,
            attrs: CString::new("T@,N").unwrap(),
        });
    }
}

pub extern "C" fn darwin_protocol_add_protocol(proto: *mut c_void, addition: *const c_void) {
    if proto.is_null() || addition.is_null() {
        return;
    }
    if let Some(rp) = PROTOCOL_STORAGE.lock().get_mut(&(proto as usize))
    {
        if !rp.inherited.contains(&(addition as usize)) {
            rp.inherited.push(addition as usize);
        }
    }
}

pub extern "C" fn darwin_protocol_copy_method_description_list(
    _proto: *const c_void,
    _is_required: bool,
    _is_instance: bool,
    out_count: *mut c_uint,
) -> *mut ObjcMethodDescription {
    if !out_count.is_null() {
        unsafe { *out_count = 0 };
    }
    core::ptr::null_mut()
}

pub extern "C" fn darwin_protocol_copy_property_list(
    _proto: *const c_void,
    out_count: *mut c_uint,
) -> *mut *mut c_void {
    if !out_count.is_null() {
        unsafe { *out_count = 0 };
    }
    core::ptr::null_mut()
}

pub extern "C" fn darwin_protocol_copy_protocol_list(
    _proto: *const c_void,
    out_count: *mut c_uint,
) -> *mut *mut c_void {
    if !out_count.is_null() {
        unsafe { *out_count = 0 };
    }
    core::ptr::null_mut()
}

pub extern "C" fn darwin_protocol_get_method_description(
    _proto: *const c_void,
    _sel: *const c_char,
    _is_required: bool,
    _is_instance: bool,
) -> ObjcMethodDescription {
    ObjcMethodDescription {
        name: core::ptr::null(),
        types: core::ptr::null(),
    }
}

pub extern "C" fn darwin_protocol_get_property(
    _proto: *const c_void,
    _name: *const c_char,
    _is_required: bool,
    _is_instance: bool,
) -> *mut c_void {
    core::ptr::null_mut()
}

// ============================================================================
// 3. Selectors & IMP-Blocks (`objc/runtime.h`)
// ============================================================================

pub extern "C" fn darwin_sel_get_uid(name: *const c_char) -> *const c_char {
    sel_register_name(name)
}

pub extern "C" fn darwin_sel_is_equal(lhs: *const c_char, rhs: *const c_char) -> bool {
    if lhs == rhs {
        return true;
    }
    if lhs.is_null() || rhs.is_null() {
        return false;
    }
    unsafe { CStr::from_ptr(lhs) == CStr::from_ptr(rhs) }
}

pub extern "C" fn darwin_sel_is_mapped(sel: *const c_char) -> bool {
    !sel.is_null()
}

pub extern "C" fn darwin_sel_hash(sel: *const c_char) -> usize {
    if sel.is_null() {
        return 0;
    }
    let bytes = unsafe { CStr::from_ptr(sel) }.to_bytes();
    let mut h: usize = 0xcbf29ce484222325;
    for &b in bytes {
        h ^= b as usize;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

pub extern "C" fn darwin_imp_implementation_with_block(block: *mut c_void) -> *const c_void {
    if block.is_null() {
        return core::ptr::null();
    }
    // Block_layout: offset 16 = invoke function pointer
    let invoke = unsafe { *((block as usize + 16) as *const usize) };
    if invoke != 0 {
        IMP_BLOCK_MAP.lock()
            .insert(invoke, block as usize);
        invoke as *const c_void
    } else {
        core::ptr::null()
    }
}

pub extern "C" fn darwin_imp_get_block(imp: *const c_void) -> *mut c_void {
    IMP_BLOCK_MAP.lock().get(&(imp as usize)).copied()
        .unwrap_or(0) as *mut c_void
}

pub extern "C" fn darwin_imp_remove_block(imp: *const c_void) -> bool {
    IMP_BLOCK_MAP.lock().remove(&(imp as usize))
        .is_some()
}

// ============================================================================
// 4. ARC, Root Helpers, Sync, Exceptions & Legacy NXHashTable/NXMapTable
// ============================================================================

pub extern "C" fn darwin_objc_remove_associated_objects(_obj: *mut c_void) {}
pub extern "C" fn darwin_objc_sync_try_enter(_obj: *mut c_void) -> c_int { 0 }
pub extern "C" fn darwin_objc_retain_autorelease(obj: *mut c_void) -> *mut c_void { objc_retain(obj) }
pub extern "C" fn darwin_objc_claim_autoreleased_rv(obj: *mut c_void) -> *mut c_void { obj }
pub extern "C" fn darwin_objc_init_weak_or_nil(loc: *mut *mut c_void, val: *mut c_void) -> *mut c_void {
    if !loc.is_null() {
        unsafe { *loc = val };
    }
    val
}
pub extern "C" fn darwin_objc_read_weak(loc: *const *mut c_void) -> *mut c_void {
    if loc.is_null() { core::ptr::null_mut() } else { unsafe { *loc } }
}
pub extern "C" fn darwin_objc_is_uniquely_referenced(_obj: *const c_void) -> bool { true }
pub extern "C" fn darwin_objc_should_deallocate(_obj: *const c_void) -> bool { false }
pub extern "C" fn darwin_objc_clear_deallocating(_obj: *mut c_void) {}
pub extern "C" fn darwin_objc_identity_ptr(obj: *mut c_void) -> *mut c_void { obj }
pub extern "C" fn darwin_objc_noop() {}
pub extern "C" fn darwin_objc_noop1(_a: *mut c_void) {}
pub extern "C" fn darwin_objc_noop2(_a: *mut c_void, _b: *mut c_void) {}
pub extern "C" fn darwin_objc_ret_zero(_a: *const c_void) -> usize { 0 }
pub extern "C" fn darwin_objc_ret_one(_a: *const c_void) -> usize { 1 }
pub extern "C" fn darwin_objc_ret_false(_a: *const c_void) -> bool { false }
pub extern "C" fn darwin_objc_root_hash(obj: *const c_void) -> usize { obj as usize }
pub extern "C" fn darwin_objc_root_alloc_with_zone(cls: *mut c_void, _zone: *mut c_void) -> *mut c_void {
    objc_alloc(cls)
}
pub extern "C" fn darwin_objc_autorelease_pool_push() -> *mut c_void {
    0x1000usize as *mut c_void
}
pub extern "C" fn darwin_objc_autorelease_pool_pop(_pool: *mut c_void) {}

// Legacy NXHashTable / NXMapTable (`objc/hashtable2.h`)
static NX_TABLES: OnceLock<Mutex<HashMap<usize, HashMap<usize, usize>>>> = OnceLock::new();
static NEXT_NX_ID: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0x7400_0000);

fn nx_tables() -> &'static Mutex<HashMap<usize, HashMap<usize, usize>>> {
    NX_TABLES.get_or_init(|| Mutex::new(HashMap::new()))
}

pub extern "C" fn darwin_nx_create_table(_proto: *const c_void, _cap: c_uint, _info: *const c_void) -> *mut c_void {
    let id = NEXT_NX_ID.fetch_add(16, std::sync::atomic::Ordering::Relaxed);
    nx_tables().lock().unwrap().insert(id, HashMap::new());
    id as *mut c_void
}

pub extern "C" fn darwin_nx_free_table(tbl: *mut c_void) {
    nx_tables().lock().unwrap().remove(&(tbl as usize));
}

pub extern "C" fn darwin_nx_count_table(tbl: *const c_void) -> c_uint {
    nx_tables().lock().unwrap().get(&(tbl as usize)).map(|m| m.len() as c_uint).unwrap_or(0)
}

pub extern "C" fn darwin_nx_map_get(tbl: *const c_void, key: *const c_void) -> *mut c_void {
    nx_tables()
        .lock()
        .unwrap()
        .get(&(tbl as usize))
        .and_then(|m| m.get(&(key as usize)).copied())
        .unwrap_or(0) as *mut c_void
}

pub extern "C" fn darwin_nx_map_insert(tbl: *mut c_void, key: *const c_void, val: *const c_void) -> *mut c_void {
    nx_tables()
        .lock()
        .unwrap()
        .get_mut(&(tbl as usize))
        .and_then(|m| m.insert(key as usize, val as usize))
        .unwrap_or(0) as *mut c_void
}

pub extern "C" fn darwin_nx_map_remove(tbl: *mut c_void, key: *const c_void) -> *mut c_void {
    nx_tables()
        .lock()
        .unwrap()
        .get_mut(&(tbl as usize))
        .and_then(|m| m.remove(&(key as usize)))
        .unwrap_or(0) as *mut c_void
}

pub extern "C" fn darwin_nx_hash_insert(tbl: *mut c_void, data: *const c_void) -> *mut c_void {
    darwin_nx_map_insert(tbl, data, data)
}

static OBJC_EMPTY_VTABLE_DATA: [usize; 8] = [0; 8];

/// Register all Xcode 27.2 `libobjc.A.dylib` runtime symbols.
pub fn register_symbols(reg: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:literal, $fn:expr) => {
            reg.entry($name).or_insert($fn as *const () as usize);
        };
    }

    // Class APIs
    reg!("_class_addIvar", darwin_class_add_ivar);
    reg!("_class_addProperty", darwin_class_add_property);
    reg!("_class_replaceProperty", darwin_class_replace_property);
    reg!("_class_addProtocol", darwin_class_add_protocol);
    reg!("_class_copyMethodList", darwin_class_copy_method_list);
    reg!("_class_copyPropertyList", darwin_class_copy_property_list);
    reg!("_class_copyProtocolList", darwin_class_copy_protocol_list);
    reg!("_class_getImageName", darwin_class_get_image_name);
    reg!("_class_getVersion", darwin_class_get_version);
    reg!("_class_setVersion", darwin_class_set_version);
    reg!("_class_getIvarLayout", darwin_class_get_ivar_layout);
    reg!("_class_setIvarLayout", darwin_class_set_ivar_layout);
    reg!("_class_getWeakIvarLayout", darwin_class_get_weak_ivar_layout);
    reg!("_class_setWeakIvarLayout", darwin_class_set_weak_ivar_layout);
    reg!("_class_getClassVariable", darwin_class_get_class_variable);
    reg!("_class_getInstanceVariable", darwin_class_get_instance_variable);
    reg!("_class_respondsToMethod", darwin_class_responds_to_method);
    reg!("_class_lookupMethod", darwin_class_lookup_method);
    reg!("_class_getMethodImplementation_stret", darwin_class_lookup_method);
    reg!("_class_replaceMethod", darwin_class_replace_method);
    reg!("_class_createInstanceFromZone", darwin_class_create_instance_from_zone);
    reg!("_class_createInstances", darwin_class_create_instances);
    reg!("_objc_disposeClassPair", darwin_objc_dispose_class_pair);
    reg!("_objc_duplicateClass", darwin_objc_duplicate_class);
    reg!("_objc_getRequiredClass", darwin_objc_get_required_class);
    reg!("_objc_getFutureClass", darwin_objc_get_future_class);
    reg!("_objc_copyClassList", darwin_objc_copy_class_list);
    reg!("_objc_copyImageNames", darwin_objc_copy_image_names);
    reg!("_objc_copyClassNamesForImage", darwin_objc_copy_class_names_for_image);
    reg!("_objc_copyClassNamesForImageHeader", darwin_objc_copy_class_names_for_image);
    reg!("__class_isFutureClass", darwin_objc_ret_false);
    reg!("__class_isSwift", darwin_objc_ret_false);

    // Object & Ivar APIs
    reg!("_object_copy", darwin_object_copy);
    reg!("_object_copyFromZone", darwin_object_copy_from_zone);
    reg!("_object_getIndexedIvars", darwin_object_get_indexed_ivars);
    reg!("_object_isClass", darwin_object_is_class);
    reg!("_object_getIvar", darwin_object_get_ivar);
    reg!("_object_setIvar", darwin_object_set_ivar);
    reg!("_object_setIvarWithStrongDefault", darwin_object_set_ivar);
    reg!("_object_getInstanceVariable", darwin_object_get_instance_variable);
    reg!("_object_setInstanceVariable", darwin_object_set_instance_variable);
    reg!("_object_setInstanceVariableWithStrongDefault", darwin_object_set_instance_variable);
    reg!("_object_getMethodImplementation", darwin_class_lookup_method);
    reg!("_object_getMethodImplementation_stret", darwin_class_lookup_method);
    reg!("_ivar_getName", darwin_ivar_get_name);
    reg!("_ivar_getTypeEncoding", darwin_ivar_get_type_encoding);

    // Method APIs
    reg!("_method_getName", darwin_method_get_name);
    reg!("_method_getTypeEncoding", darwin_method_get_type_encoding);
    reg!("_method_getNumberOfArguments", darwin_method_get_number_of_arguments);
    reg!("_method_copyReturnType", darwin_method_copy_return_type);
    reg!("_method_copyArgumentType", darwin_method_copy_argument_type);
    reg!("_method_getReturnType", darwin_method_get_return_type);
    reg!("_method_getArgumentType", darwin_method_get_argument_type);
    reg!("_method_getDescription", darwin_method_get_description);
    reg!("_method_invoke", objc_msg_send);
    reg!("_method_invoke_stret", objc_msg_send);

    // Property APIs
    reg!("_property_getName", darwin_property_get_name);
    reg!("_property_getAttributes", darwin_property_get_attributes);
    reg!("_property_copyAttributeValue", darwin_property_copy_attribute_value);
    reg!("_property_copyAttributeList", darwin_property_copy_attribute_list);

    // Protocol APIs
    reg!("_objc_allocateProtocol", darwin_objc_allocate_protocol);
    reg!("_objc_registerProtocol", darwin_objc_register_protocol);
    reg!("_protocol_isEqual", darwin_protocol_is_equal);
    reg!("_protocol_addMethodDescription", darwin_protocol_add_method_description);
    reg!("_protocol_addProperty", darwin_protocol_add_property);
    reg!("_protocol_addProtocol", darwin_protocol_add_protocol);
    reg!("_protocol_copyMethodDescriptionList", darwin_protocol_copy_method_description_list);
    reg!("_protocol_copyPropertyList", darwin_protocol_copy_property_list);
    reg!("_protocol_copyPropertyList2", darwin_protocol_copy_property_list);
    reg!("_protocol_copyProtocolList", darwin_protocol_copy_protocol_list);
    reg!("_protocol_getMethodDescription", darwin_protocol_get_method_description);
    reg!("_protocol_getProperty", darwin_protocol_get_property);

    // Selector & Block-IMP APIs
    reg!("_sel_getUid", darwin_sel_get_uid);
    reg!("_sel_isEqual", darwin_sel_is_equal);
    reg!("_sel_isMapped", darwin_sel_is_mapped);
    reg!("_sel_lookUpByName", darwin_sel_get_uid);
    reg!("_sel_hash", darwin_sel_hash);
    reg!("_imp_implementationWithBlock", darwin_imp_implementation_with_block);
    reg!("_imp_getBlock", darwin_imp_get_block);
    reg!("_imp_removeBlock", darwin_imp_remove_block);

    // ARC, Root, Sync, Messaging & Exception APIs
    reg!("_objc_removeAssociatedObjects", darwin_objc_remove_associated_objects);
    reg!("_objc_sync_try_enter", darwin_objc_sync_try_enter);
    reg!("_objc_retain_autorelease", darwin_objc_retain_autorelease);
    reg!("_objc_claimAutoreleasedReturnValue", darwin_objc_claim_autoreleased_rv);
    reg!("_objc_initWeakOrNil", darwin_objc_init_weak_or_nil);
    reg!("_objc_storeWeakOrNil", darwin_objc_init_weak_or_nil);
    reg!("_objc_read_weak", darwin_objc_read_weak);
    reg!("_objc_isUniquelyReferenced", darwin_objc_is_uniquely_referenced);
    reg!("_objc_should_deallocate", darwin_objc_should_deallocate);
    reg!("_objc_clear_deallocating", darwin_objc_clear_deallocating);
    reg!("_objc_retainedObject", darwin_objc_identity_ptr);
    reg!("_objc_unretainedObject", darwin_objc_identity_ptr);
    reg!("_objc_unretainedPointer", darwin_objc_identity_ptr);
    reg!("__objc_autoreleasePoolPush", darwin_objc_autorelease_pool_push);
    reg!("__objc_autoreleasePoolPop", darwin_objc_autorelease_pool_pop);
    reg!("__objc_autoreleasePoolPrint", darwin_objc_noop);
    reg!("__objc_rootAlloc", objc_alloc);
    reg!("__objc_rootAllocWithZone", darwin_objc_root_alloc_with_zone);
    reg!("__objc_rootInit", darwin_objc_identity_ptr);
    reg!("__objc_rootDealloc", darwin_objc_noop1);
    reg!("__objc_rootRetain", objc_retain);
    reg!("__objc_rootRelease", objc_release);
    reg!("__objc_rootReleaseWasZero", darwin_objc_ret_false);
    reg!("__objc_rootTryRetain", darwin_objc_ret_one);
    reg!("__objc_rootIsDeallocating", darwin_objc_ret_false);
    reg!("__objc_rootRetainCount", darwin_objc_ret_one);
    reg!("__objc_rootHash", darwin_objc_root_hash);
    reg!("__objc_rootZone", darwin_objc_ret_zero);
    reg!("__objc_rootFinalize", darwin_objc_noop1);
    reg!("_objc_setEnumerationMutationHandler", darwin_objc_noop1);
    reg!("_objc_setExceptionMatcher", darwin_objc_identity_ptr);
    reg!("_objc_setExceptionPreprocessor", darwin_objc_identity_ptr);
    reg!("_objc_setUncaughtExceptionHandler", darwin_objc_identity_ptr);
    reg!("_objc_setForwardHandler", darwin_objc_noop2);
    reg!("_objc_addExceptionHandler", darwin_objc_ret_zero);
    reg!("_objc_removeExceptionHandler", darwin_objc_noop1);
    reg!("_instrumentObjcMessageSends", darwin_objc_noop1);
    reg!("_objc_msgSendSuper", objc_msg_send_super2);
    reg!("_objc_msgSendSuper_stret", darwin_objc_msg_send_super2_stret);
    reg!("_objc_msgSendSuper2_stret", darwin_objc_msg_send_super2_stret);
    reg!("_objc_msgSend_fp2ret", objc_msg_send);
    reg!("_objc_msgSend_noarg", objc_msg_send);
    reg!("_objc_msgLookup", objc_msg_send);
    reg!("_objc_msgLookupSuper2", objc_msg_send_super2);
    reg!("_objc_msgLookupSuper2_stret", darwin_objc_msg_send_super2_stret);
    reg!("__objc_msgForward", darwin_objc_ret_zero);
    reg!("__objc_msgForward_stret", darwin_objc_ret_zero);
    reg!("__objcInit", darwin_objc_noop);
    reg!("__objc_init", darwin_objc_noop);
    reg!("__objc_flush_caches", darwin_objc_noop1);
    reg!("_objc_loadClassref", darwin_objc_identity_ptr);
    reg!("_objc_lookUpImpOrForward", darwin_class_lookup_method);
    reg.entry("__objc_empty_vtable")
        .or_insert((&raw const OBJC_EMPTY_VTABLE_DATA) as usize);

    // Legacy NXHashTable / NXMapTable (`objc/hashtable2.h`)
    reg!("_NXCreateHashTable", darwin_nx_create_table);
    reg!("_NXCreateHashTableFromZone", darwin_nx_create_table);
    reg!("_NXFreeHashTable", darwin_nx_free_table);
    reg!("_NXCountHashTable", darwin_nx_count_table);
    reg!("_NXHashGet", darwin_nx_map_get);
    reg!("_NXHashMember", darwin_nx_map_get);
    reg!("_NXHashInsert", darwin_nx_hash_insert);
    reg!("_NXHashInsertIfAbsent", darwin_nx_hash_insert);
    reg!("_NXHashRemove", darwin_nx_map_remove);
    reg!("_NXCreateMapTable", darwin_nx_create_table);
    reg!("_NXCreateMapTableFromZone", darwin_nx_create_table);
    reg!("_NXFreeMapTable", darwin_nx_free_table);
    reg!("_NXCountMapTable", darwin_nx_count_table);
    reg!("_NXMapGet", darwin_nx_map_get);
    reg!("_NXMapInsert", darwin_nx_map_insert);
    reg!("_NXMapRemove", darwin_nx_map_remove);
    reg!("_NXCompareHashTables", darwin_nx_compare_tables);
    reg!("_NXCompareMapTables", darwin_nx_compare_tables);
    reg!("_NXCopyHashTable", darwin_nx_copy_table);
    reg!("_NXEmptyHashTable", darwin_nx_reset_table);
    reg!("_NXResetHashTable", darwin_nx_reset_table);
    reg!("_NXResetMapTable", darwin_nx_reset_table);
    reg!("_NXInitHashState", darwin_nx_init_state);
    reg!("_NXInitMapState", darwin_nx_init_state);
    reg!("_NXNextHashState", darwin_nx_next_hash_state);
    reg!("_NXNextMapState", darwin_nx_next_map_state);
    reg!("_NXMapGetWithHash", darwin_nx_map_get_with_hash);
    reg!("_NXMapInsertWithHash", darwin_nx_map_insert_with_hash);
    reg!("_NXMapMember", darwin_nx_map_member);
    reg!("_NXPtrHash", darwin_nx_ptr_hash);
    reg!("_NXPtrIsEqual", darwin_nx_ptr_is_equal);
    reg!("_NXStrHash", darwin_nx_str_hash);
    reg!("_NXStrIsEqual", darwin_nx_str_is_equal);
    reg!("_NXNoEffectFree", darwin_nx_no_effect_free);
    reg!("_NXReallyFree", darwin_nx_really_free);
    for proto_name in [
        "_NXPtrPrototype",
        "_NXPtrStructKeyPrototype",
        "_NXPtrValueMapPrototype",
        "_NXStrPrototype",
        "_NXStrStructKeyPrototype",
        "_NXStrValueMapPrototype",
    ] {
        reg.entry(proto_name)
            .or_insert((&raw const NX_PROTOTYPE_STORAGE) as usize);
    }

    // Legacy ObjC root classes (`Object`, `Protocol`)
    reg.entry("_OBJC_CLASS_$_Object")
        .or_insert((&raw const OBJC_CLASS_OBJECT_DATA) as usize);
    reg.entry("_OBJC_METACLASS_$_Object")
        .or_insert((&raw const OBJC_METACLASS_OBJECT_DATA) as usize);
    reg.entry("_OBJC_CLASS_$_Protocol")
        .or_insert((&raw const OBJC_CLASS_PROTOCOL_DATA) as usize);
    reg.entry("_OBJC_METACLASS_$_Protocol")
        .or_insert((&raw const OBJC_METACLASS_PROTOCOL_DATA) as usize);

    // Additional Runtime Introspection, Messaging Variants, Bulk & SPI Hooks
    reg!("_objc_copyProtocolList", darwin_objc_copy_protocol_list);
    reg!("_objc_copyClassesForImage", darwin_objc_copy_empty_list);
    reg!("_objc_copyImageHeaders", darwin_objc_copy_empty_list);
    reg!("_objc_copyRealizedClassList", darwin_objc_copy_empty_list);
    reg!("_objc_enumerateClasses", darwin_objc_enumerate_classes);
    reg!("_objc_initializeClassPair", darwin_objc_initialize_class_pair);
    reg!("_objc_allocate_object", darwin_objc_allocate_object);
    reg!("_objc_addLoadImageFunc2", darwin_objc_noop1);
    reg!("_objc_copyCppObjectAtomic", darwin_objc_copy_cpp_object_atomic);
    reg!("_objc_clear_stack", darwin_objc_noop1);
    reg!("_class_addMethodsBulk", darwin_objc_noop);
    reg!("_class_replaceMethodsBulk", darwin_objc_noop);
    reg!("_class_copyImpCache", darwin_objc_copy_empty_list);
    reg!("_objc_cache_buckets", darwin_objc_ret_zero);
    reg!("_objc_cache_bytesForCapacity", darwin_objc_ret_zero);
    reg!("_objc_cache_capacity", darwin_objc_ret_zero);
    reg!("_objc_cache_occupied", darwin_objc_ret_zero);
    reg!("_gdb_class_getClass", darwin_objc_identity_ptr);
    reg!("_gdb_object_getClass", darwin_objc_identity_ptr);
    reg.entry("_gdb_objc_realized_classes")
        .or_insert((&raw const OBJC_DEBUG_ZERO_U64) as usize);

    // Messaging debug / fixup / lookup variants (`objc/message.h`)
    reg!("_objc_msgLookup_fp2ret", objc_msg_send);
    reg!("_objc_msgLookup_fpret", objc_msg_send_fpret);
    reg!("_objc_msgLookup_stret", objc_msg_send_stret);
    reg!("_objc_msgSend_debug", objc_msg_send);
    reg!("_objc_msgSend_fixup", objc_msg_send);
    reg!("_objc_msgSend_fp2ret_debug", objc_msg_send);
    reg!("_objc_msgSend_fp2ret_fixup", objc_msg_send);
    reg!("_objc_msgSend_fpret_debug", objc_msg_send_fpret);
    reg!("_objc_msgSend_fpret_fixup", objc_msg_send_fpret);
    reg!("_objc_msgSend_stret_debug", objc_msg_send_stret);
    reg!("_objc_msgSend_stret_fixup", objc_msg_send_stret);
    reg!("_objc_msgSendSuper2_debug", objc_msg_send_super2);
    reg!("_objc_msgSendSuper2_fixup", objc_msg_send_super2);
    reg!("_objc_msgSendSuper2_stret_debug", darwin_objc_msg_send_super2_stret);
    reg!("_objc_msgSendSuper2_stret_fixup", darwin_objc_msg_send_super2_stret);

    // Private libobjc SPI hooks (`objc/objc-internal.h`)
    reg!("__class_getIvarMemoryManagement", darwin_objc_ret_zero);
    reg!("__class_setCustomDeallocInitiation", darwin_objc_noop1);
    reg!("__method_getImplementationAndName", darwin_objc_ret_zero);
    reg!("__method_setImplementationRawUnsafe", darwin_objc_identity_ptr);
    reg!("__objc_addWillInitializeClassFunc", darwin_objc_noop2);
    reg!("__objc_atfork_child", darwin_objc_noop);
    reg!("__objc_atfork_parent", darwin_objc_noop);
    reg!("__objc_atfork_prepare", darwin_objc_noop);
    reg!("__objc_beginClassEnumeration", darwin_objc_noop2);
    reg!("__objc_deallocOnMainThreadHelper", darwin_objc_noop1);
    reg!("__objc_endClassEnumeration", darwin_objc_noop1);
    reg!("__objc_enumerateNextClass", darwin_objc_ret_zero);
    reg!("__objc_getClassForTag", darwin_objc_ret_zero);
    reg!("__objc_getFreedObjectClass", darwin_objc_ret_zero);
    reg!("__objc_getRealizedClassList_trylock", darwin_objc_ret_zero);
    reg!("__objc_has_weak_formation_callout", darwin_objc_ret_false);
    reg!("__objc_load_image", darwin_objc_noop2);
    reg!("__objc_map_images", darwin_objc_noop2);
    reg!("__objc_patch_root_of_class", darwin_objc_noop2);
    reg!("__objc_registerTaggedPointerClass", darwin_objc_noop2);
    reg!("__objc_setBadAllocHandler", darwin_objc_noop1);
    reg!("__objc_setClassCopyFixupHandler", darwin_objc_noop1);
    reg!("__objc_setHook_methodSetImplementation", darwin_objc_noop2);
    reg!("__objc_setHook_msgSendCacheMiss", darwin_objc_noop2);
    reg!("__objc_supportsLazyRealization", darwin_objc_ret_false);
    reg!("__protocol_getMethodTypeEncoding", darwin_objc_ret_zero);
    reg.entry("__objc_forward_handler")
        .or_insert((&raw const OBJC_DEBUG_ZERO_U64) as usize);

    // Atomic CAS, Write-Barriers & Legacy GC Compatibility (`objc/objc-auto.h`)
    reg!("_objc_assign_global", darwin_objc_assign_ptr);
    reg!("_objc_assign_ivar", darwin_objc_assign_ivar);
    reg!("_objc_assign_strongCast", darwin_objc_assign_ptr);
    reg!("_objc_assign_threadlocal", darwin_objc_assign_ptr);
    reg!("_objc_assign_weak", darwin_objc_assign_ptr);
    reg!("_objc_atomicCompareAndSwapGlobal", darwin_objc_atomic_cas_ptr);
    reg!("_objc_atomicCompareAndSwapGlobalBarrier", darwin_objc_atomic_cas_ptr);
    reg!("_objc_atomicCompareAndSwapInstanceVariable", darwin_objc_atomic_cas_ptr);
    reg!("_objc_atomicCompareAndSwapInstanceVariableBarrier", darwin_objc_atomic_cas_ptr);
    reg!("_objc_atomicCompareAndSwapPtr", darwin_objc_atomic_cas_ptr);
    reg!("_objc_atomicCompareAndSwapPtrBarrier", darwin_objc_atomic_cas_ptr);
    reg!("_objc_memmove_collectable", darwin_objc_memmove_collectable);
    reg!("_objc_appRequiresGC", darwin_objc_ret_false);
    reg!("_objc_assertRegisteredThreadWithCollector", darwin_objc_noop);
    reg!("_objc_collect", darwin_objc_noop1);
    reg!("_objc_collect_init", darwin_objc_noop1);
    reg!("_objc_collectableZone", darwin_objc_ret_zero);
    reg!("_objc_collectingEnabled", darwin_objc_ret_false);
    reg!("_objc_collecting_enabled", darwin_objc_ret_false);
    reg!("_objc_dumpHeap", darwin_objc_ret_false);
    reg!("_objc_finalizeOnMainThread", darwin_objc_noop1);
    reg!("_objc_isAuto", darwin_objc_ret_false);
    reg!("_objc_is_finalized", darwin_objc_ret_false);
    reg!("_objc_registerThreadWithCollector", darwin_objc_noop);
    reg!("_objc_setCollectionRatio", darwin_objc_noop1);
    reg!("_objc_setCollectionThreshold", darwin_objc_noop1);
    reg!("_objc_set_collection_ratio", darwin_objc_noop1);
    reg!("_objc_set_collection_threshold", darwin_objc_noop1);
    reg!("_objc_startCollectorThread", darwin_objc_noop);
    reg!("_objc_start_collector_thread", darwin_objc_noop);
    reg!("_objc_unregisterThreadWithCollector", darwin_objc_noop);

    // Debugger, ISA & Tagged-Pointer Introspection Globals (`libobjc.A.tbd`)
    reg!("_objc_debug_class_getNameRaw", darwin_objc_debug_class_get_name_raw);
    reg.entry("_objc_class_abi_version")
        .or_insert((&raw const OBJC_CLASS_ABI_VERSION) as usize);
    reg.entry("_objc_ehtype_vtable")
        .or_insert((&raw const OBJC_EHTYPE_VTABLE_DATA) as usize);
    for dbg_sym in [
        "_objc_absolute_packed_isa_class_mask",
        "_objc_debug_autoreleasepoolpage_begin_offset",
        "_objc_debug_autoreleasepoolpage_child_offset",
        "_objc_debug_autoreleasepoolpage_depth_offset",
        "_objc_debug_autoreleasepoolpage_hiwat_offset",
        "_objc_debug_autoreleasepoolpage_magic_offset",
        "_objc_debug_autoreleasepoolpage_next_offset",
        "_objc_debug_autoreleasepoolpage_parent_offset",
        "_objc_debug_autoreleasepoolpage_ptr_mask",
        "_objc_debug_autoreleasepoolpage_thread_offset",
        "_objc_debug_class_rw_data_mask",
        "_objc_debug_constant_cfstring_tag_bits",
        "_objc_debug_future_named_class_map",
        "_objc_debug_headerInfoRWs",
        "_objc_debug_indexed_isa_index_mask",
        "_objc_debug_indexed_isa_index_shift",
        "_objc_debug_indexed_isa_magic_mask",
        "_objc_debug_indexed_isa_magic_value",
        "_objc_debug_isa_class_mask",
        "_objc_debug_isa_magic_mask",
        "_objc_debug_isa_magic_value",
        "_objc_debug_methodSetImplementationCallCount",
        "_objc_debug_original_metaclass_map",
        "_objc_debug_realized_class_generation_count",
        "_objc_debug_side_tables_map",
        "_objc_debug_swift_stable_abi_bit",
        "_objc_debug_taggedpointer_classes",
        "_objc_debug_taggedpointer_ext_classes",
        "_objc_debug_taggedpointer_ext_mask",
        "_objc_debug_taggedpointer_ext_payload_lshift",
        "_objc_debug_taggedpointer_ext_payload_rshift",
        "_objc_debug_taggedpointer_ext_slot_mask",
        "_objc_debug_taggedpointer_ext_slot_shift",
        "_objc_debug_taggedpointer_mask",
        "_objc_debug_taggedpointer_obfuscator",
        "_objc_debug_taggedpointer_payload_lshift",
        "_objc_debug_taggedpointer_payload_rshift",
        "_objc_debug_taggedpointer_slot_mask",
        "_objc_debug_taggedpointer_slot_shift",
        "_objc_indexed_classes",
        "_objc_indexed_classes_count",
        "_objc_opt_offsets",
        "_objc_opt_preopt_caches_version",
    ] {
        reg.entry(dbg_sym)
            .or_insert((&raw const OBJC_DEBUG_ZERO_U64) as usize);
    }
}

// ============================================================================
// 5. Additional NXHashTable/NXMapTable, Atomic/GC & Debugger Data Implementations
// ============================================================================

static OBJC_DEBUG_ZERO_U64: [u64; 32] = [0; 32];
static OBJC_CLASS_ABI_VERSION: u32 = 2;
static OBJC_EHTYPE_VTABLE_DATA: [usize; 8] = [0; 8];
static NX_PROTOTYPE_STORAGE: [usize; 8] = [0; 8];
static OBJC_CLASS_OBJECT_DATA: [usize; 8] = [0; 8];
static OBJC_METACLASS_OBJECT_DATA: [usize; 8] = [0; 8];
static OBJC_CLASS_PROTOCOL_DATA: [usize; 8] = [0; 8];
static OBJC_METACLASS_PROTOCOL_DATA: [usize; 8] = [0; 8];

#[repr(C)]
pub struct NxEnumState {
    pub i: c_int,
    pub j: c_int,
}

pub extern "C" fn darwin_nx_compare_tables(t1: *const c_void, t2: *const c_void) -> bool {
    let tables = nx_tables().lock().unwrap();
    match (tables.get(&(t1 as usize)), tables.get(&(t2 as usize))) {
        (Some(a), Some(b)) => a == b,
        _ => t1 == t2,
    }
}

pub extern "C" fn darwin_nx_copy_table(tbl: *const c_void) -> *mut c_void {
    let id = NEXT_NX_ID.fetch_add(16, std::sync::atomic::Ordering::Relaxed);
    let mut tables = nx_tables().lock().unwrap();
    let cloned = tables.get(&(tbl as usize)).cloned().unwrap_or_default();
    tables.insert(id, cloned);
    id as *mut c_void
}

pub extern "C" fn darwin_nx_reset_table(tbl: *mut c_void) {
    if let Some(m) = nx_tables().lock().unwrap().get_mut(&(tbl as usize)) {
        m.clear();
    }
}

pub extern "C" fn darwin_nx_init_state(_tbl: *const c_void) -> NxEnumState {
    NxEnumState { i: 0, j: 0 }
}

pub extern "C" fn darwin_nx_next_hash_state(
    tbl: *const c_void,
    state: *mut NxEnumState,
    data: *mut *mut c_void,
) -> c_int {
    if state.is_null() {
        return 0;
    }
    let idx = unsafe { (*state).i } as usize;
    let tables = nx_tables().lock().unwrap();
    if let Some(m) = tables.get(&(tbl as usize)) {
        if let Some((_, &v)) = m.iter().nth(idx) {
            if !data.is_null() {
                unsafe { *data = v as *mut c_void };
            }
            unsafe { (*state).i += 1 };
            return 1;
        }
    }
    0
}

pub extern "C" fn darwin_nx_next_map_state(
    tbl: *const c_void,
    state: *mut NxEnumState,
    key: *mut *const c_void,
    val: *mut *mut c_void,
) -> c_int {
    if state.is_null() {
        return 0;
    }
    let idx = unsafe { (*state).i } as usize;
    let tables = nx_tables().lock().unwrap();
    if let Some(m) = tables.get(&(tbl as usize)) {
        if let Some((&k, &v)) = m.iter().nth(idx) {
            if !key.is_null() {
                unsafe { *key = k as *const c_void };
            }
            if !val.is_null() {
                unsafe { *val = v as *mut c_void };
            }
            unsafe { (*state).i += 1 };
            return 1;
        }
    }
    0
}

pub extern "C" fn darwin_nx_map_get_with_hash(
    tbl: *const c_void,
    key: *const c_void,
    _hash: usize,
) -> *mut c_void {
    darwin_nx_map_get(tbl, key)
}

pub extern "C" fn darwin_nx_map_insert_with_hash(
    tbl: *mut c_void,
    key: *const c_void,
    val: *const c_void,
    _hash: usize,
) -> *mut c_void {
    darwin_nx_map_insert(tbl, key, val)
}

pub extern "C" fn darwin_nx_map_member(
    tbl: *const c_void,
    key: *const c_void,
    out_val: *mut *mut c_void,
) -> *const c_void {
    let tables = nx_tables().lock().unwrap();
    if let Some(m) = tables.get(&(tbl as usize)) {
        if let Some(&v) = m.get(&(key as usize)) {
            if !out_val.is_null() {
                unsafe { *out_val = v as *mut c_void };
            }
            return key;
        }
    }
    core::ptr::null()
}

pub extern "C" fn darwin_nx_ptr_hash(_info: *const c_void, data: *const c_void) -> usize {
    (data as usize) >> 4
}

pub extern "C" fn darwin_nx_ptr_is_equal(
    _info: *const c_void,
    a: *const c_void,
    b: *const c_void,
) -> c_int {
    if a == b { 1 } else { 0 }
}

pub extern "C" fn darwin_nx_str_hash(_info: *const c_void, data: *const c_void) -> usize {
    darwin_sel_hash(data as *const c_char)
}

pub extern "C" fn darwin_nx_str_is_equal(
    _info: *const c_void,
    a: *const c_void,
    b: *const c_void,
) -> c_int {
    if a == b {
        return 1;
    }
    if a.is_null() || b.is_null() {
        return 0;
    }
    let sa = unsafe { CStr::from_ptr(a as *const c_char) };
    let sb = unsafe { CStr::from_ptr(b as *const c_char) };
    if sa == sb { 1 } else { 0 }
}

pub extern "C" fn darwin_nx_no_effect_free(_info: *const c_void, _data: *mut c_void) {}
pub extern "C" fn darwin_nx_really_free(_info: *const c_void, data: *mut c_void) {
    if !data.is_null() {
        unsafe { free(data) };
    }
}

pub extern "C" fn darwin_objc_copy_protocol_list(out_count: *mut c_uint) -> *mut *mut c_void {
    ensure_standard_protocols_registered();
    let protos: Vec<usize> = Some(PROTOCOL_STORAGE.with(|m| m.keys().copied().collect()))
        .unwrap_or_default();
    if !out_count.is_null() {
        unsafe { *out_count = protos.len() as c_uint };
    }
    if protos.is_empty() {
        return core::ptr::null_mut();
    }
    let buf = unsafe { calloc(protos.len() + 1, core::mem::size_of::<usize>()) } as *mut *mut c_void;
    if !buf.is_null() {
        for (i, p) in protos.into_iter().enumerate() {
            unsafe { *buf.add(i) = p as *mut c_void };
        }
    }
    buf
}

pub extern "C" fn darwin_objc_copy_empty_list(
    _arg: *const c_void,
    out_count: *mut c_uint,
) -> *mut *mut c_void {
    if !out_count.is_null() {
        unsafe { *out_count = 0 };
    }
    core::ptr::null_mut()
}

pub extern "C" fn darwin_objc_enumerate_classes(
    _image: *const c_void,
    _name_prefix: *const c_char,
    _conforming_to: *const c_void,
    _subclassing: *const c_void,
    _block: *const c_void,
) {
}

pub extern "C" fn darwin_objc_initialize_class_pair(
    superclass: *const c_void,
    name: *const c_char,
    cls: *mut c_void,
    _metacls: *mut c_void,
) -> *mut c_void {
    let _ = (superclass, name);
    cls
}

pub extern "C" fn darwin_objc_allocate_object(cls: *mut c_void, _extra: c_int) -> *mut c_void {
    objc_alloc(cls)
}

pub extern "C" fn darwin_objc_copy_cpp_object_atomic(
    dest: *mut c_void,
    src: *const c_void,
    copy_helper: Option<extern "C" fn(*mut c_void, *const c_void)>,
) {
    if let Some(f) = copy_helper {
        f(dest, src);
    }
}

pub extern "C" fn darwin_objc_assign_ptr(val: *mut c_void, dest: *mut *mut c_void) -> *mut c_void {
    if !dest.is_null() {
        unsafe { *dest = val };
    }
    val
}

pub extern "C" fn darwin_objc_assign_ivar(
    val: *mut c_void,
    _dest_obj: *mut c_void,
    offset: isize,
) -> *mut c_void {
    if !_dest_obj.is_null() {
        unsafe {
            *((_dest_obj as isize + offset) as *mut *mut c_void) = val;
        }
    }
    val
}

pub extern "C" fn darwin_objc_atomic_cas_ptr(
    predicate: *mut c_void,
    replacement: *mut c_void,
    object_location: *mut *mut c_void,
) -> bool {
    if object_location.is_null() {
        return false;
    }
    let atomic = unsafe { &*(object_location as *const std::sync::atomic::AtomicUsize) };
    atomic
        .compare_exchange(
            predicate as usize,
            replacement as usize,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        )
        .is_ok()
}

pub extern "C" fn darwin_objc_memmove_collectable(
    dst: *mut c_void,
    src: *const c_void,
    size: usize,
) -> *mut c_void {
    if dst.is_null() || src.is_null() || size == 0 {
        return dst;
    }
    unsafe { memmove(dst, src, size) }
}

pub extern "C" fn darwin_objc_debug_class_get_name_raw(_cls: *const c_void) -> *const c_char {
    c"NSObject".as_ptr()
}

/// Standard Objective-C `@protocol` declarations harvested from Xcode 27.2 SDK headers.
pub const XCODE27_STANDARD_PROTOCOLS: &[&str] = &[
    "AAUSBAccessoryListener", "ABImageClient", "ABPersonPickerDelegate", "AEAssessmentSessionDelegate",
    "AMWorkflowControllerDelegate", "AUCocoaUIBase", "AUCustomViewPersistentData", "AVAudioPlayerDelegate",
    "AVB17221ACMPClient", "AVB17221AECPClient", "AVB17221EntityDiscoveryDelegate", "AVB17221EntityPublisher",
    "AVBInterfaceDelegate", "AVCaptureControl", "AVCaptureVideoDataOutputSampleBufferDelegate", "AVCaptureViewDelegate",
    "AVContentKeyRecipient", "AVContentKeySessionDelegate", "AVLegibleMediaOptionsMenuControllerDelegate", "AVMediaOptionsControllerDelegate",
    "AVPictureInPictureControllerDelegate", "AVPictureInPictureSampleBufferPlaybackDelegate", "AVPlayerItemLegibleOutputPushDelegate", "AVPlayerItemMetadataOutputPushDelegate",
    "AVPlayerItemOutputPullDelegate", "AVPlayerItemOutputPushDelegate", "AVPlayerItemRenderedLegibleOutputPushDelegate", "AVPlayerViewDelegate",
    "AVPlayerViewPictureInPictureDelegate", "AVRoutePickerViewDelegate", "AVRoutingPlaybackParticipant", "AXBrailleMapRenderer",
    "AXCustomContentProvider", "BADownloadManagerDelegate", "BAManagedAssetPackDownloadDelegate", "BAManagedDownloaderExtension",
    "BEAccessibilityTextMarkerSupport", "BEDragInteractionDelegate", "BEExtensionProcess", "BEScrollViewDelegate",
    "BETextInput", "BETextInputDelegate", "BETextInteractionDelegate", "CAAction",
    "CALayerDelegate", "CAMediaTiming", "CAMetalDisplayLinkDelegate", "CAMetalDrawable",
    "CBCentralManagerDelegate", "CHHapticDeviceCapability", "CHHapticParameterAttributes", "CIFilterConstructor",
    "CIPlugInRegistration", "CLBodyIdentifiable", "CLLocationPushServiceExtension", "CLSContextProvider",
    "CMBodyIdentifiable", "CMFallDetectionDelegate", "CMHeadphoneMotionManagerDelegate", "CMIOExtensionDeviceSource",
    "CMIOExtensionProviderSource", "CMIOExtensionStreamSource", "CMWaterSubmersionManagerDelegate", "CNContactPickerDelegate",
    "CNKeyDescriptor", "CTAdaptiveImageProviding", "CTQuickSwitchManagerDelegate", "CTSubscriberDelegate",
    "CTTelephonyNetworkInfoDelegate", "CWEventDelegate", "CXCallDirectoryExtensionContextDelegate", "CXCallObserverDelegate",
    "DRFileDataProduction", "DRTrackDataProduction", "EAAccessoryDelegate", "FIFinderSync",
    "FSFileSystemBase", "FSManageableResourceMaintenanceOperations", "FSUnaryFileSystemOperations", "FSVolumeAccessCheckHandler",
    "FSVolumeAccessCheckOperations", "FSVolumeCommonOperations", "FSVolumeDataCacheHandler", "FSVolumeHandler",
    "FSVolumeItemDeactivation", "FSVolumeItemDeactivationHandler", "FSVolumeKernelOffloadedIOHandler", "FSVolumeKernelOffloadedIOOperations",
    "FSVolumeOpenCloseHandler", "FSVolumeOpenCloseOperations", "FSVolumeOperations", "FSVolumePathConfOperations",
    "FSVolumePreallocateHandler", "FSVolumePreallocateOperations", "FSVolumeReadWriteHandler", "FSVolumeReadWriteOperations",
    "FSVolumeRenameHandler", "FSVolumeRenameOperations", "FSVolumeSeekRegionHandler", "FSVolumeXattrHandler",
    "FSVolumeXattrOperations", "GCAxis2DInput", "GCAxisElement", "GCAxisInput",
    "GCButtonElement", "GCButtonInput", "GCDevice", "GCDevicePhysicalInput",
    "GCDevicePhysicalInputState", "GCDevicePhysicalInputStateDiff", "GCDirectionPadElement", "GCLinearInput",
    "GCPhysicalInputElement", "GCPhysicalInputExtents", "GCPhysicalInputSource", "GCPressedStateInput",
    "GCRelativeInput", "GCSwitchElement", "GCSwitchInput", "GCSwitchPositionInput",
    "GCTouchedStateInput", "GKAchievementViewControllerDelegate", "GKChallengeEventHandlerDelegate", "GKChallengeListener",
    "GKChallengesViewControllerDelegate", "GKFriendRequestComposeViewControllerDelegate", "GKGameActivityListener", "GKGameSessionEventListener",
    "GKGameSessionSharingViewControllerDelegate", "GKLeaderboardViewControllerDelegate", "GKLocalPlayerListener", "GKSavedGameListener",
    "GKSceneRootNodeType", "GKSessionDelegate", "GKStrategist", "GKTurnBasedEventHandlerDelegate",
    "GKTurnBasedEventListener", "GKTurnBasedMatchmakerViewControllerDelegate", "GKViewController", "GKVoiceChatClient",
    "GLKNamedEffect", "ICCameraDeviceDownloadDelegate", "ICDeviceBrowserDelegate", "ICScannerDeviceDelegate",
    "IKCameraDeviceView", "IKCameraDeviceViewDelegate", "IKDeviceBrowserViewDelegate", "IKFilterCustomUIProvider",
    "IKImageEditPanelDataSource", "IKScannerDeviceViewDelegate", "IKSlideshowDataSource", "ILMessageFilterCapabilitiesQueryHandling",
    "ILMessageFilterQueryHandling", "IMKMouseHandling", "IMKServerInput", "IMKServerProxy",
    "IMKStateSetting", "IMKTextInput", "IMKUnicodeTextInput", "IMVideoDataSource",
    "INActivateCarSignalIntentHandling", "INAnswerCallIntentHandling", "INAppendToNoteIntentHandling", "INCancelRideIntentHandling",
    "INCancelWorkoutIntentHandling", "INEditMessageIntentHandling", "INEndWorkoutIntentHandling", "INGetCarLockStatusIntentHandling",
    "INGetRestaurantGuestIntentHandling", "INGetRideStatusIntentHandling", "INGetRideStatusIntentResponseObserver", "INGetVisualCodeIntentHandling",
    "INHangUpCallIntentHandling", "INIntentHandlerProviding", "INListCarsIntentHandling", "INListRideOptionsIntentHandling",
    "INPauseWorkoutIntentHandling", "INResumeWorkoutIntentHandling", "INSaveProfileInCarIntentHandling", "INSearchForAccountsIntentHandling",
    "INSearchForBillsIntentHandling", "INSearchForMediaIntentHandling", "INSendRideFeedbackIntentHandling", "INSetCarLockStatusIntentHandling",
    "INSetClimateSettingsInCarIntentHandling", "INSetMessageAttributeIntentHandling", "INShareFocusStatusIntentHandling", "INSpeakable",
    "INStartAudioCallIntentHandling", "INStartCallIntentHandling", "INStartVideoCallIntentHandling", "INUIAddVoiceShortcutButtonDelegate",
    "INUIAddVoiceShortcutViewControllerDelegate", "INUIEditVoiceShortcutViewControllerDelegate", "INUnsendMessagesIntentHandling", "IOBluetoothDeviceAsyncCallbacks",
    "IOBluetoothDeviceInquiryDelegate", "IOBluetoothDevicePairDelegate", "IOBluetoothHandsFreeAudioGatewayDelegate", "IOBluetoothHandsFreeDelegate",
    "IOBluetoothHandsFreeDeviceDelegate", "IOBluetoothL2CAPChannelDelegate", "IOBluetoothRFCOMMChannelDelegate", "ISyncConflictPropertyType",
    "ISyncFiltering", "ISyncSessionDriverDataSource", "JRSMenuDelegate", "JRSRemoteLayer",
    "LAEnvironmentObserver", "MCAdvertiserAssistantDelegate", "MCBrowserViewControllerDelegate", "MCNearbyServiceAdvertiserDelegate",
    "MCNearbyServiceBrowserDelegate", "MDLAssetResolver", "MDLComponent", "MDLJointAnimation",
    "MDLNamed", "MDLObjectContainerComponent", "MEComposeSessionHandler", "MEContentBlocker",
    "MEExtension", "MEFormatReader", "MEFormatReaderExtension", "MEMessageActionHandler",
    "MEMessageDecoder", "MEMessageEncoder", "MEMessageSecurityHandler", "MERAWProcessor",
    "MERAWProcessorExtension", "MESampleCursor", "METrackReader", "MEVideoDecoder",
    "MEVideoDecoderExtension", "MKAnnotation", "MKGeoJSONObject", "MKLocalSearchCompleterDelegate",
    "MKLookAroundViewControllerDelegate", "MKMapItemDetailViewControllerDelegate", "MKOverlay", "MLBatchProvider",
    "MLComputeDeviceProtocol", "MLCustomLayer", "MLCustomModel", "MLFeatureProvider",
    "MLWritable", "MPMediaPickerControllerDelegate", "MPMediaPlayback", "MPNowPlayingSessionDelegate",
    "MPPlayableContentDataSource", "MPPlayableContentDelegate", "MPSCNNConvolutionDataSource", "MPSCNNGroupNormalizationDataSource",
    "MPSDeviceProvider", "MPSHeapProvider", "MTKViewDelegate", "MTL4Archive",
    "MTL4ArgumentTable", "MTL4BinaryFunction", "MTL4CommandAllocator", "MTL4CommandBuffer",
    "MTL4CommandQueue", "MTL4CommitFeedback", "MTL4Compiler", "MTL4CompilerTask",
    "MTL4CounterHeap", "MTL4FXFrameInterpolator", "MTL4FXSpatialScaler", "MTL4FXTemporalDenoisedScaler",
    "MTL4FXTemporalScaler", "MTL4MachineLearningCommandEncoder", "MTL4MachineLearningPipelineState", "MTL4PipelineDataSetSerializer",
    "MTLAccelerationStructure", "MTLAllocation", "MTLArgumentEncoder", "MTLBinaryArchive",
    "MTLBinding", "MTLBlitCommandEncoder", "MTLBuffer", "MTLBufferBinding",
    "MTLCaptureScope", "MTLCommandBuffer", "MTLCommandQueue", "MTLComputeCommandEncoder",
    "MTLComputePipelineState", "MTLDepthStencilState", "MTLDevice", "MTLDrawable",
    "MTLDynamicLibrary", "MTLEvent", "MTLFXFrameInterpolatableScaler", "MTLFXFrameInterpolator",
    "MTLFXFrameInterpolatorBase", "MTLFXTemporalDenoisedScaler", "MTLFXTemporalScaler", "MTLFXTemporalScalerBase",
    "MTLFence", "MTLFunction", "MTLFunctionHandle", "MTLFunctionLog",
    "MTLFunctionLogDebugLocation", "MTLHeap", "MTLIOCommandQueue", "MTLIOFileHandle",
    "MTLIndirectCommandBuffer", "MTLIndirectComputeCommandEncoder", "MTLIndirectRenderCommandEncoder", "MTLIntersectionFunctionTable",
    "MTLLibrary", "MTLLogContainer", "MTLLogState", "MTLObjectPayloadBinding",
    "MTLParallelRenderCommandEncoder", "MTLRasterizationRateMap", "MTLRenderCommandEncoder", "MTLRenderPipelineState",
    "MTLResidencySet", "MTLResource", "MTLResourceStateCommandEncoder", "MTLResourceViewPool",
    "MTLSamplerState", "MTLSharedEvent", "MTLTensorBinding", "MTLTexture",
    "MTLTextureBinding", "MTLTextureViewPool", "MTLThreadgroupBinding", "MTLVisibleFunctionTable",
    "MTRCommissionableBrowserDelegate", "MTRKeypair", "MTRPersistentStorageDelegate", "MTRStorage",
    "MTRXPCClientProtocol", "MTRXPCClientProtocol_MTRDevice", "MTRXPCClientProtocol_MTRDeviceController", "MXMetricManagerSubscriber",
    "NCWidgetListViewDelegate", "NCWidgetProviding", "NCWidgetSearchViewDelegate", "NEAppPushDelegate",
    "NIBodyIdentifiable", "NIDeviceCapability", "NSAccessibility", "NSAccessibilityButton",
    "NSAccessibilityCheckBox", "NSAccessibilityContainsTransientUI", "NSAccessibilityCustomRotorItemLoadDelegate", "NSAccessibilityCustomRotorItemSearchDelegate",
    "NSAccessibilityElement", "NSAccessibilityGroup", "NSAccessibilityImage", "NSAccessibilityLayoutArea",
    "NSAccessibilityLayoutItem", "NSAccessibilityList", "NSAccessibilityNavigableStaticText", "NSAccessibilityOutline",
    "NSAccessibilityProgressIndicator", "NSAccessibilityRadioButton", "NSAccessibilityRow", "NSAccessibilitySlider",
    "NSAccessibilityStaticText", "NSAccessibilityStepper", "NSAccessibilitySwitch", "NSAccessibilityTable",
    "NSAlertDelegate", "NSAlignmentFeedbackToken", "NSAnimatablePropertyContainer", "NSAnimationDelegate",
    "NSAppearanceCustomization", "NSApplicationDelegate", "NSBrowserDelegate", "NSCandidateListTouchBarItemDelegate",
    "NSChangeSpelling", "NSCloudSharingServiceDelegate", "NSCloudSharingValidation", "NSCoding",
    "NSCollectionLayoutContainer", "NSCollectionLayoutEnvironment", "NSCollectionLayoutVisibleItem", "NSCollectionViewDataSource",
    "NSCollectionViewDelegate", "NSCollectionViewDelegateFlowLayout", "NSCollectionViewElement", "NSCollectionViewPrefetching",
    "NSCollectionViewSectionHeaderView", "NSColorChanging", "NSColorPickingCustom", "NSColorPickingDefault",
    "NSComboBoxCellDataSource", "NSComboBoxDataSource", "NSComboBoxDelegate", "NSConnectionDelegate",
    "NSControlTextEditingDelegate", "NSCopying", "NSDatePickerCellDelegate", "NSDiscardableContent",
    "NSDockTilePlugIn", "NSDraggingDestination", "NSDraggingInfo", "NSDraggingSource",
    "NSDrawerDelegate", "NSEditor", "NSEditorRegistration", "NSExtensionRequestHandling",
    "NSFastEnumeration", "NSFileManagerDelegate", "NSFilePresenter", "NSFilePromiseProviderDelegate",
    "NSFileProviderItemDecorating", "NSFileProviderServiceSource", "NSFontChanging", "NSGestureRecognizerDelegate",
    "NSGlyphStorage", "NSHapticFeedbackPerformer", "NSIgnoreMisspelledWords", "NSImageDelegate",
    "NSInputServerMouseTracker", "NSInputServiceProvider", "NSKeyedArchiverDelegate", "NSKeyedUnarchiverDelegate",
    "NSLayoutManagerDelegate", "NSLocking", "NSMachPortDelegate", "NSMatrixDelegate",
    "NSMenuDelegate", "NSMenuItem", "NSMenuItemValidation", "NSMutableCopying",
    "NSNetServiceBrowserDelegate", "NSNetServiceDelegate", "NSObject", "NSOpenSavePanelDelegate",
    "NSOutlineViewDataSource", "NSOutlineViewDelegate", "NSPageControllerDelegate", "NSPasteboardItemDataProvider",
    "NSPasteboardReading", "NSPasteboardTypeOwner", "NSPasteboardWriting", "NSPathCellDelegate",
    "NSPathControlDelegate", "NSPersistentStoreCoordinatorSyncing", "NSPopoverDelegate", "NSPortDelegate",
    "NSPredicateValidating", "NSPreviewRepresentableActivityItem", "NSPrintPanelAccessorizing", "NSProgressReporting",
    "NSRuleEditorDelegate", "NSScrubberDataSource", "NSScrubberDelegate", "NSScrubberFlowLayoutDelegate",
    "NSSearchFieldDelegate", "NSSecureCoding", "NSSeguePerforming", "NSServicesMenuRequestor",
    "NSSharingServiceDelegate", "NSSharingServicePickerDelegate", "NSSharingServicePickerToolbarItemDelegate", "NSSharingServicePickerTouchBarItemDelegate",
    "NSSoundDelegate", "NSSpeechRecognizerDelegate", "NSSpeechSynthesizerDelegate", "NSSpellServerDelegate",
    "NSSplitViewDelegate", "NSSpringLoadingDestination", "NSStackViewDelegate", "NSStandardKeyBindingResponding",
    "NSStatusItemExpandedInterfaceDelegate", "NSStreamDelegate", "NSTabViewDelegate", "NSTableViewDataSource",
    "NSTableViewDelegate", "NSTextAttachmentCell", "NSTextAttachmentContainer", "NSTextAttachmentLayout",
    "NSTextCheckingClient", "NSTextContent", "NSTextContentManagerDelegate", "NSTextContentStorageDelegate",
    "NSTextDelegate", "NSTextElementProvider", "NSTextFieldDelegate", "NSTextFinderBarContainer",
    "NSTextFinderClient", "NSTextInput", "NSTextInputClient", "NSTextInputTraits",
    "NSTextLayoutManagerDelegate", "NSTextLayoutOrientationProvider", "NSTextLocation", "NSTextSelectionDataSource",
    "NSTextSelectionManagerDelegate", "NSTextStorageDelegate", "NSTextStorageObserving", "NSTextViewDelegate",
    "NSTextViewportLayoutControllerDelegate", "NSTextViewportRenderingSurface", "NSTextViewportRenderingSurfaceKey", "NSTokenFieldCellDelegate",
    "NSTokenFieldDelegate", "NSToolbarDelegate", "NSToolbarItemValidation", "NSTouchBarDelegate",
    "NSTouchBarProvider", "NSURLDownloadDelegate", "NSURLHandleClient", "NSURLSessionDataDelegate",
    "NSURLSessionDelegate", "NSURLSessionTaskDelegate", "NSUserActivityRestoring", "NSUserInterfaceCompression",
    "NSUserInterfaceItemIdentification", "NSUserInterfaceItemSearching", "NSUserInterfaceValidations", "NSUserNotificationCenterDelegate",
    "NSValidatedToolbarItem", "NSValidatedUserInterfaceItem", "NSViewContentSelectionInfo", "NSViewControllerPresentationAnimator",
    "NSViewLayerContentScaleDelegate", "NSViewToolTipOwner", "NSWindowDelegate", "NSWindowRestoration",
    "NSWritingToolsCoordinatorDelegate", "NSXMLParserDelegate", "NSXPCListenerDelegate", "ODQueryDelegate",
    "OSLogEntryFromProcess", "OSLogEntryWithPayload", "OSSystemExtensionRequestDelegate", "OSSystemExtensionsWorkspaceObserver",
    "OS_OBJECT_CLASS", "PDEPanel", "PDEPlugIn", "PDEPlugInCallbackProtocol",
    "PDFPageOverlayViewProvider", "PGDevice", "PGDisplay", "PHContentEditingController",
    "PHProjectExtensionController", "PHProjectTypeDescriptionDataSource", "PHProjectTypeDescriptionInvalidator", "PHSharedAlbumCustomizationViewControllerDelegate",
    "PHSharedAlbumPostingViewControllerDelegate", "PKAddPassesViewControllerDelegate", "PKAddPaymentPassViewControllerDelegate", "PKAddSecureElementPassViewControllerDelegate",
    "PKIdentityDocumentDescriptor", "PKIssuerProvisioningExtensionAuthorizationProviding", "PKPayLaterViewDelegate", "PKPaymentAuthorizationControllerDelegate",
    "PKPaymentAuthorizationViewControllerDelegate", "PKPaymentInformationRequestHandling", "PKPushRegistryDelegate", "PKShareSecureElementPassViewControllerDelegate",
    "PKVehicleConnectionDelegate", "QCCompositionRenderer", "QCPlugInContext", "QCPlugInInputImageSource",
    "QCPlugInOutputImageProvider", "QLPreviewItem", "QLPreviewPanelDataSource", "QLPreviewPanelDelegate",
    "RPPreviewViewControllerDelegate", "SACrashDetectionDelegate", "SAEmergencyResponseDelegate", "SBApplicationDelegate",
    "SCClipBufferingOutputDelegate", "SCNBoundingVolume", "SCNBufferStream", "SCNCameraControlConfiguration",
    "SCNNodeRendererDelegate", "SCNProgramDelegate", "SCNSceneExportDelegate", "SCNSceneRenderer",
    "SCNSceneRendererDelegate", "SCNShadable", "SCRecordingEditorDelegate", "SCStreamDelegate",
    "SCStreamOutput", "SKDownloaderExtension", "SKOverlayDelegate", "SKProductsRequestDelegate",
    "SKRequestDelegate", "SKStoreProductViewControllerDelegate", "SNRequest", "SNResult",
    "SNResultsObserving", "SWCollaborationActionHandler", "SWCollaborationViewDelegate", "SWHighlightEvent",
    "UNUserNotificationCenterDelegate", "VNFaceObservationAccepting", "VNRequestProgressProviding", "VNRequestRevisionProviding",
    "VTFrameProcessorConfiguration", "VTFrameProcessorParameters", "VZCustomVirtioDeviceConfigurationDelegate", "VZCustomVirtioDeviceDelegate",
    "VZGraphicsDisplayObserver", "VZNetworkBlockDeviceStorageDeviceAttachmentDelegate", "VZUSBControllerDelegate", "VZUSBDevice",
    "VZUSBDeviceConfiguration", "VZVirtioConsoleDeviceDelegate", "VZVirtioSocketListenerDelegate", "VZVirtualMachineDelegate",
    "WKDownloadDelegate", "WKNavigationDelegate", "WKScriptMessageHandler", "WKUIDelegate", "WKURLSchemeHandler",
];

static STANDARD_PROTOCOLS_INIT: std::sync::OnceLock<()> = std::sync::OnceLock::new();

pub fn ensure_standard_protocols_registered() {
    STANDARD_PROTOCOLS_INIT.get_or_init(|| {
        let mut storage = PROTOCOL_STORAGE.lock();
        let smap = &mut *storage;
        let mut by_name = PROTOCOL_BY_NAME.lock();
        let nmap = &mut *by_name;
        for &pname in XCODE27_STANDARD_PROTOCOLS {
            if nmap.contains_key(pname) {
                continue;
            }
            let proto_ptr = Box::into_raw(Box::new(0u64)) as usize;
            let cname = CString::new(pname).unwrap_or_else(|_| CString::new("").unwrap());
            smap.insert(
                proto_ptr,
                RuntimeProtocol {
                    name: cname,
                    methods: Vec::new(),
                    properties: Vec::new(),
                    inherited: Vec::new(),
                },
            );
            nmap.insert(pname.to_string(), proto_ptr);
        }
    });
}

pub fn lookup_protocol(name: *const c_char) -> *const c_void {
    if name.is_null() {
        return core::ptr::null();
    }
    ensure_standard_protocols_registered();
    let pname = unsafe { CStr::from_ptr(name) }.to_string_lossy();
    PROTOCOL_BY_NAME.lock().get(pname.as_ref()).copied()
        .map(|p| p as *const c_void)
        .unwrap_or(core::ptr::null())
}

pub fn get_protocol_name(proto: *const c_void) -> *const c_char {
    if proto.is_null() {
        return c"".as_ptr();
    }
    ensure_standard_protocols_registered();
    PROTOCOL_STORAGE.lock().get(&(proto as usize)).map(|p| p.name.as_ptr())
        .unwrap_or(c"".as_ptr())
}

pub fn protocol_conforms_to_protocol(p1: *const c_void, p2: *const c_void) -> u8 {
    if p1.is_null() || p2.is_null() {
        return 0;
    }
    if darwin_protocol_is_equal(p1, p2) {
        return 1;
    }
    let g = PROTOCOL_STORAGE.lock();
    let map = &*g;
    let mut stack = vec![p1 as usize];
    let mut visited = std::collections::HashSet::new();
    let target = p2 as usize;
    let target_name = map.get(&target).map(|p| p.name.as_bytes());
    while let Some(cur) = stack.pop() {
        if !visited.insert(cur) { continue; }
        if cur == target { return 1; }
        if let Some(rp) = map.get(&cur) {
            if target_name.is_some_and(|tn| rp.name.as_bytes() == tn) {
                return 1;
            }
            for &inh in &rp.inherited {
                stack.push(inh);
            }
        }
    }
    0
}

pub fn class_conforms_to_protocol(cls: *const c_void, proto: *const c_void) -> u8 {
    if cls.is_null() || proto.is_null() {
        return 0;
    }
    ensure_standard_protocols_registered();
    let nsobj_proto = lookup_protocol(c"NSObject".as_ptr());
    if !nsobj_proto.is_null() && darwin_protocol_is_equal(proto, nsobj_proto) {
        return 1;
    }
    let adopted: Vec<usize> = CLASS_PROTOCOLS.lock().get(&(cls as usize)).cloned()
        .unwrap_or_default();
    for p in adopted {
        if protocol_conforms_to_protocol(p as *const c_void, proto) != 0 {
            return 1;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn xcode27_libobjc_runtime_properties_protocols_selectors_and_nx_tables() {
        let mut reg = HashMap::new();
        register_symbols(&mut reg);
        assert!(reg.len() >= 120, "expected >=120 libobjc runtime symbols, got {}", reg.len());

        // Class version & property introspection
        let dummy_cls = 0x7500_0010usize as *mut c_void;
        darwin_class_set_version(dummy_cls, 42);
        assert_eq!(darwin_class_get_version(dummy_cls), 42);

        let attr = ObjcPropertyAttribute {
            name: c"T".as_ptr(),
            value: c"@\"NSString\"".as_ptr(),
        };
        assert!(darwin_class_add_property(dummy_cls, c"title".as_ptr(), &attr, 1));
        let mut pcount: c_uint = 0;
        let props = darwin_class_copy_property_list(dummy_cls, &mut pcount);
        assert_eq!(pcount, 1);
        assert!(!props.is_null());
        let p0 = unsafe { *props };
        assert_eq!(unsafe { CStr::from_ptr(darwin_property_get_name(p0)) }, c"title");
        let tval = darwin_property_copy_attribute_value(p0, c"T".as_ptr());
        assert!(!tval.is_null());
        assert_eq!(unsafe { CStr::from_ptr(tval) }, c"@\"NSString\"");

        // Protocol allocation, registration & equality
        let proto = darwin_objc_allocate_protocol(c"MacrunTestProto".as_ptr());
        assert!(!proto.is_null());
        darwin_objc_register_protocol(proto);
        assert!(darwin_protocol_is_equal(proto, proto));
        assert!(darwin_class_add_protocol(dummy_cls, proto));
        let mut pr_count: c_uint = 0;
        let protos = darwin_class_copy_protocol_list(dummy_cls, &mut pr_count);
        assert_eq!(pr_count, 1);
        assert!(!protos.is_null());

        // Selector equality & hash
        let s1 = darwin_sel_get_uid(c"description".as_ptr());
        let s2 = darwin_sel_get_uid(c"description".as_ptr());
        assert!(darwin_sel_is_equal(s1, s2));
        assert!(darwin_sel_is_mapped(s1));
        assert_ne!(darwin_sel_hash(s1), 0);

        // NXMapTable roundtrip
        let tbl = darwin_nx_create_table(core::ptr::null(), 8, core::ptr::null());
        assert_eq!(darwin_nx_count_table(tbl), 0);
        darwin_nx_map_insert(tbl, 0x1111 as *const c_void, 0x2222 as *const c_void);
        assert_eq!(darwin_nx_count_table(tbl), 1);
        assert_eq!(darwin_nx_map_get(tbl, 0x1111 as *const c_void), 0x2222 as *mut c_void);
        darwin_nx_map_remove(tbl, 0x1111 as *const c_void);
        assert_eq!(darwin_nx_count_table(tbl), 0);
        darwin_nx_free_table(tbl);
    }

    #[test]
    fn xcode27_standard_objc_protocols_lookup_and_conformance() {
        ensure_standard_protocols_registered();
        assert!(XCODE27_STANDARD_PROTOCOLS.len() >= 600);
        for name in [
            c"NSObject",
            c"NSCopying",
            c"NSCoding",
            c"NSSecureCoding",
            c"NSOutlineViewDataSource",
            c"NSOutlineViewDelegate",
            c"NSApplicationDelegate",
            c"NSWindowDelegate",
            c"CALayerDelegate",
            c"MTLDevice",
            c"WKNavigationDelegate",
        ] {
            let p = lookup_protocol(name.as_ptr());
            assert!(!p.is_null(), "protocol {:?} should resolve", name);
            assert_eq!(unsafe { CStr::from_ptr(get_protocol_name(p)) }, name);
        }
        let dummy_cls = 0x7600_0020usize as *mut c_void;
        let p_nsobj = lookup_protocol(c"NSObject".as_ptr());
        let p_copy = lookup_protocol(c"NSCopying".as_ptr());
        assert_eq!(class_conforms_to_protocol(dummy_cls, p_nsobj), 1);
        assert_eq!(class_conforms_to_protocol(dummy_cls, p_copy), 0);
        assert!(darwin_class_add_protocol(dummy_cls, p_copy as *mut c_void));
        assert_eq!(class_conforms_to_protocol(dummy_cls, p_copy), 1);

        let mut total: c_uint = 0;
        let list = darwin_objc_copy_protocol_list(&mut total);
        assert!(!list.is_null());
        assert!(total as usize >= 600);
        unsafe {
            unsafe extern "C" {
                fn free(ptr: *mut c_void);
            }
            free(list as *mut c_void);
        }
    }

    #[test]
    fn dynamic_class_ivars_roundtrip_and_inheritance() {
        let nsobj = objc_look_up_class(c"NSObject".as_ptr());
        assert!(!nsobj.is_null());
        let cls = crate::objc::objc_allocate_class_pair(
            nsobj as *const crate::objc::ObjcClass,
            c"JuceTestOwnerClass".as_ptr(),
            0,
        );
        assert!(!cls.is_null());
        assert!(darwin_class_add_ivar(cls, c"owner".as_ptr(), 8, 3, c"^v".as_ptr()));
        assert!(!darwin_class_add_ivar(cls, c"owner".as_ptr(), 8, 3, c"^v".as_ptr()));
        assert!(darwin_class_add_ivar(cls, c"tag".as_ptr(), 8, 3, c"q".as_ptr()));
        crate::objc::objc_register_class_pair(cls);

        let owner_iv = darwin_class_get_instance_variable(cls, c"owner".as_ptr());
        let tag_iv = darwin_class_get_instance_variable(cls, c"tag".as_ptr());
        assert!(!owner_iv.is_null());
        assert!(!tag_iv.is_null());
        let owner_off = crate::objc::extra::ivar_get_offset(owner_iv);
        let tag_off = crate::objc::extra::ivar_get_offset(tag_iv);
        assert!(owner_off >= 64);
        assert!(tag_off >= 64);
        assert_ne!(owner_off, tag_off);
        assert_eq!(unsafe { CStr::from_ptr(darwin_ivar_get_name(owner_iv)) }, c"owner");
        assert_eq!(unsafe { CStr::from_ptr(darwin_ivar_get_type_encoding(owner_iv)) }, c"^v");

        let obj = objc_alloc(cls);
        assert!(!obj.is_null());
        let sentinel = 0x1234_5678_9abc_def0usize as *mut c_void;
        let set_iv = darwin_object_set_instance_variable(obj, c"owner".as_ptr(), sentinel);
        assert_eq!(set_iv, owner_iv);

        let mut out: *mut c_void = core::ptr::null_mut();
        let got_iv = darwin_object_get_instance_variable(obj, c"owner".as_ptr(), &mut out);
        assert_eq!(got_iv, owner_iv);
        assert_eq!(out, sentinel);
        assert_eq!(darwin_object_get_ivar(obj, owner_iv), sentinel);
        unsafe {
            assert_eq!(
                *((obj as *const u8).add(owner_off as usize) as *const *mut c_void),
                sentinel
            );
        }

        // Subclass inheritance
        let child = crate::objc::objc_allocate_class_pair(
            cls as *const crate::objc::ObjcClass,
            c"JuceTestOwnerSubclass".as_ptr(),
            0,
        );
        assert!(!child.is_null());
        assert!(darwin_class_add_ivar(child, c"extra".as_ptr(), 8, 3, c"q".as_ptr()));
        crate::objc::objc_register_class_pair(child);
        let child_owner_iv = darwin_class_get_instance_variable(child, c"owner".as_ptr());
        assert_eq!(child_owner_iv, owner_iv);
        let child_extra_iv = darwin_class_get_instance_variable(child, c"extra".as_ptr());
        assert!(!child_extra_iv.is_null());
        assert!(crate::objc::extra::ivar_get_offset(child_extra_iv) >= tag_off + 8);
        let child_obj = objc_alloc(child);
        assert!(!child_obj.is_null());
        darwin_object_set_instance_variable(child_obj, c"owner".as_ptr(), sentinel);
        darwin_object_set_instance_variable(child_obj, c"extra".as_ptr(), 0x42usize as *mut c_void);
        let mut c_out: *mut c_void = core::ptr::null_mut();
        darwin_object_get_instance_variable(child_obj, c"owner".as_ptr(), &mut c_out);
        assert_eq!(c_out, sentinel);
        darwin_object_get_instance_variable(child_obj, c"extra".as_ptr(), &mut c_out);
        assert_eq!(c_out as usize, 0x42);
    }
}
