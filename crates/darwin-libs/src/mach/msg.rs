use super::*;

// ============================================================================
// `mach_msg*`, MIG, Vouchers, Audit, Error Strings
// ============================================================================

pub(super) fn build_trailer(trailer_type: u32, msg: &StoredMachMsg, context: u64) -> Vec<u8> {
    let mut buf = Vec::with_capacity(60);
    // mach_msg_trailer_type_t = 0 (FORMAT_0)
    buf.extend_from_slice(&0u32.to_ne_bytes());
    let size = match trailer_type {
        0 => 8u32,
        1 => 12u32,
        2 => 20u32,
        3 => 52u32,
        _ => 60u32,
    };
    buf.extend_from_slice(&size.to_ne_bytes());
    if trailer_type >= 1 {
        buf.extend_from_slice(&msg.seqno.to_ne_bytes());
    }
    if trailer_type >= 2 {
        // security_token_t: [uid, gid]
        buf.extend_from_slice(&msg.sender_euid.to_ne_bytes());
        buf.extend_from_slice(&msg.sender_egid.to_ne_bytes());
    }
    if trailer_type >= 3 {
        // audit_token_t: [auid, euid, egid, ruid, rgid, pid, asid, pidversion]
        let token = [
            msg.sender_uid,
            msg.sender_euid,
            msg.sender_egid,
            msg.sender_uid,
            msg.sender_gid,
            msg.sender_pid,
            0,
            1,
        ];
        for w in token {
            buf.extend_from_slice(&w.to_ne_bytes());
        }
    }
    if trailer_type >= 4 {
        buf.extend_from_slice(&context.to_ne_bytes());
    }
    buf
}

pub(super) fn translate_sent_right_to_received(disp: u32) -> u32 {
    match disp {
        MACH_MSG_TYPE_MAKE_SEND | MACH_MSG_TYPE_COPY_SEND | MACH_MSG_TYPE_MOVE_SEND => {
            MACH_MSG_TYPE_MOVE_SEND
        }
        MACH_MSG_TYPE_MAKE_SEND_ONCE | MACH_MSG_TYPE_MOVE_SEND_ONCE => {
            MACH_MSG_TYPE_MOVE_SEND_ONCE
        }
        MACH_MSG_TYPE_COPY_RECEIVE | MACH_MSG_TYPE_MOVE_RECEIVE => MACH_MSG_TYPE_MOVE_RECEIVE,
        other => other,
    }
}

pub extern "C" fn darwin_mach_msg(
    msg: *mut c_void,
    option: u32,
    send_size: u32,
    rcv_size: u32,
    rcv_name: u32,
    timeout_ms: u32,
    _notify: u32,
) -> c_int {
    if msg.is_null() {
        return if (option & MACH_SEND_MSG) != 0 {
            MACH_SEND_INVALID_DATA
        } else {
            MACH_RCV_INVALID_DATA
        };
    }

    let g = mach_global();

    // ---- SEND PHASE ----
    if (option & MACH_SEND_MSG) != 0 {
        let hdr_size = core::mem::size_of::<MachMsgHeader>();
        if (send_size as usize) < hdr_size {
            return MACH_SEND_INVALID_HEADER;
        }
        let hdr = unsafe { core::ptr::read_unaligned(msg as *const MachMsgHeader) };
        let dest = hdr.msgh_remote_port;
        if dest == MACH_PORT_NULL || dest == MACH_PORT_DEAD {
            return MACH_SEND_INVALID_DEST;
        }
        let mut payload = vec![0u8; send_size as usize];
        unsafe {
            core::ptr::copy_nonoverlapping(msg as *const u8, payload.as_mut_ptr(), send_size as usize);
        }

        let pid = unsafe { raw_syscall0(NR_GETPID) } as u32;
        let uid = unsafe { raw_syscall0(NR_GETUID) } as u32;
        let euid = unsafe { raw_syscall0(NR_GETEUID) } as u32;
        let gid = unsafe { raw_syscall0(NR_GETGID) } as u32;
        let egid = unsafe { raw_syscall0(NR_GETEGID) } as u32;

        let remote_disp = hdr.msgh_bits & 0x1f;
        let local_disp = (hdr.msgh_bits >> 8) & 0x1f;
        let send_timeout_ms = if (option & MACH_SEND_TIMEOUT) != 0 {
            Some(timeout_ms)
        } else {
            None
        };
        let deadline = send_timeout_ms.map(|ms| Instant::now() + Duration::from_millis(ms as u64));

        let mut space = g.space.lock().unwrap();
        let is_remote = match space.ports.get(&dest) {
            None => return MACH_SEND_INVALID_DEST,
            Some(entry) => matches!(entry.kind, PortKind::RemoteSend { .. }),
        };

        if is_remote {
            let target_fd = {
                let Some(entry) = space.ports.get(&dest) else {
                    return MACH_SEND_INVALID_DEST;
                };
                let PortKind::RemoteSend { send_fd } = entry.kind else {
                    return MACH_SEND_INVALID_DEST;
                };
                let valid = match remote_disp {
                    MACH_MSG_TYPE_MOVE_SEND_ONCE => entry.urefs_send_once > 0,
                    MACH_MSG_TYPE_COPY_SEND | MACH_MSG_TYPE_MOVE_SEND => entry.urefs_send > 0,
                    _ => false,
                };
                if !valid {
                    return MACH_SEND_INVALID_DEST;
                }
                match dup_cloexec(send_fd) {
                    Ok(d) => d,
                    Err(_) => return MACH_SEND_INVALID_DEST,
                }
            };

            let prep = match prepare_wire_msg_from_raw(
                &mut space,
                payload,
                remote_disp,
                local_disp,
                hdr.msgh_local_port,
                pid,
                uid,
                euid,
                gid,
                egid,
                None,
                Some((dest, remote_disp)),
            ) {
                Ok(p) => p,
                Err(e) => {
                    close_fd(target_fd);
                    return e;
                }
            };

            if let Some(entry) = space.ports.get_mut(&dest) {
                if remote_disp == MACH_MSG_TYPE_MOVE_SEND_ONCE && entry.urefs_send_once > 0 {
                    entry.urefs_send_once -= 1;
                } else if remote_disp == MACH_MSG_TYPE_MOVE_SEND && entry.urefs_send > 0 {
                    entry.urefs_send -= 1;
                }
                let _ = space.cleanup_if_empty(dest);
            }
            drop(space);

            let res = dispatch_prepared_wire_msg(target_fd, prep, send_timeout_ms);
            close_fd(target_fd);
            if let Err(e) = res {
                return e;
            }
        } else {
            loop {
                let can_send = match space.ports.get(&dest) {
                    None => return MACH_SEND_INVALID_DEST,
                    Some(entry) => {
                        if entry.urefs_send == 0
                            && entry.urefs_send_once == 0
                            && entry.urefs_receive == 0
                        {
                            return MACH_SEND_INVALID_DEST;
                        }
                        entry.queue.len() < entry.qlimit.max(1) as usize
                    }
                };
                if can_send {
                    break;
                }
                if let Some(dl) = deadline {
                    let now = Instant::now();
                    if now >= dl {
                        return MACH_SEND_TIMED_OUT;
                    }
                    let (ng, res) = g.cvar.wait_timeout(space, dl - now).unwrap();
                    space = ng;
                    if res.timed_out() {
                        return MACH_SEND_TIMED_OUT;
                    }
                } else {
                    space = g.cvar.wait(space).unwrap();
                }
            }

            // Phase 1: Validate complex descriptors, read OOL data/port arrays, and check
            // cumulative port right availability BEFORE mutating `space.ports` or `payload`.
            let mut ools = Vec::new();
            let mut dealloc_ranges: Vec<(u64, u64)> = Vec::new();
            let mut port_desc_updates: Vec<(usize, u32, u32)> = Vec::new();
            let mut ool_port_desc_updates: Vec<(usize, u32)> = Vec::new();
            let mut ool_ports_to_apply: Vec<(u32, u32)> = Vec::new();

            if (hdr.msgh_bits & MACH_MSGH_BITS_COMPLEX) != 0 {
                let desc_offsets = match compute_descriptor_offsets(&payload) {
                    Ok(offs) => offs,
                    Err(e) => return e,
                };
                for (desc_index, &off) in desc_offsets.iter().enumerate() {
                    let desc_type = payload[off + 11];
                    match desc_type {
                        MACH_MSG_PORT_DESCRIPTOR => {
                            let pname =
                                u32::from_le_bytes(payload[off..off + 4].try_into().unwrap());
                            let disp = payload[off + 10] as u32;
                            port_desc_updates.push((off, pname, disp));
                        }
                        MACH_MSG_OOL_DESCRIPTOR | MACH_MSG_OOL_VOLATILE_DESCRIPTOR => {
                            let addr = unsafe {
                                core::ptr::read_unaligned(payload.as_ptr().add(off) as *const u64)
                            };
                            let deallocate = payload[off + 8];
                            let size = u32::from_le_bytes(
                                payload[off + 12..off + 16].try_into().unwrap(),
                            ) as usize;
                            if size == 0 {
                                ools.push(StoredOol::Empty { desc_index });
                            } else {
                                if addr == 0 {
                                    return MACH_SEND_INVALID_DATA;
                                }
                                let mut data = vec![0u8; size];
                                unsafe {
                                    core::ptr::copy_nonoverlapping(
                                        addr as *const u8,
                                        data.as_mut_ptr(),
                                        size,
                                    );
                                }
                                ools.push(StoredOol::Bytes { desc_index, data });
                                if deallocate != 0 {
                                    dealloc_ranges.push((addr, size as u64));
                                }
                            }
                        }
                        MACH_MSG_OOL_PORTS_DESCRIPTOR => {
                            let addr = unsafe {
                                core::ptr::read_unaligned(payload.as_ptr().add(off) as *const u64)
                            };
                            let deallocate = payload[off + 8];
                            let disp = payload[off + 10] as u32;
                            let count = u32::from_le_bytes(
                                payload[off + 12..off + 16].try_into().unwrap(),
                            ) as usize;
                            ool_port_desc_updates.push((off, disp));
                            if count == 0 {
                                ools.push(StoredOol::Empty { desc_index });
                            } else {
                                if addr == 0 {
                                    return MACH_SEND_INVALID_DATA;
                                }
                                let mut ports = Vec::with_capacity(count);
                                for i in 0..count {
                                    let p = unsafe {
                                        core::ptr::read_unaligned((addr as *const u32).add(i))
                                    };
                                    ool_ports_to_apply.push((p, disp));
                                    ports.push(p);
                                }
                                ools.push(StoredOol::Ports { desc_index, ports });
                                if deallocate != 0 {
                                    dealloc_ranges.push((addr, (count as u64) * 4));
                                }
                            }
                        }
                        _ => return MACH_SEND_INVALID_DATA,
                    }
                }
            }

            // Cumulative port-right availability validation before any mutations
            let mut sim: HashMap<u32, SimPortState> = HashMap::new();
            if let Err(e) = validate_port_transfer_step(&space, &mut sim, dest, remote_disp, true) {
                return e;
            }
            if hdr.msgh_local_port != MACH_PORT_NULL
                && hdr.msgh_local_port != MACH_PORT_DEAD
                && local_disp != 0
            {
                if let Err(e) = validate_port_transfer_step(
                    &space,
                    &mut sim,
                    hdr.msgh_local_port,
                    local_disp,
                    false,
                ) {
                    return e;
                }
            }
            for &(_, pname, disp) in &port_desc_updates {
                if let Err(e) = validate_port_transfer_step(&space, &mut sim, pname, disp, false) {
                    return e;
                }
            }
            for &(p, disp) in &ool_ports_to_apply {
                if let Err(e) = validate_port_transfer_step(&space, &mut sim, p, disp, false) {
                    return e;
                }
            }

            // Phase 2: Commit all payload & `space.ports` updates (now infallible).
            if hdr.msgh_local_port != MACH_PORT_NULL
                && hdr.msgh_local_port != MACH_PORT_DEAD
                && local_disp != 0
            {
                if let Some(rp) = space.ports.get_mut(&hdr.msgh_local_port) {
                    match local_disp {
                        MACH_MSG_TYPE_MAKE_SEND | MACH_MSG_TYPE_COPY_SEND => {
                            rp.urefs_send = rp.urefs_send.saturating_add(1);
                        }
                        MACH_MSG_TYPE_MAKE_SEND_ONCE => {
                            rp.urefs_send_once = rp.urefs_send_once.saturating_add(1);
                        }
                        _ => {}
                    }
                }
            }

            for (off, pname, disp) in port_desc_updates {
                payload[off + 10] = translate_sent_right_to_received(disp) as u8;
                if pname != MACH_PORT_NULL && pname != MACH_PORT_DEAD {
                    if let Some(pe) = space.ports.get_mut(&pname) {
                        match disp {
                            MACH_MSG_TYPE_MAKE_SEND | MACH_MSG_TYPE_COPY_SEND => {
                                pe.urefs_send = pe.urefs_send.saturating_add(1);
                            }
                            MACH_MSG_TYPE_MAKE_SEND_ONCE => {
                                pe.urefs_send_once = pe.urefs_send_once.saturating_add(1);
                            }
                            _ => {}
                        }
                    }
                }
            }
            for (off, disp) in ool_port_desc_updates {
                payload[off + 10] = translate_sent_right_to_received(disp) as u8;
            }
            for (p, disp) in ool_ports_to_apply {
                if p != MACH_PORT_NULL && p != MACH_PORT_DEAD {
                    if let Some(pe) = space.ports.get_mut(&p) {
                        match disp {
                            MACH_MSG_TYPE_MAKE_SEND | MACH_MSG_TYPE_COPY_SEND => {
                                pe.urefs_send = pe.urefs_send.saturating_add(1);
                            }
                            MACH_MSG_TYPE_MAKE_SEND_ONCE => {
                                pe.urefs_send_once = pe.urefs_send_once.saturating_add(1);
                            }
                            _ => {}
                        }
                    }
                }
            }

            if let Some(entry) = space.ports.get_mut(&dest) {
                if remote_disp == MACH_MSG_TYPE_MOVE_SEND_ONCE && entry.urefs_send_once > 0 {
                    entry.urefs_send_once -= 1;
                } else if remote_disp == MACH_MSG_TYPE_MOVE_SEND && entry.urefs_send > 0 {
                    entry.urefs_send -= 1;
                }
                let seqno = entry.seqno;
                entry.seqno = entry.seqno.wrapping_add(1);
                entry.queue.push_back(StoredMachMsg {
                    bytes: payload,
                    ools,
                    seqno,
                    sender_remote_disp: remote_disp,
                    sender_local_disp: local_disp,
                    sender_reply_port: hdr.msgh_local_port,
                    dest_port: dest,
                    sender_pid: pid,
                    sender_uid: uid,
                    sender_euid: euid,
                    sender_gid: gid,
                    sender_egid: egid,
                });
                space.wake_port_waiters(dest);
                g.cvar.notify_all();
            } else {
                return MACH_SEND_INVALID_DEST;
            }
            drop(space);
            for (addr, size) in dealloc_ranges {
                darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, addr, size);
            }
        }
    }

    // ---- RECEIVE PHASE ----
    if (option & MACH_RCV_MSG) != 0 {
        if rcv_name == MACH_PORT_NULL || rcv_name == MACH_PORT_DEAD {
            return MACH_RCV_INVALID_NAME;
        }
        let trailer_kind = (option & MACH_RCV_TRAILER_MASK) >> 24;
        let deadline = if (option & MACH_RCV_TIMEOUT) != 0 {
            Some(Instant::now() + Duration::from_millis(timeout_ms as u64))
        } else {
            None
        };

        let mut space = g.space.lock().unwrap();
        let ready_port = loop {
            match space.ports.get(&rcv_name) {
                None => return MACH_RCV_INVALID_NAME,
                Some(entry) => {
                    if entry.urefs_receive == 0 && !matches!(entry.kind, PortKind::PortSet(_)) {
                        return MACH_RCV_INVALID_NAME;
                    }
                }
            }
            if let Some(p) = space.find_ready_port(rcv_name) {
                break p;
            }
            if let Some(dl) = deadline {
                let now = Instant::now();
                if now >= dl {
                    return MACH_RCV_TIMED_OUT;
                }
                let (ng, res) = g.cvar.wait_timeout(space, dl - now).unwrap();
                space = ng;
                let still_alive = space.ports.get(&rcv_name).is_some_and(|e| {
                    e.urefs_receive > 0 || matches!(e.kind, PortKind::PortSet(_))
                });
                if !still_alive {
                    return MACH_RCV_PORT_DIED;
                }
                if space.find_ready_port(rcv_name).is_none() && res.timed_out() {
                    return MACH_RCV_TIMED_OUT;
                }
            } else {
                space = g.cvar.wait(space).unwrap();
                let still_alive = space.ports.get(&rcv_name).is_some_and(|e| {
                    e.urefs_receive > 0 || matches!(e.kind, PortKind::PortSet(_))
                });
                if !still_alive {
                    return MACH_RCV_PORT_DIED;
                }
            }
        };

        let context = space
            .ports
            .get(&ready_port)
            .map(|e| e.context)
            .unwrap_or(0);
        let front = space
            .ports
            .get(&ready_port)
            .and_then(|e| e.queue.front())
            .cloned()
            .unwrap();
        let trailer = build_trailer(trailer_kind, &front, context);
        let total_needed = front.bytes.len() + trailer.len();

        if (rcv_size as usize) < total_needed {
            if (option & MACH_RCV_LARGE) != 0 {
                // Leave message in queue, write header with needed size
                let hdr_len = core::mem::size_of::<MachMsgHeader>();
                if (rcv_size as usize) >= hdr_len {
                    let mut hdr = unsafe {
                        core::ptr::read_unaligned(front.bytes.as_ptr() as *const MachMsgHeader)
                    };
                    hdr.msgh_size = front.bytes.len() as u32;
                    hdr.msgh_local_port = front.dest_port;
                    if (option & MACH_RCV_LARGE_IDENTITY) != 0 {
                        hdr.msgh_remote_port = front.sender_reply_port;
                    }
                    unsafe {
                        core::ptr::write_unaligned(msg as *mut MachMsgHeader, hdr);
                    }
                }
                return MACH_RCV_TOO_LARGE;
            } else {
                // Pop and discard when MACH_RCV_LARGE is not set
                if let Some(e) = space.ports.get_mut(&ready_port) {
                    e.queue.pop_front();
                }
                g.cvar.notify_all();
                return MACH_RCV_TOO_LARGE;
            }
        }

        let stored = space
            .ports
            .get_mut(&ready_port)
            .and_then(|e| e.queue.pop_front())
            .unwrap();
        g.cvar.notify_all();
        drop(space);

        let dst = msg as *mut u8;
        unsafe {
            core::ptr::copy_nonoverlapping(stored.bytes.as_ptr(), dst, stored.bytes.len());
            core::ptr::copy_nonoverlapping(
                trailer.as_ptr(),
                dst.add(stored.bytes.len()),
                trailer.len(),
            );
            let mut hdr = core::ptr::read_unaligned(dst as *const MachMsgHeader);
            let new_remote_bits = translate_sent_right_to_received(stored.sender_local_disp);
            let new_local_bits = translate_sent_right_to_received(stored.sender_remote_disp);
            let complex_bit = hdr.msgh_bits & MACH_MSGH_BITS_COMPLEX;
            hdr.msgh_bits = complex_bit | (new_local_bits << 8) | new_remote_bits;
            hdr.msgh_size = stored.bytes.len() as u32;
            hdr.msgh_remote_port = stored.sender_reply_port;
            hdr.msgh_local_port = stored.dest_port;
            core::ptr::write_unaligned(dst as *mut MachMsgHeader, hdr);

            let desc_offsets = if (hdr.msgh_bits & MACH_MSGH_BITS_COMPLEX) != 0 {
                compute_descriptor_offsets(&stored.bytes).unwrap_or_default()
            } else {
                Vec::new()
            };

            for ool in stored.ools {
                match ool {
                    StoredOol::Empty { desc_index } => {
                        let Some(&off) = desc_offsets.get(desc_index) else {
                            continue;
                        };
                        if off + 16 <= stored.bytes.len() {
                            core::ptr::write_unaligned(dst.add(off) as *mut u64, 0u64);
                            *dst.add(off + 8) = 0;
                        }
                    }
                    StoredOol::Bytes { desc_index, data } => {
                        let Some(&off) = desc_offsets.get(desc_index) else {
                            continue;
                        };
                        if off + 16 <= stored.bytes.len() {
                            if data.is_empty() {
                                core::ptr::write_unaligned(dst.add(off) as *mut u64, 0u64);
                                *dst.add(off + 8) = 0;
                            } else {
                                let ptr = alloc_vm_bytes(data.len());
                                if !ptr.is_null() {
                                    core::ptr::copy_nonoverlapping(data.as_ptr(), ptr, data.len());
                                    core::ptr::write_unaligned(
                                        dst.add(off) as *mut u64,
                                        ptr as u64,
                                    );
                                    *dst.add(off + 8) = 1;
                                } else {
                                    core::ptr::write_unaligned(dst.add(off) as *mut u64, 0u64);
                                    *dst.add(off + 8) = 0;
                                }
                            }
                        }
                    }
                    StoredOol::Ports { desc_index, ports } => {
                        let Some(&off) = desc_offsets.get(desc_index) else {
                            continue;
                        };
                        if off + 16 <= stored.bytes.len() {
                            if ports.is_empty() {
                                core::ptr::write_unaligned(dst.add(off) as *mut u64, 0u64);
                                *dst.add(off + 8) = 0;
                            } else {
                                let ptr = alloc_vm_bytes(ports.len() * 4) as *mut u32;
                                if !ptr.is_null() {
                                    for (i, p) in ports.into_iter().enumerate() {
                                        core::ptr::write_unaligned(ptr.add(i), p);
                                    }
                                    core::ptr::write_unaligned(
                                        dst.add(off) as *mut u64,
                                        ptr as u64,
                                    );
                                    *dst.add(off + 8) = 1;
                                } else {
                                    core::ptr::write_unaligned(dst.add(off) as *mut u64, 0u64);
                                    *dst.add(off + 8) = 0;
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    MACH_MSG_SUCCESS
}

pub extern "C" fn darwin_mach_msg_overwrite(
    msg: *mut c_void,
    option: u32,
    send_size: u32,
    rcv_size: u32,
    rcv_name: u32,
    timeout: u32,
    notify: u32,
    _rcv_msg: *mut c_void,
    _rcv_limit: u32,
) -> c_int {
    darwin_mach_msg(msg, option, send_size, rcv_size, rcv_name, timeout, notify)
}

pub extern "C" fn darwin_mach_msg_send(msg: *mut MachMsgHeader) -> c_int {
    if msg.is_null() {
        return MACH_SEND_INVALID_DATA;
    }
    let size = unsafe { (*msg).msgh_size };
    darwin_mach_msg(
        msg as *mut c_void,
        MACH_SEND_MSG,
        size,
        0,
        MACH_PORT_NULL,
        0,
        MACH_PORT_NULL,
    )
}

pub extern "C" fn darwin_mach_msg_receive(msg: *mut MachMsgHeader) -> c_int {
    if msg.is_null() {
        return MACH_RCV_INVALID_DATA;
    }
    let (size, port) = unsafe { ((*msg).msgh_size, (*msg).msgh_local_port) };
    darwin_mach_msg(
        msg as *mut c_void,
        MACH_RCV_MSG,
        0,
        size,
        port,
        0,
        MACH_PORT_NULL,
    )
}

pub(super) fn destroy_port_by_disp(port: u32, disp: u32) {
    if port == MACH_PORT_NULL || port == MACH_PORT_DEAD {
        return;
    }
    match disp {
        MACH_MSG_TYPE_MOVE_SEND => {
            darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, port);
        }
        MACH_MSG_TYPE_MOVE_SEND_ONCE => {
            darwin_mach_port_mod_refs(MACH_TASK_SELF_PORT, port, MACH_PORT_RIGHT_SEND_ONCE, -1);
        }
        MACH_MSG_TYPE_MOVE_RECEIVE => {
            darwin_mach_port_mod_refs(MACH_TASK_SELF_PORT, port, MACH_PORT_RIGHT_RECEIVE, -1);
        }
        _ => {}
    }
}

pub extern "C" fn darwin_mach_msg_destroy(msg: *mut MachMsgHeader) {
    if msg.is_null() {
        return;
    }
    let hdr = unsafe { core::ptr::read_unaligned(msg) };
    let remote_disp = hdr.msgh_bits & 0x1f;
    let local_disp = (hdr.msgh_bits >> 8) & 0x1f;
    let voucher_disp = (hdr.msgh_bits >> 16) & 0x1f;
    destroy_port_by_disp(hdr.msgh_remote_port, remote_disp);
    destroy_port_by_disp(hdr.msgh_local_port, local_disp);
    if hdr.msgh_voucher_port != MACH_PORT_NULL {
        destroy_port_by_disp(hdr.msgh_voucher_port, voucher_disp);
    }

    if (hdr.msgh_bits & MACH_MSGH_BITS_COMPLEX) != 0 {
        let msg_len = hdr.msgh_size as usize;
        if msg_len >= 28 {
            let bytes = unsafe { core::slice::from_raw_parts(msg as *const u8, msg_len) };
            if let Ok(offsets) = compute_descriptor_offsets(bytes) {
                for off in offsets {
                    match bytes[off + 11] {
                        MACH_MSG_PORT_DESCRIPTOR => {
                            let pname = u32::from_le_bytes(bytes[off..off + 4].try_into().unwrap());
                            let disp = bytes[off + 10] as u32;
                            destroy_port_by_disp(pname, disp);
                        }
                        MACH_MSG_OOL_DESCRIPTOR | MACH_MSG_OOL_VOLATILE_DESCRIPTOR => {
                            let addr = unsafe {
                                core::ptr::read_unaligned(bytes.as_ptr().add(off) as *const u64)
                            };
                            let deallocate = bytes[off + 8];
                            let size =
                                u32::from_le_bytes(bytes[off + 12..off + 16].try_into().unwrap())
                                    as u64;
                            if deallocate != 0 && addr != 0 && size > 0 {
                                darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, addr, size);
                            }
                        }
                        MACH_MSG_OOL_PORTS_DESCRIPTOR => {
                            let addr = unsafe {
                                core::ptr::read_unaligned(bytes.as_ptr().add(off) as *const u64)
                            };
                            let deallocate = bytes[off + 8];
                            let disp = bytes[off + 10] as u32;
                            let count =
                                u32::from_le_bytes(bytes[off + 12..off + 16].try_into().unwrap())
                                    as usize;
                            if addr != 0 && count > 0 {
                                for i in 0..count {
                                    let p = unsafe {
                                        core::ptr::read_unaligned((addr as *const u32).add(i))
                                    };
                                    destroy_port_by_disp(p, disp);
                                }
                                if deallocate != 0 {
                                    darwin_mach_vm_deallocate(
                                        MACH_TASK_SELF_PORT,
                                        addr,
                                        (count as u64) * 4,
                                    );
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
    }
}

pub extern "C" fn darwin_voucher_mach_msg_set(_msg: *mut c_void) -> c_int {
    0
}

pub extern "C" fn darwin_mach_reply_port() -> u32 {
    let mut name = MACH_PORT_NULL;
    darwin_mach_port_allocate(MACH_TASK_SELF_PORT, MACH_PORT_RIGHT_RECEIVE, &raw mut name);
    name
}

pub extern "C" fn darwin_mig_get_reply_port() -> u32 {
    THREAD_MIG_REPLY_PORT.with(|cell| {
        let p = cell.get();
        if p != MACH_PORT_NULL {
            p
        } else {
            let np = darwin_mach_reply_port();
            cell.set(np);
            np
        }
    })
}

pub extern "C" fn darwin_mig_dealloc_reply_port(reply_port: u32) {
    THREAD_MIG_REPLY_PORT.with(|cell| {
        if cell.get() == reply_port {
            cell.set(MACH_PORT_NULL);
        }
    });
    if reply_port != MACH_PORT_NULL {
        darwin_mach_port_destroy(MACH_TASK_SELF_PORT, reply_port);
    }
}

pub extern "C" fn darwin_mig_put_reply_port(reply_port: u32) {
    THREAD_MIG_REPLY_PORT.with(|cell| {
        if cell.get() == MACH_PORT_NULL {
            cell.set(reply_port);
        }
    });
}

pub extern "C" fn darwin_mach_error_string(err: c_int) -> *const c_char {
    match err {
        KERN_SUCCESS => c"success".as_ptr(),
        KERN_INVALID_ADDRESS => c"(os/kern) invalid address".as_ptr(),
        KERN_PROTECTION_FAILURE => c"(os/kern) protection failure".as_ptr(),
        KERN_NO_SPACE => c"(os/kern) no space available".as_ptr(),
        KERN_INVALID_ARGUMENT => c"(os/kern) invalid argument".as_ptr(),
        KERN_FAILURE => c"(os/kern) failure".as_ptr(),
        KERN_INVALID_NAME => c"(os/kern) invalid name".as_ptr(),
        KERN_INVALID_RIGHT => c"(os/kern) invalid right".as_ptr(),
        KERN_INVALID_VALUE => c"(os/kern) invalid value".as_ptr(),
        KERN_RIGHT_EXISTS => c"(os/kern) right exists".as_ptr(),
        MACH_SEND_TIMED_OUT => c"(ipc/send) timed out".as_ptr(),
        MACH_SEND_INVALID_DEST => c"(ipc/send) invalid destination port".as_ptr(),
        MACH_RCV_TIMED_OUT => c"(ipc/rcv) timed out".as_ptr(),
        MACH_RCV_TOO_LARGE => c"(ipc/rcv) msg too large".as_ptr(),
        MACH_RCV_INVALID_NAME => c"(ipc/rcv) invalid name".as_ptr(),
        _ => c"(os/kern) unknown error".as_ptr(),
    }
}

pub extern "C" fn darwin_mach_error(_str_prefix: *const c_char, _err: c_int) {}

pub extern "C" fn darwin_audit_token_to_pid(atoken: AuditToken) -> c_int {
    atoken.val[5] as c_int
}
