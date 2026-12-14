use super::*;

#[derive(Clone, Debug)]
pub(super) enum ArchivedVal {
    Obj(usize),
    Bool(bool),
    Int(i64),
    Double(f64),
    Bytes(Vec<u8>),
}

#[derive(Clone, Debug)]
pub(super) enum ArchivedNode {
    Null,
    String(String),
    Int(i64),
    Double(f64),
    Bool(bool),
    Data(Vec<u8>),
    Array(Vec<usize>),
    Set(Vec<usize>),
    Dict(Vec<(usize, usize)>),
    Custom {
        class_ptr: usize,
        fields: HashMap<String, ArchivedVal>,
    },
}

#[derive(Clone, Debug)]
pub(super) struct KeyedArchive {
    pub(super) root: usize,
    pub(super) nodes: Vec<ArchivedNode>,
}

pub(super) struct ActiveArchiver {
    pub(super) nodes: Vec<ArchivedNode>,
    /// Stack of node indices currently being encoded by `encodeWithCoder:`.
    pub(super) stack: Vec<usize>,
    /// Memo map: guest_ptr -> node_id (prevents cycles and preserves shared refs).
    pub(super) seen: HashMap<usize, usize>,
}

pub(super) struct ActiveUnarchiver {
    pub(super) archive: KeyedArchive,
    /// Stack of node indices currently being decoded by `initWithCoder:`.
    pub(super) stack: Vec<usize>,
    /// Memo map: node_id -> decoded guest_ptr.
    pub(super) decoded: HashMap<usize, usize>,
}

pub(super) static KEYED_ARCHIVES: crate::StateMap<u64, KeyedArchive> = crate::StateMap::new();
pub(super) static NEXT_ARCHIVE_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
pub(super) static ACTIVE_ARCHIVERS: crate::StateMap<usize, ActiveArchiver> = crate::StateMap::new();
pub(super) static ACTIVE_UNARCHIVERS: crate::StateMap<usize, ActiveUnarchiver> = crate::StateMap::new();
pub(super) const KEYED_ARCHIVE_MAGIC: &[u8; 8] = b"MKAR\x00\x01\x00\x00";

pub(super) fn keyed_archiver_encode_node(archiver_ptr: usize, obj: *mut c_void) -> usize {
    if obj.is_null() {
        let mut g = ACTIVE_ARCHIVERS.lock();
        let st = g.get_mut(&archiver_ptr).unwrap();
        let id = st.nodes.len();
        st.nodes.push(ArchivedNode::Null);
        return id;
    }
    let ptr = obj as usize;
    {
        let g = ACTIVE_ARCHIVERS.lock();
        if let Some(st) = g.get(&archiver_ptr) {
            if let Some(&existing) = st.seen.get(&ptr) {
                return existing;
            }
        }
    }
    // Check built-in CF/Foundation value types first.
    if let Some(s) = cf::read_cf_string(obj) {
        let mut g = ACTIVE_ARCHIVERS.lock();
        let st = g.get_mut(&archiver_ptr).unwrap();
        let id = st.nodes.len();
        st.nodes.push(ArchivedNode::String(s));
        st.seen.insert(ptr, id);
        return id;
    }
    let tid = cf::cf_get_type_id(obj);
    if tid == cf::cf_boolean_get_type_id() {
        let b = cf::cf_boolean_get_value(obj) != 0;
        let mut g = ACTIVE_ARCHIVERS.lock();
        let st = g.get_mut(&archiver_ptr).unwrap();
        let id = st.nodes.len();
        st.nodes.push(ArchivedNode::Bool(b));
        st.seen.insert(ptr, id);
        return id;
    }
    if tid == cf::cf_number_get_type_id() {
        let mut f: f64 = 0.0;
        let mut i: i64 = 0;
        let is_float = cf::cf_number_is_float_type(obj) != 0;
        let node = if is_float {
            let _ = cf::cf_number_get_value(obj, 13, (&raw mut f) as *mut c_void);
            ArchivedNode::Double(f)
        } else {
            let _ = cf::cf_number_get_value(obj, 4, (&raw mut i) as *mut c_void);
            ArchivedNode::Int(i)
        };
        let mut g = ACTIVE_ARCHIVERS.lock();
        let st = g.get_mut(&archiver_ptr).unwrap();
        let id = st.nodes.len();
        st.nodes.push(node);
        st.seen.insert(ptr, id);
        return id;
    }
    if tid == cf::cf_data_get_type_id() {
        let len = cf::cf_data_get_length(obj).max(0) as usize;
        let bytes = if len > 0 {
            let p = cf::cf_data_get_byte_ptr(obj);
            if p.is_null() { Vec::new() } else { unsafe { core::slice::from_raw_parts(p, len).to_vec() } }
        } else {
            Vec::new()
        };
        let mut g = ACTIVE_ARCHIVERS.lock();
        let st = g.get_mut(&archiver_ptr).unwrap();
        let id = st.nodes.len();
        st.nodes.push(ArchivedNode::Data(bytes));
        st.seen.insert(ptr, id);
        return id;
    }
    if tid == cf::cf_array_get_type_id() {
        let id = {
            let mut g = ACTIVE_ARCHIVERS.lock();
            let st = g.get_mut(&archiver_ptr).unwrap();
            let id = st.nodes.len();
            st.nodes.push(ArchivedNode::Array(Vec::new()));
            st.seen.insert(ptr, id);
            id
        };
        let n = cf::cf_array_get_count(obj).max(0);
        let mut elem_ids = Vec::with_capacity(n as usize);
        for i in 0..n {
            let v = cf::cf_array_get_value_at_index(obj, i) as *mut c_void;
            elem_ids.push(keyed_archiver_encode_node(archiver_ptr, v));
        }
        let mut g = ACTIVE_ARCHIVERS.lock();
        let st = g.get_mut(&archiver_ptr).unwrap();
        st.nodes[id] = ArchivedNode::Array(elem_ids);
        return id;
    }
    if tid == cf::cf_dictionary_get_type_id() {
        let id = {
            let mut g = ACTIVE_ARCHIVERS.lock();
            let st = g.get_mut(&archiver_ptr).unwrap();
            let id = st.nodes.len();
            st.nodes.push(ArchivedNode::Dict(Vec::new()));
            st.seen.insert(ptr, id);
            id
        };
        let n = cf::cf_dictionary_get_count(obj).max(0) as usize;
        let mut pairs = Vec::with_capacity(n);
        if n > 0 {
            let mut keys = vec![core::ptr::null::<c_void>(); n];
            let mut vals = vec![core::ptr::null::<c_void>(); n];
            cf::cf_dictionary_get_keys_and_values(obj, keys.as_mut_ptr(), vals.as_mut_ptr());
            for i in 0..n {
                let kid = keyed_archiver_encode_node(archiver_ptr, keys[i] as *mut c_void);
                let vid = keyed_archiver_encode_node(archiver_ptr, vals[i] as *mut c_void);
                pairs.push((kid, vid));
            }
        }
        let mut g = ACTIVE_ARCHIVERS.lock();
        let st = g.get_mut(&archiver_ptr).unwrap();
        st.nodes[id] = ArchivedNode::Dict(pairs);
        return id;
    }
    let set_items = MUTABLE_SETS.lock().get(&ptr).cloned();
    if let Some(items) = set_items {
        let id = {
            let mut g = ACTIVE_ARCHIVERS.lock();
            let st = g.get_mut(&archiver_ptr).unwrap();
            let id = st.nodes.len();
            st.nodes.push(ArchivedNode::Set(Vec::new()));
            st.seen.insert(ptr, id);
            id
        };
        let mut elem_ids = Vec::with_capacity(items.len());
        for item in items {
            elem_ids.push(keyed_archiver_encode_node(archiver_ptr, item as *mut c_void));
        }
        let mut g = ACTIVE_ARCHIVERS.lock();
        let st = g.get_mut(&archiver_ptr).unwrap();
        st.nodes[id] = ArchivedNode::Set(elem_ids);
        return id;
    }
    // NSConstantDoubleNumber / Float / Int
    if let Some(v) = read_ns_number_f64(obj) {
        let mut g = ACTIVE_ARCHIVERS.lock();
        let st = g.get_mut(&archiver_ptr).unwrap();
        let id = st.nodes.len();
        st.nodes.push(ArchivedNode::Double(v));
        st.seen.insert(ptr, id);
        return id;
    }
    // Custom ObjC object: invoke -[obj encodeWithCoder:archiver].
    let class_ptr = objc_class_of(obj as *const c_void) as usize;
    let id = {
        let mut g = ACTIVE_ARCHIVERS.lock();
        let st = g.get_mut(&archiver_ptr).unwrap();
        let id = st.nodes.len();
        st.nodes.push(ArchivedNode::Custom {
            class_ptr,
            fields: HashMap::new(),
        });
        st.seen.insert(ptr, id);
        st.stack.push(id);
        id
    };
    let enc_sel = sel_register_name(c"encodeWithCoder:".as_ptr());
    let _ = msg_send1(obj, enc_sel, archiver_ptr as *mut c_void);
    {
        let mut g = ACTIVE_ARCHIVERS.lock();
        if let Some(st) = g.get_mut(&archiver_ptr) {
            st.stack.pop();
        }
    }
    id
}

pub(super) fn keyed_unarchiver_decode_node(unarchiver_ptr: usize, node_id: usize) -> *mut c_void {
    let node = {
        let g = ACTIVE_UNARCHIVERS.lock();
        let Some(st) = g.get(&unarchiver_ptr) else {
            return core::ptr::null_mut();
        };
        if let Some(&cached) = st.decoded.get(&node_id) {
            return cached as *mut c_void;
        }
        st.archive.nodes.get(node_id).cloned()
    };
    let Some(node) = node else {
        return core::ptr::null_mut();
    };
    match node {
        ArchivedNode::Null => core::ptr::null_mut(),
        ArchivedNode::String(s) => {
            let p = cf::create_cf_string_from_str(&s);
            if let Some(st) = ACTIVE_UNARCHIVERS.lock().get_mut(&unarchiver_ptr) {
                st.decoded.insert(node_id, p as usize);
            }
            p
        }
        ArchivedNode::Int(v) => {
            let p = cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void);
            if let Some(st) = ACTIVE_UNARCHIVERS.lock().get_mut(&unarchiver_ptr) {
                st.decoded.insert(node_id, p as usize);
            }
            p
        }
        ArchivedNode::Double(v) => {
            let p = cf::cf_number_create(core::ptr::null(), 13, (&raw const v) as *const c_void);
            if let Some(st) = ACTIVE_UNARCHIVERS.lock().get_mut(&unarchiver_ptr) {
                st.decoded.insert(node_id, p as usize);
            }
            p
        }
        ArchivedNode::Bool(b) => {
            let p = if b { cf::K_CF_BOOLEAN_TRUE.0 } else { cf::K_CF_BOOLEAN_FALSE.0 } as *mut c_void;
            if let Some(st) = ACTIVE_UNARCHIVERS.lock().get_mut(&unarchiver_ptr) {
                st.decoded.insert(node_id, p as usize);
            }
            p
        }
        ArchivedNode::Data(bytes) => {
            let p = cf::cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize);
            if let Some(st) = ACTIVE_UNARCHIVERS.lock().get_mut(&unarchiver_ptr) {
                st.decoded.insert(node_id, p as usize);
            }
            p
        }
        ArchivedNode::Array(elem_ids) => {
            let arr = cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null());
            if let Some(st) = ACTIVE_UNARCHIVERS.lock().get_mut(&unarchiver_ptr) {
                st.decoded.insert(node_id, arr as usize);
            }
            for eid in elem_ids {
                let v = keyed_unarchiver_decode_node(unarchiver_ptr, eid);
                cf::cf_array_append_value(arr, v as *const c_void);
            }
            arr
        }
        ArchivedNode::Set(elem_ids) => {
            let obj = objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void);
            if let Some(st) = ACTIVE_UNARCHIVERS.lock().get_mut(&unarchiver_ptr) {
                st.decoded.insert(node_id, obj as usize);
            }
            let mut items = Vec::with_capacity(elem_ids.len());
            for eid in elem_ids {
                items.push(keyed_unarchiver_decode_node(unarchiver_ptr, eid) as usize);
            }
            MUTABLE_SETS.lock()
                .insert(obj as usize, items);
            obj
        }
        ArchivedNode::Dict(pairs) => {
            let dict = cf::cf_dictionary_create_mutable(core::ptr::null(), 0, core::ptr::null(), core::ptr::null());
            if let Some(st) = ACTIVE_UNARCHIVERS.lock().get_mut(&unarchiver_ptr) {
                st.decoded.insert(node_id, dict as usize);
            }
            for (kid, vid) in pairs {
                let k = keyed_unarchiver_decode_node(unarchiver_ptr, kid);
                let v = keyed_unarchiver_decode_node(unarchiver_ptr, vid);
                cf::cf_dictionary_set_value(dict, k as *const c_void, v as *const c_void);
            }
            dict
        }
        ArchivedNode::Custom { class_ptr, .. } => {
            if class_ptr == 0 {
                return core::ptr::null_mut();
            }
            let obj = objc_alloc(class_ptr as *mut c_void);
            if obj.is_null() {
                return core::ptr::null_mut();
            }
            {
                let mut g = ACTIVE_UNARCHIVERS.lock();
                if let Some(st) = g.get_mut(&unarchiver_ptr) {
                    st.decoded.insert(node_id, obj as usize);
                    st.stack.push(node_id);
                }
            }
            let init_sel = sel_register_name(c"initWithCoder:".as_ptr());
            let res = msg_send1(obj, init_sel, unarchiver_ptr as *mut c_void);
            {
                let mut g = ACTIVE_UNARCHIVERS.lock();
                if let Some(st) = g.get_mut(&unarchiver_ptr) {
                    st.stack.pop();
                    if !res.is_null() {
                        st.decoded.insert(node_id, res as usize);
                    }
                }
            }
            res
        }
    }
}

pub(super) fn keyed_unarchiver_get_field(unarchiver_ptr: usize, key: *mut c_void) -> Option<ArchivedVal> {
    let k = cf::read_cf_string(key)?;
    let g = ACTIVE_UNARCHIVERS.lock();
    let st = g.get(&unarchiver_ptr)?;
    let &node_id = st.stack.last()?;
    if let Some(ArchivedNode::Custom { fields, .. }) = st.archive.nodes.get(node_id) {
        fields.get(&k).cloned()
    } else {
        None
    }
}

pub(super) fn keyed_archiver_set_field(archiver_ptr: usize, key: *mut c_void, val: ArchivedVal) {
    let Some(k) = cf::read_cf_string(key) else {
        return;
    };
    let mut g = ACTIVE_ARCHIVERS.lock();
    if let Some(st) = g.get_mut(&archiver_ptr) {
        if let Some(&node_id) = st.stack.last() {
            if let Some(ArchivedNode::Custom { fields, .. }) = st.nodes.get_mut(node_id) {
                fields.insert(k, val);
            }
        }
    }
}

pub(super) extern "C" fn objc_decode_double_for_key(
    self_obj: *mut c_void,
    _sel: *const c_char,
    key: *mut c_void,
) -> f64 {
    match keyed_unarchiver_get_field(self_obj as usize, key) {
        Some(ArchivedVal::Double(d)) => d,
        Some(ArchivedVal::Int(i)) => i as f64,
        Some(ArchivedVal::Bool(b)) => if b { 1.0 } else { 0.0 },
        _ => 0.0,
    }
}

pub(super) extern "C" fn objc_decode_float_for_key(
    self_obj: *mut c_void,
    _sel: *const c_char,
    key: *mut c_void,
) -> f32 {
    objc_decode_double_for_key(self_obj, _sel, key) as f32
}
