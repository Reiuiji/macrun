use super::*;

#[test]
fn mach_port_lifecycle_and_attributes() {
    let mut p1 = 0u32;
    let opts = MachPortOptions {
        flags: MPO_QLIMIT | MPO_CONTEXT_AS_GUARD | MPO_INSERT_SEND_RIGHT,
        mpl_qlimit: 12,
        reserved: [0; 2],
    };
    assert_eq!(
        darwin_mach_port_construct(MACH_TASK_SELF_PORT, &raw const opts, 0xcafe_babe, &raw mut p1),
        KERN_SUCCESS
    );
    assert_ne!(p1, MACH_PORT_NULL);

    let mut ptype = 0u32;
    assert_eq!(
        darwin_mach_port_type(MACH_TASK_SELF_PORT, p1, &raw mut ptype),
        KERN_SUCCESS
    );
    assert_ne!(ptype & MACH_PORT_TYPE_RECEIVE, 0);
    assert_ne!(ptype & MACH_PORT_TYPE_SEND, 0);

    let mut qlimit = 0u32;
    let mut cnt = 1u32;
    assert_eq!(
        darwin_mach_port_get_attributes(
            MACH_TASK_SELF_PORT,
            p1,
            MACH_PORT_LIMITS_INFO,
            (&raw mut qlimit) as *mut c_void,
            &raw mut cnt
        ),
        KERN_SUCCESS
    );
    assert_eq!(qlimit, 12);

    let new_limit = 20u32;
    assert_eq!(
        darwin_mach_port_set_attributes(
            MACH_TASK_SELF_PORT,
            p1,
            MACH_PORT_LIMITS_INFO,
            (&raw const new_limit) as *const c_void,
            1
        ),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_port_get_attributes(
            MACH_TASK_SELF_PORT,
            p1,
            MACH_PORT_LIMITS_INFO,
            (&raw mut qlimit) as *mut c_void,
            &raw mut cnt
        ),
        KERN_SUCCESS
    );
    assert_eq!(qlimit, 20);

    let mut poly = 0u32;
    let mut poly_type = 0u32;
    assert_eq!(
        darwin_mach_port_extract_right(
            MACH_TASK_SELF_PORT,
            p1,
            MACH_MSG_TYPE_COPY_SEND,
            &raw mut poly,
            &raw mut poly_type
        ),
        KERN_SUCCESS
    );
    assert_eq!(poly, p1);
    assert_eq!(poly_type, MACH_MSG_TYPE_MOVE_SEND);

    // Wrong guard fails destruct; right guard succeeds
    assert_eq!(
        darwin_mach_port_destruct(MACH_TASK_SELF_PORT, p1, -2, 0x1234),
        KERN_INVALID_ARGUMENT
    );
    assert_eq!(
        darwin_mach_port_destruct(MACH_TASK_SELF_PORT, p1, -2, 0xcafe_babe),
        KERN_SUCCESS
    );

    let mut p2 = 0u32;
    assert_eq!(
        darwin_mach_port_allocate(MACH_TASK_SELF_PORT, MACH_PORT_RIGHT_RECEIVE, &raw mut p2),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_port_mod_refs(MACH_TASK_SELF_PORT, p2, MACH_PORT_RIGHT_RECEIVE, -1),
        KERN_SUCCESS
    );
}

#[test]
fn mach_msg_send_recv_peek_large_audit_and_port_set() {
    let mut recv_port = 0u32;
    let mut reply_port = 0u32;
    let mut pset = 0u32;
    assert_eq!(
        darwin_mach_port_allocate(MACH_TASK_SELF_PORT, MACH_PORT_RIGHT_RECEIVE, &raw mut recv_port),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_port_allocate(MACH_TASK_SELF_PORT, MACH_PORT_RIGHT_RECEIVE, &raw mut reply_port),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_port_allocate(MACH_TASK_SELF_PORT, MACH_PORT_RIGHT_PORT_SET, &raw mut pset),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_port_insert_member(MACH_TASK_SELF_PORT, recv_port, pset),
        KERN_SUCCESS
    );

    #[repr(C)]
    struct TestMsg {
        hdr: MachMsgHeader,
        payload: u64,
    }

    let mut send_buf = TestMsg {
        hdr: MachMsgHeader {
            msgh_bits: (MACH_MSG_TYPE_MAKE_SEND << 8) | MACH_MSG_TYPE_MAKE_SEND,
            msgh_size: core::mem::size_of::<TestMsg>() as u32,
            msgh_remote_port: recv_port,
            msgh_local_port: reply_port,
            msgh_voucher_port: 0,
            msgh_id: 4242,
        },
        payload: 0xdead_beef_cafe_1234,
    };

    assert_eq!(
        darwin_mach_msg(
            (&raw mut send_buf) as *mut c_void,
            MACH_SEND_MSG,
            send_buf.hdr.msgh_size,
            0,
            MACH_PORT_NULL,
            0,
            MACH_PORT_NULL
        ),
        MACH_MSG_SUCCESS
    );

    // Peek
    let mut seq = 0u32;
    let mut msize = 0u32;
    let mut mid = 0i32;
    assert_eq!(
        darwin_mach_port_peek(
            MACH_TASK_SELF_PORT,
            recv_port,
            0,
            &raw mut seq,
            &raw mut msize,
            &raw mut mid,
            core::ptr::null_mut(),
            core::ptr::null_mut()
        ),
        KERN_SUCCESS
    );
    assert_eq!(mid, 4242);
    assert_eq!(msize as usize, core::mem::size_of::<TestMsg>());

    // Receive with too-small buffer + MACH_RCV_LARGE preserves message
    let mut small_hdr = MachMsgHeader::default();
    assert_eq!(
        darwin_mach_msg(
            (&raw mut small_hdr) as *mut c_void,
            MACH_RCV_MSG | MACH_RCV_LARGE,
            0,
            core::mem::size_of::<MachMsgHeader>() as u32,
            pset,
            0,
            MACH_PORT_NULL
        ),
        MACH_RCV_TOO_LARGE
    );
    assert_eq!(small_hdr.msgh_id, 4242);

    // Receive with MACH_RCV_TRAILER_AUDIT (3 << 24)
    let mut rcv_buf = [0u8; 128];
    let opts = MACH_RCV_MSG | (3 << 24);
    assert_eq!(
        darwin_mach_msg(
            rcv_buf.as_mut_ptr() as *mut c_void,
            opts,
            0,
            rcv_buf.len() as u32,
            pset,
            0,
            MACH_PORT_NULL
        ),
        MACH_MSG_SUCCESS
    );
    let rcv_hdr = unsafe { core::ptr::read_unaligned(rcv_buf.as_ptr() as *const MachMsgHeader) };
    assert_eq!(rcv_hdr.msgh_local_port, recv_port);
    assert_eq!(rcv_hdr.msgh_remote_port, reply_port);
    assert_eq!(rcv_hdr.msgh_id, 4242);

    // Audit trailer starts at msgh_size (32 bytes); audit_token starts at trailer + 20
    let audit_offset = rcv_hdr.msgh_size as usize + 20;
    let token = unsafe {
        core::ptr::read_unaligned(rcv_buf.as_ptr().add(audit_offset) as *const AuditToken)
    };
    assert_eq!(
        darwin_audit_token_to_pid(token),
        unsafe { raw_syscall0(NR_GETPID) } as c_int
    );

    // Empty receive times out
    assert_eq!(
        darwin_mach_msg(
            rcv_buf.as_mut_ptr() as *mut c_void,
            MACH_RCV_MSG | MACH_RCV_TIMEOUT,
            0,
            rcv_buf.len() as u32,
            pset,
            1,
            MACH_PORT_NULL
        ),
        MACH_RCV_TIMED_OUT
    );

    darwin_mach_port_destroy(MACH_TASK_SELF_PORT, pset);
    darwin_mach_port_destroy(MACH_TASK_SELF_PORT, recv_port);
    darwin_mach_port_destroy(MACH_TASK_SELF_PORT, reply_port);
}

#[test]
fn mach_vm_shared_memory_entry_and_region() {
    let mut size = 4096u64;
    let mut mem_port = 0u32;
    assert_eq!(
        darwin_mach_make_memory_entry_64(
            MACH_TASK_SELF_PORT,
            &raw mut size,
            0,
            MAP_MEM_NAMED_CREATE | 0x3,
            &raw mut mem_port,
            MACH_PORT_NULL
        ),
        KERN_SUCCESS
    );
    assert_ne!(mem_port, MACH_PORT_NULL);

    let mut addr1 = 0u64;
    let mut addr2 = 0u64;
    assert_eq!(
        darwin_mach_vm_map(
            MACH_TASK_SELF_PORT,
            &raw mut addr1,
            4096,
            0,
            VM_FLAGS_ANYWHERE,
            mem_port,
            0,
            0,
            0x3,
            0x7,
            1
        ),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_vm_map(
            MACH_TASK_SELF_PORT,
            &raw mut addr2,
            4096,
            0,
            VM_FLAGS_ANYWHERE,
            mem_port,
            0,
            0,
            0x3,
            0x7,
            1
        ),
        KERN_SUCCESS
    );
    assert_ne!(addr1, addr2);
    unsafe {
        *(addr1 as *mut u64) = 0x1122_3344_5566_7788;
        assert_eq!(*(addr2 as *const u64), 0x1122_3344_5566_7788);
    }

    let mut reg_addr = addr1;
    let mut reg_size = 0u64;
    let mut info = [0u32; 9];
    let mut info_cnt = 9u32;
    let mut obj = 0u32;
    assert_eq!(
        darwin_mach_vm_region(
            MACH_TASK_SELF_PORT,
            &raw mut reg_addr,
            &raw mut reg_size,
            9,
            info.as_mut_ptr() as *mut c_void,
            &raw mut info_cnt,
            &raw mut obj
        ),
        KERN_SUCCESS
    );
    assert!(reg_addr <= addr1 && reg_addr + reg_size >= addr1 + 4096);
    assert_eq!(info_cnt, 9);

    assert_eq!(
        darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, addr1, 4096),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, addr2, 4096),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, mem_port),
        KERN_SUCCESS
    );
}

#[test]
fn mach_bootstrap_fileport_task_host_clock() {
    let mut missing = 0u32;
    assert_eq!(
        darwin_bootstrap_look_up(
            MACH_BOOTSTRAP_PORT,
            c"org.macrun.nonexistent".as_ptr(),
            &raw mut missing
        ),
        BOOTSTRAP_UNKNOWN_SERVICE
    );

    let mut sp = 0u32;
    assert_eq!(
        darwin_bootstrap_check_in(MACH_BOOTSTRAP_PORT, c"org.macrun.test".as_ptr(), &raw mut sp),
        BOOTSTRAP_SUCCESS
    );
    let mut looked = 0u32;
    assert_eq!(
        darwin_bootstrap_look_up(
            MACH_BOOTSTRAP_PORT,
            c"org.macrun.test".as_ptr(),
            &raw mut looked
        ),
        BOOTSTRAP_SUCCESS
    );
    assert_eq!(sp, looked);

    let mut fds = [-1i32; 2];
    assert_eq!(unsafe { crate::pipe(fds.as_mut_ptr()) }, 0);
    let mut fport = 0u32;
    assert_eq!(darwin_fileport_makeport(fds[0], &raw mut fport), KERN_SUCCESS);
    let new_fd = darwin_fileport_makefd(fport);
    assert!(new_fd >= 0);
    unsafe {
        crate::close(new_fd);
        crate::close(fds[0]);
        crate::close(fds[1]);
    }
    darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, fport);

    let mut tinfo = [0u32; 12];
    let mut tcnt = 12u32;
    assert_eq!(
        darwin_task_info(
            MACH_TASK_SELF_PORT,
            20,
            tinfo.as_mut_ptr() as *mut c_void,
            &raw mut tcnt
        ),
        KERN_SUCCESS
    );

    let mut hinfo = [0u32; 12];
    let mut hcnt = 12u32;
    assert_eq!(
        darwin_host_info(
            MACH_HOST_SELF_PORT,
            1,
            hinfo.as_mut_ptr() as *mut c_void,
            &raw mut hcnt
        ),
        KERN_SUCCESS
    );
    assert!(hinfo[0] >= 1);

    let mut vmstat = [0u32; 38];
    let mut vmcnt = 38u32;
    assert_eq!(
        darwin_host_statistics64(
            MACH_HOST_SELF_PORT,
            4,
            vmstat.as_mut_ptr() as *mut c_void,
            &raw mut vmcnt
        ),
        KERN_SUCCESS
    );

    let mut clk = 0u32;
    assert_eq!(
        darwin_host_get_clock_service(MACH_HOST_SELF_PORT, 0, &raw mut clk),
        KERN_SUCCESS
    );
    let mut ts = MachTimespec::default();
    assert_eq!(darwin_clock_get_time(clk, &raw mut ts), KERN_SUCCESS);
    assert!(ts.tv_sec > 0);
}

#[test]
fn mach_vm_readonly_memory_entry_and_max_protection() {
    let mut size = 4096u64;
    let mut rw_port = 0u32;
    assert_eq!(
        darwin_mach_make_memory_entry_64(
            MACH_TASK_SELF_PORT,
            &raw mut size,
            0,
            MAP_MEM_NAMED_CREATE | 0x3,
            &raw mut rw_port,
            MACH_PORT_NULL,
        ),
        KERN_SUCCESS
    );
    assert_ne!(rw_port, MACH_PORT_NULL);

    let mut rw_addr = 0u64;
    assert_eq!(
        darwin_mach_vm_map(
            MACH_TASK_SELF_PORT,
            &raw mut rw_addr,
            size,
            0,
            VM_FLAGS_ANYWHERE,
            rw_port,
            0,
            0,
            0x3,
            0x3,
            0,
        ),
        KERN_SUCCESS
    );
    unsafe { *(rw_addr as *mut u8) = 0x42 };

    let mut ro_size = size;
    let mut ro_port = 0u32;
    assert_eq!(
        darwin_mach_make_memory_entry_64(
            MACH_TASK_SELF_PORT,
            &raw mut ro_size,
            0,
            0x1,
            &raw mut ro_port,
            rw_port,
        ),
        KERN_SUCCESS
    );
    assert_ne!(ro_port, MACH_PORT_NULL);

    let mut bad_addr = 0u64;
    assert_eq!(
        darwin_mach_vm_map(
            MACH_TASK_SELF_PORT,
            &raw mut bad_addr,
            ro_size,
            0,
            VM_FLAGS_ANYWHERE,
            ro_port,
            0,
            0,
            0x3,
            0x3,
            0,
        ),
        KERN_INVALID_RIGHT
    );

    let mut ro_addr = 0u64;
    assert_eq!(
        darwin_mach_vm_map(
            MACH_TASK_SELF_PORT,
            &raw mut ro_addr,
            ro_size,
            0,
            VM_FLAGS_ANYWHERE,
            ro_port,
            0,
            0,
            0x1,
            0x3,
            0,
        ),
        KERN_SUCCESS
    );
    assert_eq!(unsafe { *(ro_addr as *const u8) }, 0x42);

    let mut qaddr = ro_addr;
    let mut qsize = 0u64;
    let mut info = [0u32; 9];
    let mut info_cnt = 9u32;
    let mut obj_name = 0u32;
    assert_eq!(
        darwin_mach_vm_region(
            MACH_TASK_SELF_PORT,
            &raw mut qaddr,
            &raw mut qsize,
            9,
            info.as_mut_ptr() as *mut c_void,
            &raw mut info_cnt,
            &raw mut obj_name,
        ),
        KERN_SUCCESS
    );
    assert_eq!(info[0], 0x1);
    assert_eq!(info[1], 0x1);

    assert_eq!(
        darwin_mach_vm_protect(MACH_TASK_SELF_PORT, rw_addr, size, 1, 0x1),
        KERN_SUCCESS
    );
    qaddr = rw_addr;
    qsize = 0;
    info = [0u32; 9];
    info_cnt = 9;
    assert_eq!(
        darwin_mach_vm_region(
            MACH_TASK_SELF_PORT,
            &raw mut qaddr,
            &raw mut qsize,
            9,
            info.as_mut_ptr() as *mut c_void,
            &raw mut info_cnt,
            &raw mut obj_name,
        ),
        KERN_SUCCESS
    );
    assert_eq!(info[0], 0x1);
    assert_eq!(info[1], 0x1);
    assert_eq!(
        darwin_mach_vm_protect(MACH_TASK_SELF_PORT, rw_addr, size, 0, 0x3),
        KERN_PROTECTION_FAILURE
    );

    assert_eq!(darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, ro_addr, ro_size), KERN_SUCCESS);
    assert_eq!(darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, rw_addr, size), KERN_SUCCESS);
    assert_eq!(darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, ro_port), KERN_SUCCESS);
    assert_eq!(darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, rw_port), KERN_SUCCESS);
}
