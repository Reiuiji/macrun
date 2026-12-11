use std::ffi::{CString, c_int, c_void};
use std::process::Command;
use std::time::{Duration, Instant};

use darwin_dyld::SymbolResolver;
use darwin_libs::LibSystemResolver;
use darwin_libs::mach::{
    BOOTSTRAP_SUCCESS, KERN_INVALID_NAME, KERN_SUCCESS, MACH_BOOTSTRAP_PORT, MACH_MSG_SUCCESS,
    MACH_MSG_TYPE_COPY_SEND, MACH_MSG_TYPE_MAKE_SEND, MACH_MSG_TYPE_MOVE_SEND,
    MACH_MSGH_BITS_COMPLEX, MACH_PORT_RIGHT_RECEIVE, MACH_PORT_RIGHT_SEND, MACH_RCV_MSG,
    MACH_RCV_TIMEOUT, MACH_SEND_INVALID_DATA, MACH_SEND_MSG, MachMsgHeader,
    darwin_bootstrap_check_in, darwin_bootstrap_look_up, darwin_mach_msg, darwin_mach_msg_destroy,
    darwin_mach_port_allocate, darwin_mach_port_deallocate, darwin_mach_port_destroy,
    darwin_mach_port_get_refs, darwin_mach_port_insert_right, darwin_mach_port_mod_refs,
    darwin_mach_vm_deallocate, ensure_mach_dir,
};
use darwin_sys::mach::{MACH_PORT_NULL, MACH_TASK_SELF_PORT};

const MACH_MSG_PORT_DESCRIPTOR: u8 = 0;
const MACH_MSG_OOL_DESCRIPTOR: u8 = 1;
const MACH_MSG_OOL_PORTS_DESCRIPTOR: u8 = 2;

#[repr(C, packed(4))]
#[derive(Clone, Copy)]
struct MachPortDesc12 {
    name: u32,
    pad1: u32,
    pad2: u16,
    disposition: u8,
    type_: u8,
}

#[repr(C, packed(4))]
#[derive(Clone, Copy)]
struct MachOolDesc16 {
    address: u64,
    deallocate: u8,
    copy: u8,
    pad1: u8,
    type_: u8,
    size: u32,
}

#[repr(C, packed(4))]
#[derive(Clone, Copy)]
struct MachOolPortsDesc16 {
    address: u64,
    deallocate: u8,
    copy: u8,
    disposition: u8,
    type_: u8,
    count: u32,
}

#[repr(C, packed(4))]
struct Msg56PortAndOol {
    hdr: MachMsgHeader,
    desc_count: u32,
    port_desc: MachPortDesc12,
    ool_desc: MachOolDesc16,
}

#[repr(C, packed(4))]
struct Msg40SinglePort {
    hdr: MachMsgHeader,
    desc_count: u32,
    port_desc: MachPortDesc12,
}

#[repr(C, packed(4))]
struct Msg56PortAndOolPorts {
    hdr: MachMsgHeader,
    desc_count: u32,
    port_desc: MachPortDesc12,
    ool_ports_desc: MachOolPortsDesc16,
}

#[test]
fn pack4_struct_layouts_match_darwin_mach_abi() {
    assert_eq!(core::mem::size_of::<MachPortDesc12>(), 12);
    assert_eq!(core::mem::size_of::<MachOolDesc16>(), 16);
    assert_eq!(core::mem::size_of::<MachOolPortsDesc16>(), 16);
    assert_eq!(core::mem::size_of::<Msg40SinglePort>(), 40);
    assert_eq!(core::mem::size_of::<Msg56PortAndOol>(), 56);
    assert_eq!(core::mem::size_of::<Msg56PortAndOolPorts>(), 56);
    assert_eq!(core::mem::offset_of!(Msg56PortAndOol, port_desc), 28);
    assert_eq!(core::mem::offset_of!(Msg56PortAndOol, ool_desc), 40);
    assert_eq!(core::mem::offset_of!(Msg56PortAndOolPorts, port_desc), 28);
    assert_eq!(core::mem::offset_of!(Msg56PortAndOolPorts, ool_ports_desc), 40);
}

fn alloc_recv_with_send() -> u32 {
    let mut p = MACH_PORT_NULL;
    assert_eq!(
        darwin_mach_port_allocate(MACH_TASK_SELF_PORT, MACH_PORT_RIGHT_RECEIVE, &raw mut p),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_port_insert_right(MACH_TASK_SELF_PORT, p, p, MACH_MSG_TYPE_MAKE_SEND),
        KERN_SUCCESS
    );
    p
}

#[test]
fn in_process_56b_port_plus_ool_40b_single_port_and_56b_port_plus_ool_ports() {
    // 1. 56-byte complex message: port descriptor (12B at +28) + OOL descriptor (16B at +40).
    let dest = alloc_recv_with_send();
    let attached = alloc_recv_with_send();
    let ool_payload = b"PACK4_INPROC_OOL_PAYLOAD_56B".to_vec();

    let mut msg56 = Msg56PortAndOol {
        hdr: MachMsgHeader {
            msgh_bits: MACH_MSGH_BITS_COMPLEX | MACH_MSG_TYPE_COPY_SEND,
            msgh_size: 56,
            msgh_remote_port: dest,
            msgh_local_port: MACH_PORT_NULL,
            msgh_voucher_port: 0,
            msgh_id: 0x5601,
        },
        desc_count: 2,
        port_desc: MachPortDesc12 {
            name: attached,
            pad1: 0,
            pad2: 0,
            disposition: MACH_MSG_TYPE_COPY_SEND as u8,
            type_: MACH_MSG_PORT_DESCRIPTOR,
        },
        ool_desc: MachOolDesc16 {
            address: ool_payload.as_ptr() as u64,
            deallocate: 0,
            copy: 0,
            pad1: 0,
            type_: MACH_MSG_OOL_DESCRIPTOR,
            size: ool_payload.len() as u32,
        },
    };
    assert_eq!(
        darwin_mach_msg(
            (&raw mut msg56) as *mut c_void,
            MACH_SEND_MSG,
            56,
            0,
            MACH_PORT_NULL,
            0,
            MACH_PORT_NULL,
        ),
        MACH_MSG_SUCCESS
    );

    let mut rcv = [0u8; 128];
    assert_eq!(
        darwin_mach_msg(
            rcv.as_mut_ptr() as *mut c_void,
            MACH_RCV_MSG | MACH_RCV_TIMEOUT,
            0,
            rcv.len() as u32,
            dest,
            1000,
            MACH_PORT_NULL,
        ),
        MACH_MSG_SUCCESS
    );
    let r_hdr = unsafe { core::ptr::read_unaligned(rcv.as_ptr() as *const MachMsgHeader) };
    assert_eq!(r_hdr.msgh_size, 56);
    assert_eq!(u32::from_le_bytes(rcv[24..28].try_into().unwrap()), 2);
    let r_port = u32::from_le_bytes(rcv[28..32].try_into().unwrap());
    assert_eq!(r_port, attached);
    assert_eq!(rcv[28 + 11], MACH_MSG_PORT_DESCRIPTOR);
    assert_eq!(rcv[40 + 11], MACH_MSG_OOL_DESCRIPTOR);
    let r_ool_addr = unsafe { core::ptr::read_unaligned(rcv.as_ptr().add(40) as *const u64) };
    let r_ool_size = u32::from_le_bytes(rcv[40 + 12..40 + 16].try_into().unwrap()) as usize;
    assert_eq!(r_ool_size, ool_payload.len());
    assert_ne!(r_ool_addr, 0);
    let r_ool_slice = unsafe { core::slice::from_raw_parts(r_ool_addr as *const u8, r_ool_size) };
    assert_eq!(r_ool_slice, ool_payload.as_slice());
    assert_eq!(
        darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, r_ool_addr, r_ool_size as u64),
        KERN_SUCCESS
    );
    assert_eq!(darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, r_port), KERN_SUCCESS);

    // 2. Single 40-byte complex message: 24B header + 4B desc_count + 12B port descriptor.
    let mut msg40 = Msg40SinglePort {
        hdr: MachMsgHeader {
            msgh_bits: MACH_MSGH_BITS_COMPLEX | MACH_MSG_TYPE_COPY_SEND,
            msgh_size: 40,
            msgh_remote_port: dest,
            msgh_local_port: MACH_PORT_NULL,
            msgh_voucher_port: 0,
            msgh_id: 0x4001,
        },
        desc_count: 1,
        port_desc: MachPortDesc12 {
            name: attached,
            pad1: 0,
            pad2: 0,
            disposition: MACH_MSG_TYPE_COPY_SEND as u8,
            type_: MACH_MSG_PORT_DESCRIPTOR,
        },
    };
    assert_eq!(
        darwin_mach_msg(
            (&raw mut msg40) as *mut c_void,
            MACH_SEND_MSG,
            40,
            0,
            MACH_PORT_NULL,
            0,
            MACH_PORT_NULL,
        ),
        MACH_MSG_SUCCESS
    );
    let mut rcv40 = [0u8; 64];
    assert_eq!(
        darwin_mach_msg(
            rcv40.as_mut_ptr() as *mut c_void,
            MACH_RCV_MSG | MACH_RCV_TIMEOUT,
            0,
            rcv40.len() as u32,
            dest,
            1000,
            MACH_PORT_NULL,
        ),
        MACH_MSG_SUCCESS
    );
    let r40_hdr = unsafe { core::ptr::read_unaligned(rcv40.as_ptr() as *const MachMsgHeader) };
    assert_eq!(r40_hdr.msgh_size, 40);
    let r40_port = u32::from_le_bytes(rcv40[28..32].try_into().unwrap());
    assert_eq!(r40_port, attached);
    assert_eq!(darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, r40_port), KERN_SUCCESS);

    // 3. 56-byte complex message: 12B port descriptor at +28 + 16B OOL_PORTS descriptor at +40.
    let ool_p1 = alloc_recv_with_send();
    let ool_p2 = alloc_recv_with_send();
    let ool_ports = [ool_p1, ool_p2];
    let mut msg56_ports = Msg56PortAndOolPorts {
        hdr: MachMsgHeader {
            msgh_bits: MACH_MSGH_BITS_COMPLEX | MACH_MSG_TYPE_COPY_SEND,
            msgh_size: 56,
            msgh_remote_port: dest,
            msgh_local_port: MACH_PORT_NULL,
            msgh_voucher_port: 0,
            msgh_id: 0x5602,
        },
        desc_count: 2,
        port_desc: MachPortDesc12 {
            name: attached,
            pad1: 0,
            pad2: 0,
            disposition: MACH_MSG_TYPE_COPY_SEND as u8,
            type_: MACH_MSG_PORT_DESCRIPTOR,
        },
        ool_ports_desc: MachOolPortsDesc16 {
            address: ool_ports.as_ptr() as u64,
            deallocate: 0,
            copy: 0,
            disposition: MACH_MSG_TYPE_COPY_SEND as u8,
            type_: MACH_MSG_OOL_PORTS_DESCRIPTOR,
            count: ool_ports.len() as u32,
        },
    };
    assert_eq!(
        darwin_mach_msg(
            (&raw mut msg56_ports) as *mut c_void,
            MACH_SEND_MSG,
            56,
            0,
            MACH_PORT_NULL,
            0,
            MACH_PORT_NULL,
        ),
        MACH_MSG_SUCCESS
    );

    let mut rcv_op = [0u8; 128];
    assert_eq!(
        darwin_mach_msg(
            rcv_op.as_mut_ptr() as *mut c_void,
            MACH_RCV_MSG | MACH_RCV_TIMEOUT,
            0,
            rcv_op.len() as u32,
            dest,
            1000,
            MACH_PORT_NULL,
        ),
        MACH_MSG_SUCCESS
    );
    assert_eq!(u32::from_le_bytes(rcv_op[28..32].try_into().unwrap()), attached);
    assert_eq!(rcv_op[40 + 11], MACH_MSG_OOL_PORTS_DESCRIPTOR);
    let op_addr = unsafe { core::ptr::read_unaligned(rcv_op.as_ptr().add(40) as *const u64) };
    let op_count = u32::from_le_bytes(rcv_op[40 + 12..40 + 16].try_into().unwrap()) as usize;
    assert_eq!(op_count, 2);
    assert_ne!(op_addr, 0);
    let got_ports = unsafe { core::slice::from_raw_parts(op_addr as *const u32, op_count) };
    assert_eq!(got_ports, &[ool_p1, ool_p2]);
    assert_eq!(
        darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, op_addr, (op_count * 4) as u64),
        KERN_SUCCESS
    );
    assert_eq!(darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, attached), KERN_SUCCESS);
    assert_eq!(darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, ool_p1), KERN_SUCCESS);
    assert_eq!(darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, ool_p2), KERN_SUCCESS);

    let _ = darwin_mach_port_destroy(MACH_TASK_SELF_PORT, ool_p1);
    let _ = darwin_mach_port_destroy(MACH_TASK_SELF_PORT, ool_p2);
    let _ = darwin_mach_port_destroy(MACH_TASK_SELF_PORT, attached);
    let _ = darwin_mach_port_destroy(MACH_TASK_SELF_PORT, dest);
}

#[test]
fn cross_process_pack4_56b_40b_and_ool_ports_deliver_exact_offsets() {
    const CHILD_OOL_BYTES: &[u8] = b"CHROME_MOJO_CHANNEL_MAC_56B_OK";

    if std::env::var("MACRUN_PACK4_CHILD").as_deref() == Ok("1") {
        let _res = LibSystemResolver::new();
        let svc_name = std::env::var("MACRUN_PACK4_SVC").unwrap();
        let svc_c = CString::new(svc_name).unwrap();

        let mut remote = MACH_PORT_NULL;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if darwin_bootstrap_look_up(MACH_BOOTSTRAP_PORT, svc_c.as_ptr(), &raw mut remote)
                == BOOTSTRAP_SUCCESS
                && remote != MACH_PORT_NULL
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_ne!(remote, MACH_PORT_NULL, "child bootstrap_look_up failed");

        let p_single = alloc_recv_with_send();
        let p_ool1 = alloc_recv_with_send();
        let p_ool2 = alloc_recv_with_send();
        let ack_port = alloc_recv_with_send();

        // Message 1: exact 56-byte port + OOL (Chromium ChannelMac pattern).
        let ool_buf = CHILD_OOL_BYTES.to_vec();
        let mut m56 = Msg56PortAndOol {
            hdr: MachMsgHeader {
                msgh_bits: MACH_MSGH_BITS_COMPLEX | MACH_MSG_TYPE_COPY_SEND,
                msgh_size: 56,
                msgh_remote_port: remote,
                msgh_local_port: MACH_PORT_NULL,
                msgh_voucher_port: 0,
                msgh_id: 0x7101,
            },
            desc_count: 2,
            port_desc: MachPortDesc12 {
                name: p_single,
                pad1: 0,
                pad2: 0,
                disposition: MACH_MSG_TYPE_COPY_SEND as u8,
                type_: MACH_MSG_PORT_DESCRIPTOR,
            },
            ool_desc: MachOolDesc16 {
                address: ool_buf.as_ptr() as u64,
                deallocate: 0,
                copy: 0,
                pad1: 0,
                type_: MACH_MSG_OOL_DESCRIPTOR,
                size: ool_buf.len() as u32,
            },
        };
        assert_eq!(
            darwin_mach_msg(
                (&raw mut m56) as *mut c_void,
                MACH_SEND_MSG,
                56,
                0,
                MACH_PORT_NULL,
                0,
                MACH_PORT_NULL,
            ),
            MACH_MSG_SUCCESS
        );

        // Message 2: exact 40-byte single port descriptor message.
        let mut m40 = Msg40SinglePort {
            hdr: MachMsgHeader {
                msgh_bits: MACH_MSGH_BITS_COMPLEX | MACH_MSG_TYPE_COPY_SEND,
                msgh_size: 40,
                msgh_remote_port: remote,
                msgh_local_port: MACH_PORT_NULL,
                msgh_voucher_port: 0,
                msgh_id: 0x7102,
            },
            desc_count: 1,
            port_desc: MachPortDesc12 {
                name: ack_port,
                pad1: 0,
                pad2: 0,
                disposition: MACH_MSG_TYPE_COPY_SEND as u8,
                type_: MACH_MSG_PORT_DESCRIPTOR,
            },
        };
        assert_eq!(
            darwin_mach_msg(
                (&raw mut m40) as *mut c_void,
                MACH_SEND_MSG,
                40,
                0,
                MACH_PORT_NULL,
                0,
                MACH_PORT_NULL,
            ),
            MACH_MSG_SUCCESS
        );

        // Message 3: exact 56-byte port + OOL_PORTS message.
        let ool_arr = [p_ool1, p_ool2];
        let mut m56_op = Msg56PortAndOolPorts {
            hdr: MachMsgHeader {
                msgh_bits: MACH_MSGH_BITS_COMPLEX | MACH_MSG_TYPE_COPY_SEND,
                msgh_size: 56,
                msgh_remote_port: remote,
                msgh_local_port: MACH_PORT_NULL,
                msgh_voucher_port: 0,
                msgh_id: 0x7103,
            },
            desc_count: 2,
            port_desc: MachPortDesc12 {
                name: p_single,
                pad1: 0,
                pad2: 0,
                disposition: MACH_MSG_TYPE_COPY_SEND as u8,
                type_: MACH_MSG_PORT_DESCRIPTOR,
            },
            ool_ports_desc: MachOolPortsDesc16 {
                address: ool_arr.as_ptr() as u64,
                deallocate: 0,
                copy: 0,
                disposition: MACH_MSG_TYPE_COPY_SEND as u8,
                type_: MACH_MSG_OOL_PORTS_DESCRIPTOR,
                count: 2,
            },
        };
        assert_eq!(
            darwin_mach_msg(
                (&raw mut m56_op) as *mut c_void,
                MACH_SEND_MSG,
                56,
                0,
                MACH_PORT_NULL,
                0,
                MACH_PORT_NULL,
            ),
            MACH_MSG_SUCCESS
        );

        // Wait for parent ACK on ack_port (proving parent imported and replied via the 40B port).
        let mut ack_rcv = [0u8; 64];
        assert_eq!(
            darwin_mach_msg(
                ack_rcv.as_mut_ptr() as *mut c_void,
                MACH_RCV_MSG | MACH_RCV_TIMEOUT,
                0,
                ack_rcv.len() as u32,
                ack_port,
                5000,
                MACH_PORT_NULL,
            ),
            MACH_MSG_SUCCESS
        );
        let ack_hdr = unsafe { core::ptr::read_unaligned(ack_rcv.as_ptr() as *const MachMsgHeader) };
        assert_eq!(ack_hdr.msgh_id, 0x7199);

        let _ = darwin_mach_port_destroy(MACH_TASK_SELF_PORT, p_single);
        let _ = darwin_mach_port_destroy(MACH_TASK_SELF_PORT, p_ool1);
        let _ = darwin_mach_port_destroy(MACH_TASK_SELF_PORT, p_ool2);
        let _ = darwin_mach_port_destroy(MACH_TASK_SELF_PORT, ack_port);
        let _ = darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, remote);
        return;
    }

    let _res = LibSystemResolver::new();
    let mach_dir = ensure_mach_dir();
    let svc_name = format!("org.macrun.test.pack4_desc.{}", std::process::id());
    let svc_c = CString::new(svc_name.as_str()).unwrap();
    let mut svc_port = MACH_PORT_NULL;
    assert_eq!(
        darwin_bootstrap_check_in(MACH_BOOTSTRAP_PORT, svc_c.as_ptr(), &raw mut svc_port),
        BOOTSTRAP_SUCCESS
    );

    let exe = std::env::current_exe().unwrap();
    let mut child = Command::new(exe)
        .args(["--exact", "cross_process_pack4_56b_40b_and_ool_ports_deliver_exact_offsets"])
        .env("MACRUN_PACK4_CHILD", "1")
        .env("MACRUN_MACH_DIR", &mach_dir)
        .env("MACRUN_PACK4_SVC", &svc_name)
        .spawn()
        .expect("spawn pack4 child");

    // Receive Message 1 (56B port + OOL)
    let mut r1 = [0u8; 128];
    assert_eq!(
        darwin_mach_msg(
            r1.as_mut_ptr() as *mut c_void,
            MACH_RCV_MSG | MACH_RCV_TIMEOUT,
            0,
            r1.len() as u32,
            svc_port,
            5000,
            MACH_PORT_NULL,
        ),
        MACH_MSG_SUCCESS
    );
    let h1 = unsafe { core::ptr::read_unaligned(r1.as_ptr() as *const MachMsgHeader) };
    assert_eq!(h1.msgh_id, 0x7101);
    assert_eq!(h1.msgh_size, 56);
    let r1_port = u32::from_le_bytes(r1[28..32].try_into().unwrap());
    assert_ne!(r1_port, MACH_PORT_NULL);
    assert_eq!(r1[28 + 11], MACH_MSG_PORT_DESCRIPTOR);
    assert_eq!(r1[40 + 11], MACH_MSG_OOL_DESCRIPTOR);
    let r1_ool_addr = unsafe { core::ptr::read_unaligned(r1.as_ptr().add(40) as *const u64) };
    let r1_ool_size = u32::from_le_bytes(r1[40 + 12..40 + 16].try_into().unwrap()) as usize;
    assert_eq!(r1_ool_size, CHILD_OOL_BYTES.len());
    assert_eq!(
        unsafe { core::slice::from_raw_parts(r1_ool_addr as *const u8, r1_ool_size) },
        CHILD_OOL_BYTES
    );
    let _ = darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, r1_ool_addr, r1_ool_size as u64);
    let _ = darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, r1_port);

    // Receive Message 2 (40B single port -> ack_port at offset 28)
    let mut r2 = [0u8; 128];
    assert_eq!(
        darwin_mach_msg(
            r2.as_mut_ptr() as *mut c_void,
            MACH_RCV_MSG | MACH_RCV_TIMEOUT,
            0,
            r2.len() as u32,
            svc_port,
            5000,
            MACH_PORT_NULL,
        ),
        MACH_MSG_SUCCESS
    );
    let h2 = unsafe { core::ptr::read_unaligned(r2.as_ptr() as *const MachMsgHeader) };
    assert_eq!(h2.msgh_id, 0x7102);
    assert_eq!(h2.msgh_size, 40);
    let ack_send_port = u32::from_le_bytes(r2[28..32].try_into().unwrap());
    assert_ne!(ack_send_port, MACH_PORT_NULL);
    assert_eq!(r2[28 + 11], MACH_MSG_PORT_DESCRIPTOR);

    // Receive Message 3 (56B port + OOL_PORTS)
    let mut r3 = [0u8; 128];
    assert_eq!(
        darwin_mach_msg(
            r3.as_mut_ptr() as *mut c_void,
            MACH_RCV_MSG | MACH_RCV_TIMEOUT,
            0,
            r3.len() as u32,
            svc_port,
            5000,
            MACH_PORT_NULL,
        ),
        MACH_MSG_SUCCESS
    );
    let h3 = unsafe { core::ptr::read_unaligned(r3.as_ptr() as *const MachMsgHeader) };
    assert_eq!(h3.msgh_id, 0x7103);
    assert_eq!(h3.msgh_size, 56);
    let r3_port = u32::from_le_bytes(r3[28..32].try_into().unwrap());
    assert_ne!(r3_port, MACH_PORT_NULL);
    assert_eq!(r3[40 + 11], MACH_MSG_OOL_PORTS_DESCRIPTOR);
    let r3_op_addr = unsafe { core::ptr::read_unaligned(r3.as_ptr().add(40) as *const u64) };
    let r3_op_count = u32::from_le_bytes(r3[40 + 12..40 + 16].try_into().unwrap()) as usize;
    assert_eq!(r3_op_count, 2);
    let r3_ports = unsafe { core::slice::from_raw_parts(r3_op_addr as *const u32, r3_op_count) };
    assert_ne!(r3_ports[0], MACH_PORT_NULL);
    assert_ne!(r3_ports[1], MACH_PORT_NULL);
    let _ = darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, r3_ports[0]);
    let _ = darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, r3_ports[1]);
    let _ = darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, r3_op_addr, (r3_op_count * 4) as u64);
    let _ = darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, r3_port);

    // Reply via imported ack_send_port
    let mut ack = MachMsgHeader {
        msgh_bits: MACH_MSG_TYPE_COPY_SEND,
        msgh_size: core::mem::size_of::<MachMsgHeader>() as u32,
        msgh_remote_port: ack_send_port,
        msgh_local_port: MACH_PORT_NULL,
        msgh_voucher_port: 0,
        msgh_id: 0x7199,
    };
    assert_eq!(
        darwin_mach_msg(
            (&raw mut ack) as *mut c_void,
            MACH_SEND_MSG,
            core::mem::size_of::<MachMsgHeader>() as u32,
            0,
            MACH_PORT_NULL,
            0,
            MACH_PORT_NULL,
        ),
        MACH_MSG_SUCCESS
    );
    let _ = darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, ack_send_port);

    let st = child.wait().expect("wait pack4 child");
    assert!(st.success(), "pack4 child exited with {st}");
    let _ = darwin_mach_port_destroy(MACH_TASK_SELF_PORT, svc_port);
}

#[test]
fn mach_msg_destroy_preserves_copy_send_and_releases_move_send() {
    let res = LibSystemResolver::new();
    let sym_destroy: extern "C" fn(*mut MachMsgHeader) = unsafe {
        let addr = res.resolve(None, "_mach_msg_destroy").expect("_mach_msg_destroy missing");
        assert_eq!(addr, darwin_mach_msg_destroy as *const () as usize);
        core::mem::transmute(addr)
    };

    // 1. COPY_SEND in msgh_remote_port MUST NOT be deallocated by mach_msg_destroy.
    // Drop receive right so the port holds only a single send right (like an imported remote port).
    let copy_port = alloc_recv_with_send();
    assert_eq!(
        darwin_mach_port_mod_refs(MACH_TASK_SELF_PORT, copy_port, MACH_PORT_RIGHT_RECEIVE, -1),
        KERN_SUCCESS
    );
    let mut msg_copy = MachMsgHeader {
        msgh_bits: MACH_MSG_TYPE_COPY_SEND,
        msgh_size: core::mem::size_of::<MachMsgHeader>() as u32,
        msgh_remote_port: copy_port,
        msgh_local_port: MACH_PORT_NULL,
        msgh_voucher_port: 0,
        msgh_id: 1,
    };
    sym_destroy(&raw mut msg_copy);
    let mut copy_refs = 0u32;
    assert_eq!(
        darwin_mach_port_get_refs(
            MACH_TASK_SELF_PORT,
            copy_port,
            MACH_PORT_RIGHT_SEND,
            &raw mut copy_refs,
        ),
        KERN_SUCCESS
    );
    assert_eq!(copy_refs, 1, "COPY_SEND right must remain intact after mach_msg_destroy");
    assert_eq!(
        darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, copy_port),
        KERN_SUCCESS,
        "COPY_SEND right must remain valid after mach_msg_destroy"
    );

    // 2. MOVE_SEND in msgh_remote_port MUST be deallocated by mach_msg_destroy.
    let move_port = alloc_recv_with_send();
    assert_eq!(
        darwin_mach_port_mod_refs(MACH_TASK_SELF_PORT, move_port, MACH_PORT_RIGHT_RECEIVE, -1),
        KERN_SUCCESS
    );
    let mut msg_move = MachMsgHeader {
        msgh_bits: MACH_MSG_TYPE_MOVE_SEND,
        msgh_size: core::mem::size_of::<MachMsgHeader>() as u32,
        msgh_remote_port: move_port,
        msgh_local_port: MACH_PORT_NULL,
        msgh_voucher_port: 0,
        msgh_id: 2,
    };
    sym_destroy(&raw mut msg_move);
    assert_eq!(
        darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, move_port),
        KERN_INVALID_NAME,
        "MOVE_SEND right must be consumed by mach_msg_destroy"
    );
}

#[test]
fn failed_complex_send_rolls_back_move_send_descriptor_urefs() {
    let dest = alloc_recv_with_send();
    let desc0_port = alloc_recv_with_send();

    let mut refs_before = 0u32;
    assert_eq!(
        darwin_mach_port_get_refs(
            MACH_TASK_SELF_PORT,
            desc0_port,
            MACH_PORT_RIGHT_SEND,
            &raw mut refs_before,
        ),
        KERN_SUCCESS
    );
    assert_eq!(refs_before, 1);

    // desc[0] = MOVE_SEND on desc0_port, desc[1] = invalid OOL (null addr with size > 0).
    let mut bad_msg = Msg56PortAndOol {
        hdr: MachMsgHeader {
            msgh_bits: MACH_MSGH_BITS_COMPLEX | MACH_MSG_TYPE_COPY_SEND,
            msgh_size: 56,
            msgh_remote_port: dest,
            msgh_local_port: MACH_PORT_NULL,
            msgh_voucher_port: 0,
            msgh_id: 0xDEAD,
        },
        desc_count: 2,
        port_desc: MachPortDesc12 {
            name: desc0_port,
            pad1: 0,
            pad2: 0,
            disposition: MACH_MSG_TYPE_MOVE_SEND as u8,
            type_: MACH_MSG_PORT_DESCRIPTOR,
        },
        ool_desc: MachOolDesc16 {
            address: 0,
            deallocate: 0,
            copy: 0,
            pad1: 0,
            type_: MACH_MSG_OOL_DESCRIPTOR,
            size: 16,
        },
    };
    let rc: c_int = darwin_mach_msg(
        (&raw mut bad_msg) as *mut c_void,
        MACH_SEND_MSG,
        56,
        0,
        MACH_PORT_NULL,
        0,
        MACH_PORT_NULL,
    );
    assert_eq!(rc, MACH_SEND_INVALID_DATA);

    // Send right on desc0_port must still be intact (not leaked or consumed).
    let mut refs_after = 0u32;
    assert_eq!(
        darwin_mach_port_get_refs(
            MACH_TASK_SELF_PORT,
            desc0_port,
            MACH_PORT_RIGHT_SEND,
            &raw mut refs_after,
        ),
        KERN_SUCCESS
    );
    assert_eq!(refs_after, 1);
    assert_eq!(
        darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, desc0_port),
        KERN_SUCCESS
    );

    let _ = darwin_mach_port_destroy(MACH_TASK_SELF_PORT, desc0_port);
    let _ = darwin_mach_port_destroy(MACH_TASK_SELF_PORT, dest);
}
