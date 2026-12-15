use super::*;

pub const GSS_S_COMPLETE: u32 = 0;
pub const GSS_S_FAILURE: u32 = 13 << 16;

#[repr(C)]
pub struct GssOidDesc {
    pub length: u32,
    pub elements: *const u8,
}

unsafe impl Sync for GssOidDesc {}
unsafe impl Send for GssOidDesc {}

#[repr(C)]
pub struct GssOidSetDesc {
    pub count: usize,
    pub elements: *mut GssOidDesc,
}

pub(super) struct OwnedOidSet {
    pub(super) oids: Vec<GssOidDesc>,
    pub(super) bytes: Vec<Vec<u8>>,
}

pub(super) fn gss_owned_oid_sets() -> &'static Mutex<HashMap<usize, OwnedOidSet>> {
    pub(super) static SETS: OnceLock<Mutex<HashMap<usize, OwnedOidSet>>> = OnceLock::new();
    SETS.get_or_init(|| Mutex::new(HashMap::new()))
}

#[repr(C)]
pub struct GssBufferDesc {
    pub length: usize,
    pub value: *mut c_void,
}

pub(super) static GSS_C_NT_HOSTBASED_SERVICE_OID_BYTES: [u8; 10] =
    [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 0x01, 0x02, 0x01, 0x04];

pub(super) static GSS_C_NT_HOSTBASED_SERVICE_OID_DESC: GssOidDesc = GssOidDesc {
    length: 10,
    elements: GSS_C_NT_HOSTBASED_SERVICE_OID_BYTES.as_ptr(),
};

pub(super) fn gss_owned_buffers() -> &'static Mutex<HashSet<usize>> {
    pub(super) static OWNED: OnceLock<Mutex<HashSet<usize>>> = OnceLock::new();
    OWNED.get_or_init(|| Mutex::new(HashSet::new()))
}

pub(super) unsafe fn set_minor_zero(minor_status: *mut u32) {
    if !minor_status.is_null() {
        unsafe { *minor_status = 0 };
    }
}

pub(super) fn gss_owned_names() -> &'static Mutex<HashMap<usize, Vec<u8>>> {
    static NAMES: OnceLock<Mutex<HashMap<usize, Vec<u8>>>> = OnceLock::new();
    NAMES.get_or_init(|| Mutex::new(HashMap::new()))
}

pub extern "C" fn darwin_gss_import_name(
    minor_status: *mut u32,
    input_name_buffer: *const GssBufferDesc,
    _input_name_type: *const GssOidDesc,
    output_name: *mut *mut c_void,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if input_name_buffer.is_null() || output_name.is_null() {
        return GSS_S_FAILURE;
    }
    let buf = unsafe { &*input_name_buffer };
    if buf.value.is_null() || buf.length == 0 {
        unsafe { *output_name = core::ptr::null_mut() };
        return GSS_S_FAILURE;
    }
    let raw = unsafe { core::slice::from_raw_parts(buf.value as *const u8, buf.length) }.to_vec();
    let boxed = Box::into_raw(Box::new(raw.clone())) as *mut c_void;
    gss_owned_names().lock().unwrap().insert(boxed as usize, raw);
    unsafe { *output_name = boxed };
    GSS_S_COMPLETE
}

pub extern "C" fn darwin_gss_compare_name(
    minor_status: *mut u32,
    name1: *const c_void,
    name2: *const c_void,
    name_equal: *mut c_int,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    let eq = if name1 == name2 && !name1.is_null() {
        1
    } else {
        let map = gss_owned_names().lock().unwrap();
        match (map.get(&(name1 as usize)), map.get(&(name2 as usize))) {
            (Some(a), Some(b)) if a == b => 1,
            _ => 0,
        }
    };
    if !name_equal.is_null() {
        unsafe { *name_equal = eq };
    }
    GSS_S_COMPLETE
}

pub extern "C" fn darwin_gss_indicate_mechs(
    minor_status: *mut u32,
    mech_set: *mut *mut GssOidSetDesc,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if mech_set.is_null() {
        return GSS_S_FAILURE;
    }
    // Kerberos 5 OID: 1.2.840.113554.1.2.2
    let krb5_oid: Vec<u8> = vec![0x2a, 0x86, 0x48, 0x86, 0xf7, 0x12, 0x01, 0x02, 0x02];
    let mut owned = OwnedOidSet {
        oids: Vec::new(),
        bytes: vec![krb5_oid],
    };
    let desc = GssOidDesc {
        length: owned.bytes[0].len() as u32,
        elements: owned.bytes[0].as_ptr(),
    };
    owned.oids.push(desc);
    let set = Box::into_raw(Box::new(GssOidSetDesc {
        count: owned.oids.len(),
        elements: owned.oids.as_mut_ptr(),
    }));
    gss_owned_oid_sets().lock().unwrap().insert(set as usize, owned);
    unsafe { *mech_set = set };
    GSS_S_COMPLETE
}

pub extern "C" fn darwin_gss_acquire_cred(
    minor_status: *mut u32,
    _desired_name: *const c_void,
    _time_req: u32,
    _desired_mechs: *const c_void,
    _cred_usage: c_int,
    output_cred_handle: *mut *mut c_void,
    actual_mechs: *mut *mut c_void,
    time_rec: *mut u32,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !output_cred_handle.is_null() {
        unsafe { *output_cred_handle = core::ptr::null_mut() };
    }
    if !actual_mechs.is_null() {
        unsafe { *actual_mechs = core::ptr::null_mut() };
    }
    if !time_rec.is_null() {
        unsafe { *time_rec = 0 };
    }
    GSS_S_FAILURE
}

#[allow(clippy::too_many_arguments)]
pub extern "C" fn darwin_gss_init_sec_context(
    minor_status: *mut u32,
    _claimant_cred_handle: *const c_void,
    context_handle: *mut *mut c_void,
    _target_name: *const c_void,
    _mech_type: *const c_void,
    _req_flags: u32,
    _time_req: u32,
    _input_chan_bindings: *const c_void,
    _input_token: *const GssBufferDesc,
    actual_mech_type: *mut *mut c_void,
    output_token: *mut GssBufferDesc,
    ret_flags: *mut u32,
    time_rec: *mut u32,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !context_handle.is_null() {
        unsafe { *context_handle = core::ptr::null_mut() };
    }
    if !actual_mech_type.is_null() {
        unsafe { *actual_mech_type = core::ptr::null_mut() };
    }
    if !output_token.is_null() {
        unsafe {
            (*output_token).length = 0;
            (*output_token).value = core::ptr::null_mut();
        }
    }
    if !ret_flags.is_null() {
        unsafe { *ret_flags = 0 };
    }
    if !time_rec.is_null() {
        unsafe { *time_rec = 0 };
    }
    GSS_S_FAILURE
}

pub extern "C" fn darwin_gss_delete_sec_context(
    minor_status: *mut u32,
    context_handle: *mut *mut c_void,
    output_token: *mut GssBufferDesc,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !context_handle.is_null() {
        unsafe { *context_handle = core::ptr::null_mut() };
    }
    if !output_token.is_null() {
        unsafe {
            (*output_token).length = 0;
            (*output_token).value = core::ptr::null_mut();
        }
    }
    GSS_S_COMPLETE
}

pub extern "C" fn darwin_gss_display_status(
    minor_status: *mut u32,
    _status_value: u32,
    _status_type: c_int,
    _mech_type: *const c_void,
    message_context: *mut u32,
    status_string: *mut GssBufferDesc,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !message_context.is_null() {
        unsafe { *message_context = 0 };
    }
    if !status_string.is_null() {
        let msg = b"GSS unavailable\0";
        let ptr = unsafe { crate::malloc(msg.len()) as *mut u8 };
        if ptr.is_null() {
            unsafe {
                (*status_string).length = 0;
                (*status_string).value = core::ptr::null_mut();
            }
        } else {
            unsafe {
                core::ptr::copy_nonoverlapping(msg.as_ptr(), ptr, msg.len());
                (*status_string).length = msg.len() - 1;
                (*status_string).value = ptr as *mut c_void;
            }
            gss_owned_buffers().lock().unwrap().insert(ptr as usize);
        }
    }
    GSS_S_COMPLETE
}

pub extern "C" fn darwin_gss_release_buffer(
    minor_status: *mut u32,
    buffer: *mut GssBufferDesc,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !buffer.is_null() {
        let val = unsafe { (*buffer).value };
        if !val.is_null() && gss_owned_buffers().lock().unwrap().remove(&(val as usize)) {
            unsafe { crate::free(val) };
        }
        unsafe {
            (*buffer).length = 0;
            (*buffer).value = core::ptr::null_mut();
        }
    }
    GSS_S_COMPLETE
}

pub extern "C" fn darwin_gss_release_cred(
    minor_status: *mut u32,
    cred_handle: *mut *mut c_void,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !cred_handle.is_null() {
        unsafe { *cred_handle = core::ptr::null_mut() };
    }
    GSS_S_COMPLETE
}

pub extern "C" fn darwin_gss_release_name(
    minor_status: *mut u32,
    input_name: *mut *mut c_void,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !input_name.is_null() {
        unsafe { *input_name = core::ptr::null_mut() };
    }
    GSS_S_COMPLETE
}

pub extern "C" fn darwin_gss_create_empty_oid_set(
    minor_status: *mut u32,
    oid_set: *mut *mut c_void,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if oid_set.is_null() {
        return GSS_S_FAILURE;
    }
    let set_ptr = Box::into_raw(Box::new(GssOidSetDesc {
        count: 0,
        elements: core::ptr::null_mut(),
    }));
    gss_owned_oid_sets().lock().unwrap().insert(
        set_ptr as usize,
        OwnedOidSet {
            oids: Vec::new(),
            bytes: Vec::new(),
        },
    );
    unsafe { *oid_set = set_ptr as *mut c_void };
    GSS_S_COMPLETE
}

pub extern "C" fn darwin_gss_add_oid_set_member(
    minor_status: *mut u32,
    member_oid: *const GssOidDesc,
    oid_set: *mut *mut c_void,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if member_oid.is_null() || oid_set.is_null() {
        return GSS_S_FAILURE;
    }
    let set_ptr = unsafe { *oid_set } as *mut GssOidSetDesc;
    if set_ptr.is_null() {
        return GSS_S_FAILURE;
    }
    let oid = unsafe { &*member_oid };
    let len = oid.length as usize;
    let copied_bytes = if !oid.elements.is_null() && len > 0 && len <= 4096 {
        unsafe { core::slice::from_raw_parts(oid.elements, len) }.to_vec()
    } else {
        Vec::new()
    };
    let mut guard = gss_owned_oid_sets().lock().unwrap();
    let Some(owned) = guard.get_mut(&(set_ptr as usize)) else {
        return GSS_S_FAILURE;
    };
    let elem_ptr = if copied_bytes.is_empty() {
        core::ptr::null()
    } else {
        copied_bytes.as_ptr()
    };
    let elem_len = copied_bytes.len() as u32;
    owned.bytes.push(copied_bytes);
    owned.oids.push(GssOidDesc {
        length: elem_len,
        elements: elem_ptr,
    });
    unsafe {
        (*set_ptr).count = owned.oids.len();
        (*set_ptr).elements = owned.oids.as_mut_ptr();
    }
    GSS_S_COMPLETE
}

pub extern "C" fn darwin_gss_release_oid_set(
    minor_status: *mut u32,
    set: *mut *mut c_void,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !set.is_null() {
        let set_ptr = unsafe { *set } as *mut GssOidSetDesc;
        if !set_ptr.is_null() {
            if gss_owned_oid_sets()
                .lock()
                .unwrap()
                .remove(&(set_ptr as usize))
                .is_some()
            {
                unsafe { drop(Box::from_raw(set_ptr)) };
            }
            unsafe { *set = core::ptr::null_mut() };
        }
    }
    GSS_S_COMPLETE
}

pub extern "C" fn darwin_gss_inquire_cred(
    minor_status: *mut u32,
    _cred_handle: *const c_void,
    name: *mut *mut c_void,
    lifetime: *mut u32,
    cred_usage: *mut c_int,
    mechanisms: *mut *mut c_void,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    if !name.is_null() {
        unsafe { *name = core::ptr::null_mut() };
    }
    if !lifetime.is_null() {
        unsafe { *lifetime = 0 };
    }
    if !cred_usage.is_null() {
        unsafe { *cred_usage = 0 };
    }
    if !mechanisms.is_null() {
        unsafe { *mechanisms = core::ptr::null_mut() };
    }
    GSS_S_FAILURE
}

pub extern "C" fn darwin_gss_display_name(
    minor_status: *mut u32,
    input_name: *const c_void,
    output_name_buffer: *mut GssBufferDesc,
    output_name_type: *mut *mut c_void,
) -> u32 {
    unsafe { set_minor_zero(minor_status) };
    let name_bytes = gss_owned_names()
        .lock()
        .unwrap()
        .get(&(input_name as usize))
        .cloned();
    let Some(bytes) = name_bytes else {
        if !output_name_buffer.is_null() {
            unsafe {
                (*output_name_buffer).length = 0;
                (*output_name_buffer).value = core::ptr::null_mut();
            }
        }
        if !output_name_type.is_null() {
            unsafe { *output_name_type = core::ptr::null_mut() };
        }
        return GSS_S_FAILURE;
    };
    if !output_name_buffer.is_null() {
        let mut boxed = bytes.clone().into_boxed_slice();
        let ptr = boxed.as_mut_ptr() as *mut c_void;
        let len = boxed.len();
        core::mem::forget(boxed);
        gss_owned_buffers().lock().unwrap().insert(ptr as usize);
        unsafe {
            (*output_name_buffer).length = len;
            (*output_name_buffer).value = ptr;
        }
    }
    if !output_name_type.is_null() {
        unsafe {
            *output_name_type = (&raw const GSS_C_NT_HOSTBASED_SERVICE_OID_DESC) as *mut c_void;
        }
    }
    GSS_S_COMPLETE
}
