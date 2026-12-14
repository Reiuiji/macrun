use super::*;

pub(super) fn prepare_wire_msg_from_raw(
    space: &mut MachPortSpace,
    msg_bytes: Vec<u8>,
    remote_disp: u32,
    local_disp: u32,
    reply_port: u32,
    sender_pid: u32,
    sender_uid: u32,
    sender_euid: u32,
    sender_gid: u32,
    sender_egid: u32,
    pre_ools: Option<&[StoredOol]>,
    dest_check: Option<(u32, u32)>,
) -> Result<PreparedWireMsg, c_int> {
    if msg_bytes.len() < core::mem::size_of::<MachMsgHeader>() {
        return Err(MACH_SEND_INVALID_HEADER);
    }

    let is_forwarding = pre_ools.is_some();
    let hdr = unsafe { core::ptr::read_unaligned(msg_bytes.as_ptr() as *const MachMsgHeader) };

    let mut ools = Vec::new();
    let mut dealloc_ranges = Vec::new();
    let mut export_requests: Vec<(ExportSlot, u32, u32, u32)> = Vec::new();

    if reply_port != MACH_PORT_NULL && local_disp != 0 {
        let export_disp = if is_forwarding {
            translate_sent_right_to_received(local_disp)
        } else {
            local_disp
        };
        export_requests.push((ExportSlot::ReplyPort, reply_port, export_disp, local_disp));
    }

    // Phase 1: Validate descriptor offsets, types, and non-null OOL pointers, and copy OOL data
    // BEFORE mutating any port rights or allocating any FDs.
    if (hdr.msgh_bits & MACH_MSGH_BITS_COMPLEX) != 0 {
        let desc_offsets = compute_descriptor_offsets(&msg_bytes)?;
        for (desc_index, &off) in desc_offsets.iter().enumerate() {
            let desc_type = msg_bytes[off + 11];
            match desc_type {
                MACH_MSG_PORT_DESCRIPTOR => {
                    let pname = u32::from_le_bytes(msg_bytes[off..off + 4].try_into().unwrap());
                    let disp = msg_bytes[off + 10] as u32;
                    let export_disp = if is_forwarding {
                        translate_sent_right_to_received(disp)
                    } else {
                        disp
                    };
                    export_requests.push((
                        ExportSlot::PortDesc {
                            desc_index: desc_index as u32,
                        },
                        pname,
                        export_disp,
                        disp,
                    ));
                }
                MACH_MSG_OOL_DESCRIPTOR | MACH_MSG_OOL_VOLATILE_DESCRIPTOR => {
                    let bytes = if let Some(stored) = pre_ools {
                        stored
                            .iter()
                            .find_map(|o| match o {
                                StoredOol::Bytes {
                                    desc_index: idx,
                                    data,
                                } if *idx == desc_index => Some(data.clone()),
                                StoredOol::Empty { desc_index: idx } if *idx == desc_index => {
                                    Some(Vec::new())
                                }
                                _ => None,
                            })
                            .unwrap_or_default()
                    } else {
                        let addr = unsafe {
                            core::ptr::read_unaligned(msg_bytes.as_ptr().add(off) as *const u64)
                        };
                        let deallocate = msg_bytes[off + 8];
                        let size = u32::from_le_bytes(
                            msg_bytes[off + 12..off + 16].try_into().unwrap(),
                        ) as usize;
                        if size > 0 && addr == 0 {
                            return Err(MACH_SEND_INVALID_DATA);
                        }
                        let mut v = vec![0u8; size];
                        if size > 0 {
                            unsafe {
                                core::ptr::copy_nonoverlapping(
                                    addr as *const u8,
                                    v.as_mut_ptr(),
                                    size,
                                );
                            }
                            if deallocate != 0 {
                                dealloc_ranges.push((addr, size as u64));
                            }
                        }
                        v
                    };
                    ools.push(OutgoingOol::Inline {
                        desc_index: desc_index as u32,
                        bytes,
                    });
                }
                MACH_MSG_OOL_PORTS_DESCRIPTOR => {
                    let disp = msg_bytes[off + 10] as u32;
                    let export_disp = if is_forwarding {
                        translate_sent_right_to_received(disp)
                    } else {
                        disp
                    };
                    let ports_vec = if let Some(stored) = pre_ools {
                        stored
                            .iter()
                            .find_map(|o| match o {
                                StoredOol::Ports {
                                    desc_index: idx,
                                    ports,
                                } if *idx == desc_index => Some(ports.clone()),
                                StoredOol::Empty { desc_index: idx } if *idx == desc_index => {
                                    Some(Vec::new())
                                }
                                _ => None,
                            })
                            .unwrap_or_default()
                    } else {
                        let addr = unsafe {
                            core::ptr::read_unaligned(msg_bytes.as_ptr().add(off) as *const u64)
                        };
                        let deallocate = msg_bytes[off + 8];
                        let count = u32::from_le_bytes(
                            msg_bytes[off + 12..off + 16].try_into().unwrap(),
                        ) as usize;
                        if count > 0 && addr == 0 {
                            return Err(MACH_SEND_INVALID_DATA);
                        }
                        let mut pv = Vec::with_capacity(count);
                        for i in 0..count {
                            let p = unsafe {
                                core::ptr::read_unaligned((addr as *const u32).add(i))
                            };
                            pv.push(p);
                        }
                        if count > 0 && deallocate != 0 {
                            dealloc_ranges.push((addr, (count as u64) * 4));
                        }
                        pv
                    };

                    for (ool_idx, pname) in ports_vec.into_iter().enumerate() {
                        export_requests.push((
                            ExportSlot::OolPort {
                                desc_index: desc_index as u32,
                                ool_port_index: ool_idx as u32,
                            },
                            pname,
                            export_disp,
                            disp,
                        ));
                    }
                }
                _ => return Err(MACH_SEND_INVALID_DATA),
            }
        }
    }

    // Phase 2: Cumulative port-right availability check (when not forwarding already-queued msgs).
    if !is_forwarding {
        let mut sim: HashMap<u32, SimPortState> = HashMap::new();
        if let Some((dest_port, dest_disp)) = dest_check {
            validate_port_transfer_step(space, &mut sim, dest_port, dest_disp, false)?;
        }
        for &(_, port, export_disp, _) in &export_requests {
            validate_port_transfer_step(space, &mut sim, port, export_disp, false)?;
        }
    }

    // Phase 3: Allocate all needed FDs (dup_cloexec / socketpair) WITHOUT mutating `space.ports`.
    // If any FD allocation fails, close all newly created FDs and return Err cleanly.
    let mut created_fds: Vec<c_int> = Vec::new();
    let mut fds_to_send: Vec<c_int> = Vec::new();
    let mut new_recv_fds: Vec<(c_int, u32)> = Vec::new();
    let mut port_transfers: Vec<WirePortTransfer> = Vec::new();
    let mut staged_mutations: Vec<StagedPortMutation> = Vec::new();
    let mut staged_move_recv_send_fds: HashMap<u32, c_int> = HashMap::new();
    let mut staged_send_dec: HashMap<u32, u32> = HashMap::new();
    let mut staged_send_once_dec: HashMap<u32, u32> = HashMap::new();
    let mut staged_extra_recv_fds: HashMap<u32, usize> = HashMap::new();

    let mut has_reply_port = 0u8;
    let mut reply_port_disp = 0u8;

    let close_created = |fds: Vec<c_int>| {
        for fd in fds {
            close_fd(fd);
        }
    };

    for (slot, port, disp, orig_disp) in export_requests {
        let translated = translate_sent_right_to_received(disp) as u8;
        let export_res: Result<(u8, u8, u32, i32, u64), c_int> = if port == MACH_PORT_NULL {
            Ok((TRANSFER_KIND_NULL_OR_DEAD, translated, 0, -1, 0))
        } else if port == MACH_PORT_DEAD {
            Ok((TRANSFER_KIND_NULL_OR_DEAD, translated, u32::MAX, -1, 0))
        } else if let Some(&staged_sfd) = staged_move_recv_send_fds.get(&port) {
            let entry = space.ports.get(&port);
            let avail_send = entry
                .map(|e| e.urefs_send.saturating_sub(*staged_send_dec.get(&port).unwrap_or(&0)))
                .unwrap_or(0);
            let avail_so = entry
                .map(|e| {
                    e.urefs_send_once
                        .saturating_sub(*staged_send_once_dec.get(&port).unwrap_or(&0))
                })
                .unwrap_or(0);
            let ok = match disp {
                MACH_MSG_TYPE_COPY_SEND | MACH_MSG_TYPE_MOVE_SEND => avail_send > 0,
                MACH_MSG_TYPE_MOVE_SEND_ONCE => avail_so > 0,
                _ => false,
            };
            if !ok {
                Err(MACH_SEND_INVALID_DATA)
            } else if let Ok(dup_fd) = dup_cloexec(staged_sfd) {
                created_fds.push(dup_fd);
                let idx = fds_to_send.len() as i32;
                fds_to_send.push(dup_fd);
                if disp == MACH_MSG_TYPE_MOVE_SEND {
                    *staged_send_dec.entry(port).or_insert(0) += 1;
                    staged_mutations.push(StagedPortMutation::DecrementSend { port });
                } else if disp == MACH_MSG_TYPE_MOVE_SEND_ONCE {
                    *staged_send_once_dec.entry(port).or_insert(0) += 1;
                    staged_mutations.push(StagedPortMutation::DecrementSendOnce { port });
                }
                Ok((TRANSFER_KIND_SEND, translated, 0, idx, 0))
            } else {
                Err(MACH_SEND_INVALID_DATA)
            }
        } else if let Some(entry) = space.ports.get(&port) {
            let has_listener = space.service_sockets.contains_key(&port);
            let avail_send = entry
                .urefs_send
                .saturating_sub(*staged_send_dec.get(&port).unwrap_or(&0));
            let avail_so = entry
                .urefs_send_once
                .saturating_sub(*staged_send_once_dec.get(&port).unwrap_or(&0));
            match entry.kind {
                PortKind::MemoryEntry {
                    fd,
                    max_prot,
                    base_offset,
                } => {
                    let ok = match disp {
                        MACH_MSG_TYPE_COPY_SEND | MACH_MSG_TYPE_MOVE_SEND | MACH_MSG_TYPE_MAKE_SEND => {
                            avail_send > 0
                        }
                        _ => false,
                    };
                    if !ok {
                        Err(MACH_SEND_INVALID_DATA)
                    } else if let Ok(dup_fd) = dup_cloexec(fd) {
                        created_fds.push(dup_fd);
                        let idx = fds_to_send.len() as i32;
                        fds_to_send.push(dup_fd);
                        if disp == MACH_MSG_TYPE_MOVE_SEND {
                            *staged_send_dec.entry(port).or_insert(0) += 1;
                            staged_mutations.push(StagedPortMutation::DecrementSend { port });
                        }
                        Ok((
                            TRANSFER_KIND_MEMORY_ENTRY,
                            translated,
                            max_prot,
                            idx,
                            base_offset,
                        ))
                    } else {
                        Err(MACH_SEND_INVALID_DATA)
                    }
                }
                PortKind::FilePort(fd) => {
                    let ok = match disp {
                        MACH_MSG_TYPE_COPY_SEND | MACH_MSG_TYPE_MOVE_SEND | MACH_MSG_TYPE_MAKE_SEND => {
                            avail_send > 0
                        }
                        _ => false,
                    };
                    if !ok {
                        Err(MACH_SEND_INVALID_DATA)
                    } else if let Ok(dup_fd) = dup_cloexec(fd) {
                        created_fds.push(dup_fd);
                        let idx = fds_to_send.len() as i32;
                        fds_to_send.push(dup_fd);
                        if disp == MACH_MSG_TYPE_MOVE_SEND {
                            *staged_send_dec.entry(port).or_insert(0) += 1;
                            staged_mutations.push(StagedPortMutation::DecrementSend { port });
                        }
                        Ok((TRANSFER_KIND_FILE_PORT, translated, 0, idx, 0))
                    } else {
                        Err(MACH_SEND_INVALID_DATA)
                    }
                }
                PortKind::RemoteSend { send_fd } => {
                    let ok = match disp {
                        MACH_MSG_TYPE_COPY_SEND | MACH_MSG_TYPE_MOVE_SEND => avail_send > 0,
                        MACH_MSG_TYPE_MOVE_SEND_ONCE => avail_so > 0,
                        _ => false,
                    };
                    if !ok {
                        Err(MACH_SEND_INVALID_DATA)
                    } else if let Ok(dup_fd) = dup_cloexec(send_fd) {
                        created_fds.push(dup_fd);
                        let idx = fds_to_send.len() as i32;
                        fds_to_send.push(dup_fd);
                        if disp == MACH_MSG_TYPE_MOVE_SEND {
                            *staged_send_dec.entry(port).or_insert(0) += 1;
                            staged_mutations.push(StagedPortMutation::DecrementSend { port });
                        } else if disp == MACH_MSG_TYPE_MOVE_SEND_ONCE {
                            *staged_send_once_dec.entry(port).or_insert(0) += 1;
                            staged_mutations.push(StagedPortMutation::DecrementSendOnce { port });
                        }
                        Ok((TRANSFER_KIND_SEND, translated, 0, idx, 0))
                    } else {
                        Err(MACH_SEND_INVALID_DATA)
                    }
                }
                PortKind::Normal => {
                    if disp == MACH_MSG_TYPE_MOVE_RECEIVE {
                        if entry.urefs_receive == 0 {
                            Err(MACH_SEND_INVALID_DATA)
                        } else {
                            let mut sv = [-1i32; 2];
                            if unsafe {
                                socketpair(
                                    AF_UNIX,
                                    SOCK_STREAM_OR_SEQPACKET | SOCK_CLOEXEC,
                                    0,
                                    sv.as_mut_ptr(),
                                )
                            } != 0
                            {
                                Err(MACH_SEND_INVALID_DATA)
                            } else {
                                let (send_fd, recv_fd) = (sv[0], sv[1]);
                                created_fds.push(send_fd);
                                created_fds.push(recv_fd);
                                staged_move_recv_send_fds.insert(port, send_fd);

                                let extra_rfds = *staged_extra_recv_fds.get(&port).unwrap_or(&0);
                                let keep_remote = avail_send > 0
                                    || avail_so > 0
                                    || entry.remote_recv_fds + extra_rfds > 0
                                    || has_listener;
                                let dup_fwd_fd = if keep_remote && !entry.queue.is_empty() {
                                    dup_cloexec(send_fd).ok().inspect(|&dfd| created_fds.push(dfd))
                                } else {
                                    None
                                };
                                staged_mutations.push(StagedPortMutation::MoveReceiveNormal {
                                    port,
                                    send_fd,
                                    dup_fwd_fd,
                                });
                                let idx = fds_to_send.len() as i32;
                                fds_to_send.push(recv_fd);
                                Ok((TRANSFER_KIND_RECEIVE, translated, 0, idx, 0))
                            }
                        }
                    } else {
                        let ok = match disp {
                            MACH_MSG_TYPE_MAKE_SEND | MACH_MSG_TYPE_MAKE_SEND_ONCE => {
                                entry.urefs_receive > 0
                            }
                            MACH_MSG_TYPE_COPY_SEND | MACH_MSG_TYPE_MOVE_SEND => avail_send > 0,
                            MACH_MSG_TYPE_MOVE_SEND_ONCE => avail_so > 0,
                            _ => false,
                        };
                        if !ok {
                            Err(MACH_SEND_INVALID_DATA)
                        } else {
                            let mut sv = [-1i32; 2];
                            if unsafe {
                                socketpair(
                                    AF_UNIX,
                                    SOCK_STREAM_OR_SEQPACKET | SOCK_CLOEXEC,
                                    0,
                                    sv.as_mut_ptr(),
                                )
                            } != 0
                            {
                                Err(MACH_SEND_INVALID_DATA)
                            } else {
                                let (send_fd, recv_fd) = (sv[0], sv[1]);
                                created_fds.push(send_fd);
                                created_fds.push(recv_fd);
                                *staged_extra_recv_fds.entry(port).or_insert(0) += 1;
                                new_recv_fds.push((recv_fd, port));
                                let idx = fds_to_send.len() as i32;
                                fds_to_send.push(send_fd);
                                staged_mutations.push(StagedPortMutation::AddRemoteRecvFd { port });
                                if disp == MACH_MSG_TYPE_MOVE_SEND {
                                    *staged_send_dec.entry(port).or_insert(0) += 1;
                                    staged_mutations.push(StagedPortMutation::DecrementSend { port });
                                } else if disp == MACH_MSG_TYPE_MOVE_SEND_ONCE {
                                    *staged_send_once_dec.entry(port).or_insert(0) += 1;
                                    staged_mutations
                                        .push(StagedPortMutation::DecrementSendOnce { port });
                                }
                                Ok((TRANSFER_KIND_SEND, translated, 0, idx, 0))
                            }
                        }
                    }
                }
                PortKind::PortSet(_) | PortKind::ThreadPort(_) => Err(MACH_SEND_INVALID_DATA),
            }
        } else {
            Err(MACH_SEND_INVALID_DATA)
        };

        let (kind, tdisp, max_prot, fd_index, mem_offset) = match export_res {
            Ok(v) => v,
            Err(_) if is_forwarding => (
                TRANSFER_KIND_NULL_OR_DEAD,
                translate_sent_right_to_received(orig_disp) as u8,
                u32::MAX,
                -1,
                0,
            ),
            Err(e) => {
                close_created(created_fds);
                return Err(e);
            }
        };

        match slot {
            ExportSlot::ReplyPort => {
                if kind == TRANSFER_KIND_NULL_OR_DEAD {
                    has_reply_port = 2;
                    reply_port_disp = tdisp;
                } else {
                    has_reply_port = 1;
                    reply_port_disp = tdisp;
                }
            }
            ExportSlot::PortDesc { desc_index } => {
                port_transfers.push(WirePortTransfer {
                    desc_index,
                    ool_port_index: u32::MAX,
                    kind,
                    disposition: tdisp,
                    max_prot,
                    fd_index,
                    mem_offset,
                });
            }
            ExportSlot::OolPort {
                desc_index,
                ool_port_index,
            } => {
                port_transfers.push(WirePortTransfer {
                    desc_index,
                    ool_port_index,
                    kind,
                    disposition: tdisp,
                    max_prot,
                    fd_index,
                    mem_offset,
                });
            }
        }
    }

    // Phase 4: Commit all staged `space.ports` mutations (now 100% infallible).
    let mut pending_forwards: Vec<(c_int, u32, Vec<StoredMachMsg>)> = Vec::new();
    for m in staged_mutations {
        match m {
            StagedPortMutation::AddRemoteRecvFd { port } => {
                if let Some(entry) = space.ports.get_mut(&port) {
                    entry.remote_recv_fds += 1;
                }
            }
            StagedPortMutation::DecrementSend { port } => {
                if let Some(entry) = space.ports.get_mut(&port) {
                    if entry.urefs_send > 0 {
                        entry.urefs_send -= 1;
                    }
                    let _ = space.cleanup_if_empty(port);
                }
            }
            StagedPortMutation::DecrementSendOnce { port } => {
                if let Some(entry) = space.ports.get_mut(&port) {
                    if entry.urefs_send_once > 0 {
                        entry.urefs_send_once -= 1;
                    }
                    let _ = space.cleanup_if_empty(port);
                }
            }
            StagedPortMutation::MoveReceiveNormal {
                port,
                send_fd,
                dup_fwd_fd,
            } => {
                let has_listener = space.service_sockets.contains_key(&port);
                if let Some(entry) = space.ports.get_mut(&port) {
                    let queued: Vec<StoredMachMsg> = entry.queue.drain(..).collect();
                    entry.urefs_receive = 0;
                    let keep_remote = entry.urefs_send > 0
                        || entry.urefs_send_once > 0
                        || entry.remote_recv_fds > 0
                        || has_listener;
                    if keep_remote {
                        if !queued.is_empty() {
                            if let Some(dup_fwd) = dup_fwd_fd {
                                entry.forwarding_queued = true;
                                pending_forwards.push((dup_fwd, port, queued));
                            }
                        }
                        entry.kind = PortKind::RemoteSend { send_fd };
                    } else {
                        if let Some(dfd) = dup_fwd_fd {
                            close_fd(dfd);
                        }
                        if !queued.is_empty() {
                            pending_forwards.push((send_fd, 0, queued));
                        } else {
                            close_fd(send_fd);
                        }
                        let _ = space.cleanup_if_empty(port);
                    }
                } else {
                    if let Some(dfd) = dup_fwd_fd {
                        close_fd(dfd);
                    }
                    close_fd(send_fd);
                }
            }
        }
    }

    Ok(PreparedWireMsg {
        sender_pid,
        sender_uid,
        sender_euid,
        sender_gid,
        sender_egid,
        remote_disp,
        local_disp,
        has_reply_port,
        reply_port_disp,
        msg_bytes,
        port_transfers,
        ools,
        fds_to_send,
        dealloc_ranges,
        new_recv_fds,
        pending_forwards,
    })
}

pub(super) fn dispatch_prepared_wire_msg(
    target_fd: c_int,
    mut prep: PreparedWireMsg,
    timeout_ms: Option<u32>,
) -> Result<(), c_int> {
    // Register any new receive FDs created for reply/descriptor ports before sending
    for (rfd, port) in core::mem::take(&mut prep.new_recv_fds) {
        reactor_register_recv_fd(rfd, port);
    }

    // Forward any queued messages drained during MOVE_RECEIVE onto the new socketpair
    let forwards = core::mem::take(&mut prep.pending_forwards);
    for (fwd_fd, fwd_port, msgs) in forwards {
        for m in msgs {
            let fwd_prep = {
                let g = mach_global();
                let mut space = g.space.lock().unwrap();
                prepare_wire_msg_from_raw(
                    &mut space,
                    m.bytes,
                    m.sender_remote_disp,
                    m.sender_local_disp,
                    m.sender_reply_port,
                    m.sender_pid,
                    m.sender_uid,
                    m.sender_euid,
                    m.sender_gid,
                    m.sender_egid,
                    Some(&m.ools),
                    None,
                )
            };
            if let Ok(fp) = fwd_prep {
                let _ = dispatch_prepared_wire_msg(fwd_fd, fp, None);
            }
        }
        close_fd(fwd_fd);
        if fwd_port != 0 {
            let g = mach_global();
            let mut space = g.space.lock().unwrap();
            if let Some(entry) = space.ports.get_mut(&fwd_port) {
                entry.forwarding_queued = false;
            }
            g.cvar.notify_all();
        }
    }

    // Estimate serialized frame size; offload OOL payloads > 32 KiB total to memfd
    let inline_ool_total: usize = prep
        .ools
        .iter()
        .map(|o| match o {
            OutgoingOol::Inline { bytes, .. } => bytes.len(),
        })
        .sum();
    let base_len = 64 + prep.msg_bytes.len() + prep.port_transfers.len() * 26 + prep.ools.len() * 13;
    let use_memfd = base_len + inline_ool_total > WIRE_INLINE_OOL_LIMIT;

    let mut frame = Vec::with_capacity(base_len + if use_memfd { 0 } else { inline_ool_total });
    frame.extend_from_slice(&WIRE_MAGIC.to_le_bytes());
    frame.extend_from_slice(&WIRE_VERSION.to_le_bytes());
    frame.extend_from_slice(&0u16.to_le_bytes());
    frame.extend_from_slice(&prep.sender_pid.to_le_bytes());
    frame.extend_from_slice(&prep.sender_uid.to_le_bytes());
    frame.extend_from_slice(&prep.sender_euid.to_le_bytes());
    frame.extend_from_slice(&prep.sender_gid.to_le_bytes());
    frame.extend_from_slice(&prep.sender_egid.to_le_bytes());
    frame.extend_from_slice(&prep.remote_disp.to_le_bytes());
    frame.extend_from_slice(&prep.local_disp.to_le_bytes());
    frame.push(prep.has_reply_port);
    frame.push(prep.reply_port_disp);
    frame.extend_from_slice(&(prep.msg_bytes.len() as u32).to_le_bytes());
    frame.extend_from_slice(&prep.msg_bytes);
    frame.extend_from_slice(&(prep.port_transfers.len() as u32).to_le_bytes());
    for pt in &prep.port_transfers {
        frame.extend_from_slice(&pt.desc_index.to_le_bytes());
        frame.extend_from_slice(&pt.ool_port_index.to_le_bytes());
        frame.push(pt.kind);
        frame.push(pt.disposition);
        frame.extend_from_slice(&pt.max_prot.to_le_bytes());
        frame.extend_from_slice(&pt.fd_index.to_le_bytes());
        frame.extend_from_slice(&pt.mem_offset.to_le_bytes());
    }
    frame.extend_from_slice(&(prep.ools.len() as u32).to_le_bytes());
    for ool in &prep.ools {
        let OutgoingOol::Inline { desc_index, bytes } = ool;
        frame.extend_from_slice(&desc_index.to_le_bytes());
        frame.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
        if use_memfd && !bytes.is_empty() {
            match create_memfd_with_bytes(bytes) {
                Ok(mfd) => {
                    let idx = prep.fds_to_send.len() as i32;
                    prep.fds_to_send.push(mfd);
                    frame.push(1u8);
                    frame.extend_from_slice(&idx.to_le_bytes());
                }
                Err(_) => {
                    frame.push(0u8);
                    frame.extend_from_slice(&(-1i32).to_le_bytes());
                    frame.extend_from_slice(bytes);
                }
            }
        } else {
            frame.push(0u8);
            frame.extend_from_slice(&(-1i32).to_le_bytes());
            frame.extend_from_slice(bytes);
        }
    }

    let send_res = send_seqpacket_with_fds(target_fd, &frame, &prep.fds_to_send, timeout_ms);
    for fd in prep.fds_to_send.drain(..) {
        close_fd(fd);
    }
    if send_res.is_ok() {
        for (addr, size) in prep.dealloc_ranges.drain(..) {
            darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, addr, size);
        }
    }
    send_res
}

pub(super) struct WireReader<'a> {
    pub(super) buf: &'a [u8],
    pub(super) pos: usize,
}

impl<'a> WireReader<'a> {
    fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }
    fn read_u8(&mut self) -> Option<u8> {
        let b = *self.buf.get(self.pos)?;
        self.pos += 1;
        Some(b)
    }
    fn read_u16(&mut self) -> Option<u16> {
        let s = self.buf.get(self.pos..self.pos + 2)?;
        self.pos += 2;
        Some(u16::from_le_bytes(s.try_into().unwrap()))
    }
    fn read_u32(&mut self) -> Option<u32> {
        let s = self.buf.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        Some(u32::from_le_bytes(s.try_into().unwrap()))
    }
    fn read_i32(&mut self) -> Option<i32> {
        let s = self.buf.get(self.pos..self.pos + 4)?;
        self.pos += 4;
        Some(i32::from_le_bytes(s.try_into().unwrap()))
    }
    fn read_u64(&mut self) -> Option<u64> {
        let s = self.buf.get(self.pos..self.pos + 8)?;
        self.pos += 8;
        Some(u64::from_le_bytes(s.try_into().unwrap()))
    }
    fn read_bytes(&mut self, len: usize) -> Option<&'a [u8]> {
        let end = self.pos.checked_add(len)?;
        let s = self.buf.get(self.pos..end)?;
        self.pos = end;
        Some(s)
    }
}

pub(super) fn deliver_wire_frame(target_port: u32, frame_bytes: &[u8], scm_fds: &[c_int]) {
    let close_all = |taken: &[bool]| {
        for (i, &fd) in scm_fds.iter().enumerate() {
            if !taken.get(i).copied().unwrap_or(false) {
                close_fd(fd);
            }
        }
    };

    let mut r = WireReader::new(frame_bytes);
    let Some(magic) = r.read_u32() else {
        close_all(&[]);
        return;
    };
    let Some(version) = r.read_u16() else {
        close_all(&[]);
        return;
    };
    let Some(_flags) = r.read_u16() else {
        close_all(&[]);
        return;
    };
    if magic != WIRE_MAGIC || version != WIRE_VERSION {
        close_all(&[]);
        return;
    }

    let (Some(sender_pid), Some(sender_uid), Some(sender_euid), Some(sender_gid), Some(sender_egid)) =
        (r.read_u32(), r.read_u32(), r.read_u32(), r.read_u32(), r.read_u32())
    else {
        close_all(&[]);
        return;
    };
    let (Some(remote_disp), Some(local_disp)) = (r.read_u32(), r.read_u32()) else {
        close_all(&[]);
        return;
    };
    let (Some(has_reply_port), Some(reply_port_disp)) = (r.read_u8(), r.read_u8()) else {
        close_all(&[]);
        return;
    };
    let Some(msg_len) = r.read_u32() else {
        close_all(&[]);
        return;
    };
    let Some(msg_slice) = r.read_bytes(msg_len as usize) else {
        close_all(&[]);
        return;
    };
    let mut msg_bytes = msg_slice.to_vec();

    let Some(num_transfers) = r.read_u32() else {
        close_all(&[]);
        return;
    };
    let mut port_transfers = Vec::with_capacity((num_transfers as usize).min(4096));
    for _ in 0..num_transfers {
        let (
            Some(desc_index),
            Some(ool_port_index),
            Some(kind),
            Some(disposition),
            Some(max_prot),
            Some(fd_index),
            Some(mem_offset),
        ) = (
            r.read_u32(),
            r.read_u32(),
            r.read_u8(),
            r.read_u8(),
            r.read_u32(),
            r.read_i32(),
            r.read_u64(),
        )
        else {
            close_all(&[]);
            return;
        };
        port_transfers.push(WirePortTransfer {
            desc_index,
            ool_port_index,
            kind,
            disposition,
            max_prot,
            fd_index,
            mem_offset,
        });
    }

    let Some(num_ools) = r.read_u32() else {
        close_all(&[]);
        return;
    };
    let mut raw_ools: Vec<(u32, u32, u8, i32, Vec<u8>)> =
        Vec::with_capacity((num_ools as usize).min(4096));
    for _ in 0..num_ools {
        let (Some(desc_index), Some(size), Some(inline_or_memfd), Some(fd_index)) =
            (r.read_u32(), r.read_u32(), r.read_u8(), r.read_i32())
        else {
            close_all(&[]);
            return;
        };
        let bytes = if inline_or_memfd == 0 {
            let Some(s) = r.read_bytes(size as usize) else {
                close_all(&[]);
                return;
            };
            s.to_vec()
        } else {
            Vec::new()
        };
        raw_ools.push((desc_index, size, inline_or_memfd, fd_index, bytes));
    }

    // Check if target_port was converted to RemoteSend via MOVE_RECEIVE while frame was in-flight
    let fwd_fd = {
        let g = mach_global();
        let mut space = g.space.lock().unwrap();
        loop {
            match space.ports.get(&target_port) {
                Some(e) => match e.kind {
                    PortKind::RemoteSend { send_fd: _ } if e.forwarding_queued => {
                        space = g.cvar.wait(space).unwrap();
                    }
                    PortKind::RemoteSend { send_fd } => {
                        break dup_cloexec(send_fd).ok();
                    }
                    PortKind::Normal if e.urefs_receive > 0 => break None,
                    _ => {
                        drop(space);
                        close_all(&[]);
                        return;
                    }
                },
                None => {
                    drop(space);
                    close_all(&[]);
                    return;
                }
            }
        }
    };

    if let Some(target_fwd) = fwd_fd {
        let _ = send_seqpacket_with_fds(target_fwd, frame_bytes, scm_fds, None);
        close_fd(target_fwd);
        close_all(&[]);
        return;
    }

    // Read any memfd OOL payloads outside the `space` lock
    let mut ools: Vec<StoredOol> = Vec::with_capacity(raw_ools.len());
    for (desc_index, size, inline_or_memfd, fd_index, inline_bytes) in raw_ools {
        if size == 0 {
            ools.push(StoredOol::Empty {
                desc_index: desc_index as usize,
            });
        } else if inline_or_memfd == 0 {
            ools.push(StoredOol::Bytes {
                desc_index: desc_index as usize,
                data: inline_bytes,
            });
        } else if let Some(&mfd) = scm_fds.get(fd_index as usize) {
            let mut buf = vec![0u8; size as usize];
            if read_exact_fd(mfd, &mut buf).is_err() {
                close_all(&[]);
                return;
            }
            ools.push(StoredOol::Bytes {
                desc_index: desc_index as usize,
                data: buf,
            });
        } else {
            close_all(&[]);
            return;
        }
    }

    let mut fd_taken = vec![false; scm_fds.len()];
    let mut new_recv_fds: Vec<(c_int, u32)> = Vec::new();

    {
        let g = mach_global();
        let mut space = g.space.lock().unwrap();
        if !space
            .ports
            .get(&target_port)
            .is_some_and(|e| matches!(e.kind, PortKind::Normal) && e.urefs_receive > 0)
        {
            drop(space);
            close_all(&fd_taken);
            return;
        }

        let mut import_fd = |fd_index: i32, disp: u8, kind: u8, max_prot: u32, mem_offset: u64| -> u32 {
            if kind == TRANSFER_KIND_NULL_OR_DEAD {
                return if max_prot == u32::MAX {
                    MACH_PORT_DEAD
                } else {
                    MACH_PORT_NULL
                };
            }
            let Ok(idx) = usize::try_from(fd_index) else {
                return MACH_PORT_NULL;
            };
            let Some(&raw_fd) = scm_fds.get(idx) else {
                return MACH_PORT_NULL;
            };
            if raw_fd < 0 {
                return MACH_PORT_NULL;
            }
            let fd = if fd_taken[idx] {
                match dup_cloexec(raw_fd) {
                    Ok(d) => d,
                    Err(_) => return MACH_PORT_NULL,
                }
            } else {
                fd_taken[idx] = true;
                raw_fd
            };

            let p = space.alloc_name();
            match kind {
                TRANSFER_KIND_SEND => {
                    let mut entry = MachPortEntry::new(PortKind::RemoteSend { send_fd: fd });
                    if disp as u32 == MACH_MSG_TYPE_MOVE_SEND_ONCE {
                        entry.urefs_send_once = 1;
                    } else {
                        entry.urefs_send = 1;
                    }
                    space.ports.insert(p, entry);
                }
                TRANSFER_KIND_RECEIVE => {
                    let mut entry = MachPortEntry::new(PortKind::Normal);
                    entry.urefs_receive = 1;
                    space.ports.insert(p, entry);
                    new_recv_fds.push((fd, p));
                }
                TRANSFER_KIND_MEMORY_ENTRY => {
                    let mut entry = MachPortEntry::new(PortKind::MemoryEntry {
                        fd,
                        max_prot,
                        base_offset: mem_offset,
                    });
                    entry.urefs_send = 1;
                    space.ports.insert(p, entry);
                }
                TRANSFER_KIND_FILE_PORT => {
                    let mut entry = MachPortEntry::new(PortKind::FilePort(fd));
                    entry.urefs_send = 1;
                    space.ports.insert(p, entry);
                }
                _ => {
                    close_fd(fd);
                    return MACH_PORT_NULL;
                }
            }
            p
        };

        let desc_offsets = if msg_bytes.len() >= core::mem::size_of::<MachMsgHeader>() {
            let hdr =
                unsafe { core::ptr::read_unaligned(msg_bytes.as_ptr() as *const MachMsgHeader) };
            if (hdr.msgh_bits & MACH_MSGH_BITS_COMPLEX) != 0 {
                match compute_descriptor_offsets(&msg_bytes) {
                    Ok(offs) => offs,
                    Err(_) => {
                        drop(space);
                        close_all(&fd_taken);
                        return;
                    }
                }
            } else {
                Vec::new()
            }
        } else {
            Vec::new()
        };

        let reply_local = if has_reply_port == 1 {
            import_fd(0, reply_port_disp, TRANSFER_KIND_SEND, 0, 0)
        } else if has_reply_port == 2 {
            MACH_PORT_DEAD
        } else {
            MACH_PORT_NULL
        };

        let mut ool_port_groups: HashMap<usize, Vec<(u32, u32)>> = HashMap::new();
        for pt in &port_transfers {
            let local_p = import_fd(
                pt.fd_index,
                pt.disposition,
                pt.kind,
                pt.max_prot,
                pt.mem_offset,
            );
            let d_idx = pt.desc_index as usize;
            if let Some(&off) = desc_offsets.get(d_idx) {
                if pt.ool_port_index == u32::MAX {
                    if off + 12 <= msg_bytes.len() {
                        msg_bytes[off..off + 4].copy_from_slice(&local_p.to_le_bytes());
                        msg_bytes[off + 10] = pt.disposition;
                    }
                } else {
                    if off + 16 <= msg_bytes.len() {
                        msg_bytes[off + 10] = pt.disposition;
                    }
                    ool_port_groups
                        .entry(d_idx)
                        .or_default()
                        .push((pt.ool_port_index, local_p));
                }
            }
        }

        // Also handle OOL_PORTS_DESCRIPTORs with count == 0 and translate disposition
        for (d_idx, &off) in desc_offsets.iter().enumerate() {
            if off + 16 <= msg_bytes.len()
                && msg_bytes[off + 11] == MACH_MSG_OOL_PORTS_DESCRIPTOR
            {
                let count = u32::from_le_bytes(msg_bytes[off + 12..off + 16].try_into().unwrap());
                let orig_disp = msg_bytes[off + 10] as u32;
                msg_bytes[off + 10] = translate_sent_right_to_received(orig_disp) as u8;
                if count == 0 {
                    ools.push(StoredOol::Empty { desc_index: d_idx });
                }
            }
        }

        for (d_idx, mut pairs) in ool_port_groups {
            pairs.sort_by_key(|&(idx, _)| idx);
            let ports = pairs.into_iter().map(|(_, p)| p).collect();
            ools.push(StoredOol::Ports {
                desc_index: d_idx,
                ports,
            });
        }

        if let Some(entry) = space.ports.get_mut(&target_port) {
            let seqno = entry.seqno;
            entry.seqno = entry.seqno.wrapping_add(1);
            entry.queue.push_back(StoredMachMsg {
                bytes: msg_bytes,
                ools,
                seqno,
                sender_remote_disp: remote_disp,
                sender_local_disp: local_disp,
                sender_reply_port: reply_local,
                dest_port: target_port,
                sender_pid,
                sender_uid,
                sender_euid,
                sender_gid,
                sender_egid,
            });
            space.wake_port_waiters(target_port);
            g.cvar.notify_all();
        }
    }

    close_all(&fd_taken);
    for (rfd, new_port) in new_recv_fds {
        reactor_register_recv_fd(rfd, new_port);
    }
}

// ============================================================================
// Helpers for `kqueue.rs` & `dispatch.rs` EVFILT_MACHPORT / MACH_RECV
// ============================================================================

#[allow(dead_code)]
pub(crate) fn is_port_alive(port: u32) -> bool {
    let g = mach_global();
    let space = g.space.lock().unwrap();
    space
        .ports
        .get(&port)
        .is_some_and(|e| e.urefs_receive > 0 || matches!(e.kind, PortKind::PortSet(_)))
}

pub(crate) fn register_port_wake_fd(port: u32, wake_fd: c_int) -> bool {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    let Some(entry) = space.ports.get_mut(&port) else {
        return false;
    };
    if !entry.wake_fds.contains(&wake_fd) {
        entry.wake_fds.push(wake_fd);
    }
    true
}

pub(crate) fn unregister_port_wake_fd(port: u32, wake_fd: c_int) {
    let g = mach_global();
    let mut space = g.space.lock().unwrap();
    if let Some(entry) = space.ports.get_mut(&port) {
        entry.wake_fds.retain(|&fd| fd != wake_fd);
    }
}

pub(crate) fn port_has_pending_msg(port: u32) -> bool {
    let g = mach_global();
    let space = g.space.lock().unwrap();
    space.find_ready_port(port).is_some()
}
