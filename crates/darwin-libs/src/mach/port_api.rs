use super::*;

// ============================================================================
// `mach_port_*` API
// ============================================================================

pub extern "C" fn darwin_mach_port_allocate(
    _task: u32,
    right: u32,
    name_out: *mut u32,
) -> c_int {
    if name_out.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let name = space.alloc_name();
    let entry = match right {
        MACH_PORT_RIGHT_RECEIVE => {
            let mut e = MachPortEntry::new(PortKind::Normal);
            e.urefs_receive = 1;
            e
        }
        MACH_PORT_RIGHT_PORT_SET => MachPortEntry::new(PortKind::PortSet(Vec::new())),
        MACH_PORT_RIGHT_DEAD_NAME => {
            let mut e = MachPortEntry::new(PortKind::Normal);
            e.urefs_dead_name = 1;
            e
        }
        _ => return KERN_INVALID_VALUE,
    };
    space.ports.insert(name, entry);
    unsafe { *name_out = name };
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_construct(
    _task: u32,
    options: *const MachPortOptions,
    context: u64,
    name_out: *mut u32,
) -> c_int {
    if name_out.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let opts = if options.is_null() {
        MachPortOptions::default()
    } else {
        unsafe { *options }
    };
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let name = space.alloc_name();
    let mut entry = MachPortEntry::new(PortKind::Normal);
    entry.urefs_receive = 1;
    entry.context = context;
    if (opts.flags & MPO_QLIMIT) != 0 {
        entry.qlimit = opts.mpl_qlimit.max(1);
    }
    if (opts.flags & MPO_CONTEXT_AS_GUARD) != 0 {
        entry.guarded = true;
    }
    if (opts.flags & MPO_INSERT_SEND_RIGHT) != 0 {
        entry.urefs_send = 1;
    }
    space.ports.insert(name, entry);
    unsafe { *name_out = name };
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_destruct(
    _task: u32,
    name: u32,
    srdelta: i32,
    guard: u64,
) -> c_int {
    if name == MACH_PORT_NULL || name == MACH_PORT_DEAD {
        return KERN_INVALID_NAME;
    }
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&name) else {
        return KERN_INVALID_NAME;
    };
    if entry.urefs_receive == 0 {
        return KERN_INVALID_RIGHT;
    }
    if entry.guarded && entry.context != guard {
        return KERN_INVALID_ARGUMENT;
    }
    if srdelta < 0 {
        let sub = (-srdelta) as u32;
        if entry.urefs_send < sub {
            return KERN_INVALID_VALUE;
        }
        entry.urefs_send -= sub;
    } else {
        entry.urefs_send = entry.urefs_send.saturating_add(srdelta as u32);
    }
    entry.urefs_receive = 0;
    entry.guarded = false;
    entry.remote_recv_fds = 0;
    entry.forwarding_queued = false;
    let listener_sock = space.service_sockets.remove(&name);
    let (_, cleaned_sock) = space.cleanup_if_empty(name);
    let sock_path = listener_sock.or(cleaned_sock);
    g.cvar.notify_all();
    drop(space);
    reactor_unregister_port(name);
    if let Some(p) = sock_path {
        if let Ok(cp) = std::ffi::CString::new(p) {
            unsafe { unlink(cp.as_ptr()) };
        }
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_deallocate(_task: u32, name: u32) -> c_int {
    if name == MACH_PORT_NULL || name == MACH_PORT_DEAD {
        return KERN_SUCCESS;
    }
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&name) else {
        return KERN_INVALID_NAME;
    };
    if entry.urefs_send > 0 {
        entry.urefs_send -= 1;
    } else if entry.urefs_send_once > 0 {
        entry.urefs_send_once -= 1;
    } else if entry.urefs_dead_name > 0 {
        entry.urefs_dead_name -= 1;
    }
    let (removed, sock_path) = space.cleanup_if_empty(name);
    drop(space);
    if removed {
        reactor_unregister_port(name);
        if let Some(p) = sock_path {
            if let Ok(cp) = std::ffi::CString::new(p) {
                unsafe { unlink(cp.as_ptr()) };
            }
        }
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_destroy(_task: u32, name: u32) -> c_int {
    if name == MACH_PORT_NULL || name == MACH_PORT_DEAD {
        return KERN_SUCCESS;
    }
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    if let Some(entry) = space.ports.get_mut(&name) {
        entry.urefs_receive = 0;
        entry.urefs_send = 0;
        entry.urefs_send_once = 0;
        entry.urefs_dead_name = 0;
        entry.remote_recv_fds = 0;
        entry.forwarding_queued = false;
        if let PortKind::PortSet(ref mut members) = entry.kind {
            members.clear();
        }
        let listener_sock = space.service_sockets.remove(&name);
        let (_, cleaned_sock) = space.cleanup_if_empty(name);
        let sock_path = listener_sock.or(cleaned_sock);
        g.cvar.notify_all();
        drop(space);
        reactor_unregister_port(name);
        if let Some(p) = sock_path {
            if let Ok(cp) = std::ffi::CString::new(p) {
                unsafe { unlink(cp.as_ptr()) };
            }
        }
        KERN_SUCCESS
    } else {
        KERN_INVALID_NAME
    }
}

pub extern "C" fn darwin_mach_port_mod_refs(
    _task: u32,
    name: u32,
    right: u32,
    delta: i32,
) -> c_int {
    if name == MACH_PORT_NULL || name == MACH_PORT_DEAD {
        return KERN_INVALID_NAME;
    }
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&name) else {
        return KERN_INVALID_NAME;
    };

    let apply = |urefs: &mut u32| -> c_int {
        if delta < 0 {
            let sub = (-delta) as u32;
            if *urefs < sub {
                return KERN_INVALID_VALUE;
            }
            *urefs -= sub;
        } else {
            *urefs = urefs.saturating_add(delta as u32);
        }
        KERN_SUCCESS
    };

    let rc = match right {
        MACH_PORT_RIGHT_SEND => apply(&mut entry.urefs_send),
        MACH_PORT_RIGHT_RECEIVE => apply(&mut entry.urefs_receive),
        MACH_PORT_RIGHT_SEND_ONCE => apply(&mut entry.urefs_send_once),
        MACH_PORT_RIGHT_DEAD_NAME => apply(&mut entry.urefs_dead_name),
        MACH_PORT_RIGHT_PORT_SET => {
            if !matches!(entry.kind, PortKind::PortSet(_)) {
                return KERN_INVALID_RIGHT;
            }
            if delta < 0 {
                entry.kind = PortKind::Normal;
            }
            KERN_SUCCESS
        }
        _ => KERN_INVALID_VALUE,
    };
    let lost_recv = right == MACH_PORT_RIGHT_RECEIVE
        && space.ports.get(&name).is_some_and(|e| e.urefs_receive == 0);
    if rc == KERN_SUCCESS {
        let listener_sock = if lost_recv {
            if let Some(e) = space.ports.get_mut(&name) {
                e.remote_recv_fds = 0;
                e.forwarding_queued = false;
            }
            space.service_sockets.remove(&name)
        } else {
            None
        };
        let (removed, cleaned_sock) = space.cleanup_if_empty(name);
        let sock_path = listener_sock.or(cleaned_sock);
        g.cvar.notify_all();
        drop(space);
        if removed || lost_recv {
            reactor_unregister_port(name);
            if let Some(p) = sock_path {
                if let Ok(cp) = std::ffi::CString::new(p) {
                    unsafe { unlink(cp.as_ptr()) };
                }
            }
        }
    }
    rc
}

pub extern "C" fn darwin_mach_port_get_refs(
    _task: u32,
    name: u32,
    right: u32,
    refs_out: *mut u32,
) -> c_int {
    if refs_out.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let g = mach_global();
    let space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get(&name) else {
        return KERN_INVALID_NAME;
    };
    let val = match right {
        MACH_PORT_RIGHT_SEND => entry.urefs_send,
        MACH_PORT_RIGHT_RECEIVE => entry.urefs_receive,
        MACH_PORT_RIGHT_SEND_ONCE => entry.urefs_send_once,
        MACH_PORT_RIGHT_DEAD_NAME => entry.urefs_dead_name,
        MACH_PORT_RIGHT_PORT_SET => {
            if matches!(entry.kind, PortKind::PortSet(_)) {
                1
            } else {
                0
            }
        }
        _ => return KERN_INVALID_VALUE,
    };
    unsafe { *refs_out = val };
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_type(
    _task: u32,
    name: u32,
    ptype_out: *mut u32,
) -> c_int {
    if ptype_out.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let g = mach_global();
    let space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get(&name) else {
        return KERN_INVALID_NAME;
    };
    unsafe { *ptype_out = entry.type_mask() };
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_insert_right(
    _task: u32,
    name: u32,
    poly: u32,
    poly_poly: u32,
) -> c_int {
    if name == MACH_PORT_NULL || poly == MACH_PORT_NULL {
        return KERN_INVALID_NAME;
    }
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(src) = space.ports.get(&poly).cloned() else {
        return KERN_INVALID_NAME;
    };
    let entry = space
        .ports
        .entry(name)
        .or_insert_with(|| MachPortEntry::new(src.kind));
    match poly_poly {
        MACH_MSG_TYPE_MAKE_SEND | MACH_MSG_TYPE_COPY_SEND | MACH_MSG_TYPE_MOVE_SEND => {
            entry.urefs_send = entry.urefs_send.saturating_add(1);
        }
        MACH_MSG_TYPE_MAKE_SEND_ONCE | MACH_MSG_TYPE_MOVE_SEND_ONCE => {
            entry.urefs_send_once = entry.urefs_send_once.saturating_add(1);
        }
        MACH_MSG_TYPE_MOVE_RECEIVE | MACH_MSG_TYPE_COPY_RECEIVE => {
            entry.urefs_receive = 1;
        }
        _ => return KERN_INVALID_VALUE,
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_extract_right(
    _task: u32,
    name: u32,
    msgt_name: u32,
    poly_out: *mut u32,
    poly_type_out: *mut u32,
) -> c_int {
    if poly_out.is_null() || poly_type_out.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&name) else {
        return KERN_INVALID_NAME;
    };
    let out_type = match msgt_name {
        MACH_MSG_TYPE_MAKE_SEND | MACH_MSG_TYPE_COPY_SEND => {
            if msgt_name == MACH_MSG_TYPE_MAKE_SEND && entry.urefs_receive == 0 {
                return KERN_INVALID_RIGHT;
            }
            if msgt_name == MACH_MSG_TYPE_COPY_SEND && entry.urefs_send == 0 {
                return KERN_INVALID_RIGHT;
            }
            entry.urefs_send = entry.urefs_send.saturating_add(1);
            MACH_MSG_TYPE_MOVE_SEND
        }
        MACH_MSG_TYPE_MOVE_SEND => {
            if entry.urefs_send == 0 {
                return KERN_INVALID_RIGHT;
            }
            MACH_MSG_TYPE_MOVE_SEND
        }
        MACH_MSG_TYPE_MAKE_SEND_ONCE => {
            if entry.urefs_receive == 0 {
                return KERN_INVALID_RIGHT;
            }
            entry.urefs_send_once = entry.urefs_send_once.saturating_add(1);
            MACH_MSG_TYPE_MOVE_SEND_ONCE
        }
        MACH_MSG_TYPE_MOVE_SEND_ONCE => {
            if entry.urefs_send_once == 0 {
                return KERN_INVALID_RIGHT;
            }
            MACH_MSG_TYPE_MOVE_SEND_ONCE
        }
        MACH_MSG_TYPE_MOVE_RECEIVE => {
            if entry.urefs_receive == 0 {
                return KERN_INVALID_RIGHT;
            }
            MACH_MSG_TYPE_MOVE_RECEIVE
        }
        _ => return KERN_INVALID_VALUE,
    };
    unsafe {
        *poly_out = name;
        *poly_type_out = out_type;
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_insert_member(_task: u32, name: u32, pset: u32) -> c_int {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    if !space.ports.contains_key(&name) {
        return KERN_INVALID_NAME;
    }
    let Some(set_entry) = space.ports.get_mut(&pset) else {
        return KERN_INVALID_NAME;
    };
    let PortKind::PortSet(ref mut members) = set_entry.kind else {
        return KERN_INVALID_RIGHT;
    };
    if members.contains(&name) {
        return KERN_ALREADY_IN_SET;
    }
    members.push(name);
    let set_wake_fds = set_entry.wake_fds.clone();
    let has_msgs = space
        .ports
        .get(&name)
        .is_some_and(|e| !e.queue.is_empty());
    if let Some(member) = space.ports.get_mut(&name) {
        if !member.member_of_sets.contains(&pset) {
            member.member_of_sets.push(pset);
        }
    }
    if has_msgs {
        let val: u64 = 1;
        for fd in set_wake_fds {
            unsafe {
                darwin_sys::linux::raw_syscall3(
                    darwin_sys::linux::NR_WRITE,
                    fd as u64,
                    (&raw const val) as u64,
                    8,
                );
            }
        }
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_extract_member(_task: u32, name: u32, pset: u32) -> c_int {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(set_entry) = space.ports.get_mut(&pset) else {
        return KERN_INVALID_NAME;
    };
    let PortKind::PortSet(ref mut members) = set_entry.kind else {
        return KERN_INVALID_RIGHT;
    };
    let before = members.len();
    members.retain(|&m| m != name);
    if members.len() == before {
        return KERN_NOT_IN_SET;
    }
    if let Some(member) = space.ports.get_mut(&name) {
        member.member_of_sets.retain(|&s| s != pset);
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_move_member(_task: u32, member: u32, after: u32) -> c_int {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let old_sets = match space.ports.get_mut(&member) {
        Some(e) => core::mem::take(&mut e.member_of_sets),
        None => return KERN_INVALID_NAME,
    };
    for s in old_sets {
        if let Some(se) = space.ports.get_mut(&s) {
            if let PortKind::PortSet(ref mut members) = se.kind {
                members.retain(|&m| m != member);
            }
        }
    }
    if after == MACH_PORT_NULL {
        return KERN_SUCCESS;
    }
    let Some(set_entry) = space.ports.get_mut(&after) else {
        return KERN_INVALID_NAME;
    };
    let PortKind::PortSet(ref mut members) = set_entry.kind else {
        return KERN_INVALID_RIGHT;
    };
    if !members.contains(&member) {
        members.push(member);
    }
    if let Some(me) = space.ports.get_mut(&member) {
        me.member_of_sets.push(after);
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_get_attributes(
    _task: u32,
    name: u32,
    flavor: c_int,
    info: *mut c_void,
    count: *mut u32,
) -> c_int {
    if info.is_null() || count.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let g = mach_global();
    let space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get(&name) else {
        return KERN_INVALID_NAME;
    };
    let avail = unsafe { *count };
    match flavor {
        MACH_PORT_LIMITS_INFO => {
            if avail < 1 {
                return KERN_INVALID_ARGUMENT;
            }
            unsafe {
                *(info as *mut u32) = entry.qlimit;
                *count = 1;
            }
            KERN_SUCCESS
        }
        MACH_PORT_RECEIVE_STATUS => {
            // mach_port_status_t: 10 x u32 = 40 bytes
            if avail < 10 {
                return KERN_INVALID_ARGUMENT;
            }
            let out = info as *mut u32;
            unsafe {
                core::ptr::write_bytes(out, 0, 10);
                *out.add(0) = entry.member_of_sets.first().copied().unwrap_or(0); // mps_pset
                *out.add(1) = entry.seqno; // mps_seqno
                *out.add(2) = entry.qlimit; // mps_qlimit
                *out.add(3) = entry.queue.len() as u32; // mps_msgcount
                *out.add(4) = if entry.urefs_send > 0 { 1 } else { 0 }; // mps_sorights / srights
                *out.add(5) = if entry.urefs_send > 0 { 1 } else { 0 }; // mps_srights
                *count = 10;
            }
            KERN_SUCCESS
        }
        MACH_PORT_DNREQUESTS_SIZE => {
            if avail < 1 {
                return KERN_INVALID_ARGUMENT;
            }
            unsafe {
                *(info as *mut u32) = if entry.dead_name_notify.is_some() { 1 } else { 0 };
                *count = 1;
            }
            KERN_SUCCESS
        }
        MACH_PORT_INFO_EXT => {
            if avail < 17 {
                return KERN_INVALID_ARGUMENT;
            }
            let out = info as *mut u32;
            unsafe {
                core::ptr::write_bytes(out, 0, 17);
                *out.add(2) = entry.qlimit;
                *out.add(3) = entry.queue.len() as u32;
                *count = 17;
            }
            KERN_SUCCESS
        }
        _ => KERN_INVALID_ARGUMENT,
    }
}

pub extern "C" fn darwin_mach_port_set_attributes(
    _task: u32,
    name: u32,
    flavor: c_int,
    info: *const c_void,
    count: u32,
) -> c_int {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&name) else {
        return KERN_INVALID_NAME;
    };
    match flavor {
        MACH_PORT_LIMITS_INFO => {
            if info.is_null() || count < 1 {
                return KERN_INVALID_ARGUMENT;
            }
            let qlimit = unsafe { *(info as *const u32) };
            entry.qlimit = qlimit.max(1);
            KERN_SUCCESS
        }
        MACH_PORT_DNREQUESTS_SIZE | MACH_PORT_TEMPOWNER => KERN_SUCCESS,
        _ => KERN_INVALID_ARGUMENT,
    }
}

pub extern "C" fn darwin_mach_port_get_context(
    _task: u32,
    name: u32,
    context_out: *mut u64,
) -> c_int {
    if context_out.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let g = mach_global();
    let space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get(&name) else {
        return KERN_INVALID_NAME;
    };
    unsafe { *context_out = entry.context };
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_set_context(_task: u32, name: u32, context: u64) -> c_int {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&name) else {
        return KERN_INVALID_NAME;
    };
    if entry.guarded {
        return KERN_INVALID_ARGUMENT;
    }
    entry.context = context;
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_guard(
    _task: u32,
    name: u32,
    guard: u64,
    _strict: c_int,
) -> c_int {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&name) else {
        return KERN_INVALID_NAME;
    };
    if entry.guarded {
        return KERN_INVALID_ARGUMENT;
    }
    entry.context = guard;
    entry.guarded = true;
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_unguard(_task: u32, name: u32, guard: u64) -> c_int {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&name) else {
        return KERN_INVALID_NAME;
    };
    if !entry.guarded || entry.context != guard {
        return KERN_INVALID_ARGUMENT;
    }
    entry.guarded = false;
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_request_notification(
    _task: u32,
    name: u32,
    msgid: c_int,
    _sync: u32,
    notify: u32,
    _notify_poly: u32,
    previous_out: *mut u32,
) -> c_int {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&name) else {
        return KERN_INVALID_NAME;
    };
    // MACH_NOTIFY_NO_SENDERS = 70, MACH_NOTIFY_DEAD_NAME = 72
    let prev = match msgid {
        70 => {
            let p = entry.no_senders_notify.unwrap_or(MACH_PORT_NULL);
            entry.no_senders_notify = if notify == MACH_PORT_NULL {
                None
            } else {
                Some(notify)
            };
            p
        }
        72 => {
            let p = entry.dead_name_notify.unwrap_or(MACH_PORT_NULL);
            entry.dead_name_notify = if notify == MACH_PORT_NULL {
                None
            } else {
                Some(notify)
            };
            p
        }
        _ => MACH_PORT_NULL,
    };
    if !previous_out.is_null() {
        unsafe { *previous_out = prev };
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_peek(
    _task: u32,
    name: u32,
    trailer_type: u32,
    request_seqno: *mut u32,
    msg_size_out: *mut u32,
    msg_id_out: *mut i32,
    trailer_info: *mut u8,
    trailer_size_io: *mut u32,
) -> c_int {
    let g = mach_global();
    let space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get(&name) else {
        return KERN_INVALID_NAME;
    };
    let req_seq = if request_seqno.is_null() {
        0
    } else {
        unsafe { *request_seqno }
    };
    let msg = entry.queue.iter().find(|m| m.seqno >= req_seq);
    let Some(m) = msg else {
        return KERN_FAILURE;
    };
    if !request_seqno.is_null() {
        unsafe { *request_seqno = m.seqno };
    }
    if !msg_size_out.is_null() {
        unsafe { *msg_size_out = m.bytes.len() as u32 };
    }
    if !msg_id_out.is_null() && m.bytes.len() >= core::mem::size_of::<MachMsgHeader>() {
        let hdr = unsafe { core::ptr::read_unaligned(m.bytes.as_ptr() as *const MachMsgHeader) };
        unsafe { *msg_id_out = hdr.msgh_id };
    }
    if !trailer_info.is_null() && !trailer_size_io.is_null() {
        let t_kind = (trailer_type >> 24) & 0xf;
        let t_bytes = build_trailer(t_kind, m, entry.context);
        let avail = unsafe { *trailer_size_io } as usize;
        let copy_len = t_bytes.len().min(avail);
        unsafe {
            core::ptr::copy_nonoverlapping(t_bytes.as_ptr(), trailer_info, copy_len);
            *trailer_size_io = t_bytes.len() as u32;
        }
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_names(
    _task: u32,
    names_out: *mut *mut u32,
    names_cnt: *mut u32,
    types_out: *mut *mut u32,
    types_cnt: *mut u32,
) -> c_int {
    if names_out.is_null() || names_cnt.is_null() || types_out.is_null() || types_cnt.is_null() {
        return KERN_INVALID_ARGUMENT;
    }
    let g = mach_global();
    let space = g.space.lock().unwrap();
    let count = space.ports.len();
    let byte_len = (count * 4).max(4096);
    let n_ptr = alloc_vm_bytes(byte_len) as *mut u32;
    let t_ptr = alloc_vm_bytes(byte_len) as *mut u32;
    if n_ptr.is_null() || t_ptr.is_null() {
        return KERN_NO_SPACE;
    }
    for (i, (&name, entry)) in space.ports.iter().enumerate() {
        unsafe {
            *n_ptr.add(i) = name;
            *t_ptr.add(i) = entry.type_mask();
        }
    }
    unsafe {
        *names_out = n_ptr;
        *names_cnt = count as u32;
        *types_out = t_ptr;
        *types_cnt = count as u32;
    }
    KERN_SUCCESS
}

pub extern "C" fn darwin_mach_port_space_info(
    _task: u32,
    info_out: *mut u32,
    table_out: *mut *mut c_void,
    table_cnt: *mut u32,
    tree_out: *mut *mut c_void,
    tree_cnt: *mut u32,
) -> c_int {
    if !info_out.is_null() {
        let g = mach_global();
        let space = g.space.lock().unwrap();
        unsafe {
            *info_out.add(0) = 1024;
            *info_out.add(1) = space.ports.len() as u32;
        }
    }
    if !table_out.is_null() {
        unsafe { *table_out = core::ptr::null_mut() };
    }
    if !table_cnt.is_null() {
        unsafe { *table_cnt = 0 };
    }
    if !tree_out.is_null() {
        unsafe { *tree_out = core::ptr::null_mut() };
    }
    if !tree_cnt.is_null() {
        unsafe { *tree_cnt = 0 };
    }
    KERN_SUCCESS
}
