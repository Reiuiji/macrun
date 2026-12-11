use std::ffi::{CString, c_int, c_void};
use std::process::Command;
use std::time::{Duration, Instant};

use darwin_libs::LibSystemResolver;
use darwin_libs::mach::{
    BOOTSTRAP_SUCCESS, KERN_INVALID_RIGHT, KERN_SUCCESS, MACH_BOOTSTRAP_PORT, MACH_MSG_SUCCESS,
    MACH_MSG_TYPE_COPY_SEND, MACH_MSG_TYPE_MAKE_SEND, MACH_MSG_TYPE_MOVE_SEND,
    MACH_MSGH_BITS_COMPLEX, MACH_PORT_RIGHT_RECEIVE, MACH_RCV_MSG, MACH_RCV_TIMEOUT,
    MACH_SEND_MSG, MachMsgHeader, darwin_bootstrap_check_in, darwin_bootstrap_look_up,
    darwin_mach_make_memory_entry_64, darwin_mach_msg, darwin_mach_port_allocate,
    darwin_mach_port_deallocate, darwin_mach_port_destroy, darwin_mach_port_insert_right,
    darwin_mach_vm_deallocate, darwin_mach_vm_map, darwin_mach_vm_protect, ensure_mach_dir,
};
use darwin_sys::mach::{MACH_PORT_NULL, MACH_TASK_SELF_PORT};

const VM_PROT_READ: u32 = 0x1;
const VM_PROT_WRITE: u32 = 0x2;
const VM_PROT_RW: u32 = VM_PROT_READ | VM_PROT_WRITE;
const VM_FLAGS_ANYWHERE: i32 = 0x0001;
const VM_INHERIT_NONE: u32 = 2;
const MAP_MEM_NAMED_CREATE: u32 = 0x0002_0000;
const MAP_MEM_VM_COPY: u32 = 0x0004_0000;
const MACH_MSG_PORT_DESCRIPTOR: u8 = 0;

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
struct Msg40SinglePort {
    hdr: MachMsgHeader,
    desc_count: u32,
    port_desc: MachPortDesc12,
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
fn readonly_shared_memory_region_create_live_aliasing_and_prot_enforcement() {
    let _res = LibSystemResolver::new();
    const REGION_SIZE: u64 = 262_144;

    let mut rw_size = REGION_SIZE;
    let mut rw_port = MACH_PORT_NULL;
    assert_eq!(
        darwin_mach_make_memory_entry_64(
            MACH_TASK_SELF_PORT,
            &raw mut rw_size,
            0,
            MAP_MEM_NAMED_CREATE | VM_PROT_RW,
            &raw mut rw_port,
            MACH_PORT_NULL,
        ),
        KERN_SUCCESS
    );
    assert_eq!(rw_size, REGION_SIZE);
    assert_ne!(rw_port, MACH_PORT_NULL);

    let mut rw_addr: u64 = 0;
    assert_eq!(
        darwin_mach_vm_map(
            MACH_TASK_SELF_PORT,
            &raw mut rw_addr,
            REGION_SIZE,
            0,
            VM_FLAGS_ANYWHERE,
            rw_port,
            0,
            0,
            VM_PROT_RW,
            VM_PROT_RW,
            VM_INHERIT_NONE,
        ),
        KERN_SUCCESS
    );
    assert_ne!(rw_addr, 0);

    // Immediately mirror Chromium ReadOnlySharedMemoryRegion::Create():
    // wrap rw_addr as read-only BEFORE writing pixels, then drop rw_port.
    let mut ro_size = REGION_SIZE;
    let mut ro_port = MACH_PORT_NULL;
    assert_eq!(
        darwin_mach_make_memory_entry_64(
            MACH_TASK_SELF_PORT,
            &raw mut ro_size,
            rw_addr,
            VM_PROT_READ,
            &raw mut ro_port,
            MACH_PORT_NULL,
        ),
        KERN_SUCCESS
    );
    assert_eq!(ro_size, REGION_SIZE);
    assert_ne!(ro_port, MACH_PORT_NULL);

    assert_eq!(
        darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, rw_port),
        KERN_SUCCESS
    );

    // Write pixels into rw_addr AFTER ro_port was created and rw_port deallocated.
    unsafe {
        let rw_words = core::slice::from_raw_parts_mut(
            rw_addr as *mut u32,
            (REGION_SIZE as usize) / core::mem::size_of::<u32>(),
        );
        rw_words[0] = 0xDEAD_BEEF;
        rw_words[1024] = 0xCAFE_BABE;
        rw_words[rw_words.len() - 1] = 0x1357_9BDF;
    }

    // Attempting to map ro_port as RW must be rejected with KERN_INVALID_RIGHT.
    let mut bad_rw_addr: u64 = 0;
    assert_eq!(
        darwin_mach_vm_map(
            MACH_TASK_SELF_PORT,
            &raw mut bad_rw_addr,
            REGION_SIZE,
            0,
            VM_FLAGS_ANYWHERE,
            ro_port,
            0,
            0,
            VM_PROT_RW,
            VM_PROT_RW,
            VM_INHERIT_NONE,
        ),
        KERN_INVALID_RIGHT
    );

    // Mapping ro_port read-only must succeed and alias the live pixels written after ro_port creation.
    let mut ro_addr: u64 = 0;
    assert_eq!(
        darwin_mach_vm_map(
            MACH_TASK_SELF_PORT,
            &raw mut ro_addr,
            REGION_SIZE,
            0,
            VM_FLAGS_ANYWHERE,
            ro_port,
            0,
            0,
            VM_PROT_READ,
            VM_PROT_READ,
            VM_INHERIT_NONE,
        ),
        KERN_SUCCESS
    );
    assert_ne!(ro_addr, 0);
    assert_ne!(ro_addr, rw_addr);

    unsafe {
        let ro_words = core::slice::from_raw_parts(
            ro_addr as *const u32,
            (REGION_SIZE as usize) / core::mem::size_of::<u32>(),
        );
        assert_eq!(ro_words[0], 0xDEAD_BEEF);
        assert_eq!(ro_words[1024], 0xCAFE_BABE);
        assert_eq!(ro_words[ro_words.len() - 1], 0x1357_9BDF);

        // Subsequent writes into rw_addr also remain live-aliased through ro_addr.
        let rw_words = core::slice::from_raw_parts_mut(rw_addr as *mut u32, 4);
        rw_words[1] = 0x0BAD_F00D;
        assert_eq!(ro_words[1], 0x0BAD_F00D);
    }

    assert_eq!(
        darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, ro_addr, REGION_SIZE),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, rw_addr, REGION_SIZE),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, ro_port),
        KERN_SUCCESS
    );
}

#[test]
fn suboffset_aliasing_and_cross_process_wire_transfer() {
    if std::env::var("MACRUN_SHM_CHILD").as_deref() == Ok("1") {
        let _res = LibSystemResolver::new();
        let svc_name = std::env::var("MACRUN_SHM_SVC").unwrap();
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

        let reply_port = alloc_recv_with_send();
        let mut req = MachMsgHeader {
            msgh_bits: MACH_MSG_TYPE_COPY_SEND | ((MACH_MSG_TYPE_MAKE_SEND) << 8),
            msgh_size: core::mem::size_of::<MachMsgHeader>() as u32,
            msgh_remote_port: remote,
            msgh_local_port: reply_port,
            msgh_voucher_port: 0,
            msgh_id: 0x8101,
        };
        assert_eq!(
            darwin_mach_msg(
                (&raw mut req) as *mut c_void,
                MACH_SEND_MSG,
                req.msgh_size,
                0,
                MACH_PORT_NULL,
                0,
                MACH_PORT_NULL,
            ),
            MACH_MSG_SUCCESS
        );

        // Receive Msg40SinglePort containing the sub-offset MemoryEntry ro_port.
        let mut rcv = [0u8; 64];
        assert_eq!(
            darwin_mach_msg(
                rcv.as_mut_ptr() as *mut c_void,
                MACH_RCV_MSG | MACH_RCV_TIMEOUT,
                0,
                rcv.len() as u32,
                reply_port,
                5000,
                MACH_PORT_NULL,
            ),
            MACH_MSG_SUCCESS
        );
        let rhdr = unsafe { core::ptr::read_unaligned(rcv.as_ptr() as *const MachMsgHeader) };
        assert_eq!(rhdr.msgh_id, 0x8102);
        assert_eq!(rhdr.msgh_size, 40);
        let ro_port = u32::from_le_bytes(rcv[28..32].try_into().unwrap());
        assert_ne!(ro_port, MACH_PORT_NULL);

        // Mapping ro_port RW in receiver must fail with KERN_INVALID_RIGHT.
        let mut bad_addr: u64 = 0;
        assert_eq!(
            darwin_mach_vm_map(
                MACH_TASK_SELF_PORT,
                &raw mut bad_addr,
                4096,
                0,
                VM_FLAGS_ANYWHERE,
                ro_port,
                0,
                0,
                VM_PROT_RW,
                VM_PROT_RW,
                VM_INHERIT_NONE,
            ),
            KERN_INVALID_RIGHT
        );

        // Map ro_port RO and verify the sub-offset pattern written AFTER ro_port creation.
        let mut ro_addr: u64 = 0;
        assert_eq!(
            darwin_mach_vm_map(
                MACH_TASK_SELF_PORT,
                &raw mut ro_addr,
                4096,
                0,
                VM_FLAGS_ANYWHERE,
                ro_port,
                0,
                0,
                VM_PROT_READ,
                VM_PROT_READ,
                VM_INHERIT_NONE,
            ),
            KERN_SUCCESS
        );
        assert_ne!(ro_addr, 0);
        let words = unsafe { core::slice::from_raw_parts(ro_addr as *const u32, 4) };
        assert_eq!(words[0], 0x1122_3344);
        assert_eq!(words[1], 0x5566_7788);

        // Notify parent we mapped ro_addr, wait for parent's post-map write, verify live aliasing across processes.
        let mut mapped_msg = MachMsgHeader {
            msgh_bits: MACH_MSG_TYPE_COPY_SEND,
            msgh_size: core::mem::size_of::<MachMsgHeader>() as u32,
            msgh_remote_port: remote,
            msgh_local_port: MACH_PORT_NULL,
            msgh_voucher_port: 0,
            msgh_id: 0x8103,
        };
        assert_eq!(
            darwin_mach_msg(
                (&raw mut mapped_msg) as *mut c_void,
                MACH_SEND_MSG,
                mapped_msg.msgh_size,
                0,
                MACH_PORT_NULL,
                0,
                MACH_PORT_NULL,
            ),
            MACH_MSG_SUCCESS
        );

        let mut upd_rcv = [0u8; 64];
        assert_eq!(
            darwin_mach_msg(
                upd_rcv.as_mut_ptr() as *mut c_void,
                MACH_RCV_MSG | MACH_RCV_TIMEOUT,
                0,
                upd_rcv.len() as u32,
                reply_port,
                5000,
                MACH_PORT_NULL,
            ),
            MACH_MSG_SUCCESS
        );
        let uhdr = unsafe { core::ptr::read_unaligned(upd_rcv.as_ptr() as *const MachMsgHeader) };
        assert_eq!(uhdr.msgh_id, 0x8104);
        assert_eq!(words[2], 0x99AA_BBCC);

        assert_eq!(
            darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, ro_addr, 4096),
            KERN_SUCCESS
        );
        assert_eq!(
            darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, ro_port),
            KERN_SUCCESS
        );
        let _ = darwin_mach_port_destroy(MACH_TASK_SELF_PORT, reply_port);
        let _ = darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, remote);
        return;
    }

    let _res = LibSystemResolver::new();
    let mach_dir = ensure_mach_dir();
    let svc_name = format!("org.macrun.test.mach_shm.{}", std::process::id());
    let svc_c = CString::new(svc_name.as_str()).unwrap();
    let mut svc_port = MACH_PORT_NULL;
    assert_eq!(
        darwin_bootstrap_check_in(MACH_BOOTSTRAP_PORT, svc_c.as_ptr(), &raw mut svc_port),
        BOOTSTRAP_SUCCESS
    );

    let mut rw_size: u64 = 8192;
    let mut rw_port = MACH_PORT_NULL;
    assert_eq!(
        darwin_mach_make_memory_entry_64(
            MACH_TASK_SELF_PORT,
            &raw mut rw_size,
            0,
            MAP_MEM_NAMED_CREATE | VM_PROT_RW,
            &raw mut rw_port,
            MACH_PORT_NULL,
        ),
        KERN_SUCCESS
    );
    let mut rw_addr: u64 = 0;
    assert_eq!(
        darwin_mach_vm_map(
            MACH_TASK_SELF_PORT,
            &raw mut rw_addr,
            8192,
            0,
            VM_FLAGS_ANYWHERE,
            rw_port,
            0,
            0,
            VM_PROT_RW,
            VM_PROT_RW,
            VM_INHERIT_NONE,
        ),
        KERN_SUCCESS
    );
    let _ = darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, rw_port);

    // Create ro_port aliasing page 1 (offset = rw_addr + 4096, size = 4096).
    let mut ro_size: u64 = 4096;
    let mut ro_port = MACH_PORT_NULL;
    assert_eq!(
        darwin_mach_make_memory_entry_64(
            MACH_TASK_SELF_PORT,
            &raw mut ro_size,
            rw_addr + 4096,
            VM_PROT_READ,
            &raw mut ro_port,
            MACH_PORT_NULL,
        ),
        KERN_SUCCESS
    );
    assert_eq!(ro_size, 4096);

    // Write sentinel to page 0 and pattern to page 1 AFTER creating ro_port.
    unsafe {
        let p0 = core::slice::from_raw_parts_mut(rw_addr as *mut u32, 4);
        p0[0] = 0xAAAA_AAAA;
        let p1 = core::slice::from_raw_parts_mut((rw_addr + 4096) as *mut u32, 4);
        p1[0] = 0x1122_3344;
        p1[1] = 0x5566_7788;
    }

    let exe = std::env::current_exe().unwrap();
    let mut child = Command::new(exe)
        .args(["--exact", "suboffset_aliasing_and_cross_process_wire_transfer"])
        .env("MACRUN_SHM_CHILD", "1")
        .env("MACRUN_MACH_DIR", &mach_dir)
        .env("MACRUN_SHM_SVC", &svc_name)
        .spawn()
        .expect("spawn shm child");

    let mut rcv1 = [0u8; 64];
    assert_eq!(
        darwin_mach_msg(
            rcv1.as_mut_ptr() as *mut c_void,
            MACH_RCV_MSG | MACH_RCV_TIMEOUT,
            0,
            rcv1.len() as u32,
            svc_port,
            5000,
            MACH_PORT_NULL,
        ),
        MACH_MSG_SUCCESS
    );
    let h1 = unsafe { core::ptr::read_unaligned(rcv1.as_ptr() as *const MachMsgHeader) };
    assert_eq!(h1.msgh_id, 0x8101);
    let child_reply = h1.msgh_remote_port;
    assert_ne!(child_reply, MACH_PORT_NULL);

    let mut send_ro = Msg40SinglePort {
        hdr: MachMsgHeader {
            msgh_bits: MACH_MSGH_BITS_COMPLEX | MACH_MSG_TYPE_COPY_SEND,
            msgh_size: 40,
            msgh_remote_port: child_reply,
            msgh_local_port: MACH_PORT_NULL,
            msgh_voucher_port: 0,
            msgh_id: 0x8102,
        },
        desc_count: 1,
        port_desc: MachPortDesc12 {
            name: ro_port,
            pad1: 0,
            pad2: 0,
            disposition: MACH_MSG_TYPE_MOVE_SEND as u8,
            type_: MACH_MSG_PORT_DESCRIPTOR,
        },
    };
    assert_eq!(
        darwin_mach_msg(
            (&raw mut send_ro) as *mut c_void,
            MACH_SEND_MSG,
            40,
            0,
            MACH_PORT_NULL,
            0,
            MACH_PORT_NULL,
        ),
        MACH_MSG_SUCCESS
    );

    // Wait for child to map ro_port, then write new word across processes.
    let mut rcv2 = [0u8; 64];
    assert_eq!(
        darwin_mach_msg(
            rcv2.as_mut_ptr() as *mut c_void,
            MACH_RCV_MSG | MACH_RCV_TIMEOUT,
            0,
            rcv2.len() as u32,
            svc_port,
            5000,
            MACH_PORT_NULL,
        ),
        MACH_MSG_SUCCESS
    );
    let h2 = unsafe { core::ptr::read_unaligned(rcv2.as_ptr() as *const MachMsgHeader) };
    assert_eq!(h2.msgh_id, 0x8103);

    unsafe {
        let p1 = core::slice::from_raw_parts_mut((rw_addr + 4096) as *mut u32, 4);
        p1[2] = 0x99AA_BBCC;
    }

    let mut upd = MachMsgHeader {
        msgh_bits: MACH_MSG_TYPE_COPY_SEND,
        msgh_size: core::mem::size_of::<MachMsgHeader>() as u32,
        msgh_remote_port: child_reply,
        msgh_local_port: MACH_PORT_NULL,
        msgh_voucher_port: 0,
        msgh_id: 0x8104,
    };
    assert_eq!(
        darwin_mach_msg(
            (&raw mut upd) as *mut c_void,
            MACH_SEND_MSG,
            upd.msgh_size,
            0,
            MACH_PORT_NULL,
            0,
            MACH_PORT_NULL,
        ),
        MACH_MSG_SUCCESS
    );

    let status = child.wait().expect("wait shm child");
    assert!(status.success(), "shm child exited with {status:?}");

    assert_eq!(
        darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, rw_addr, 8192),
        KERN_SUCCESS
    );
    let _ = darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, child_reply);
    let _ = darwin_mach_port_destroy(MACH_TASK_SELF_PORT, svc_port);
    let _ = std::fs::remove_dir_all(&mach_dir);
}

#[test]
fn mach_vm_deallocate_middle_split_and_map_mem_vm_copy_snapshot() {
    let _res = LibSystemResolver::new();

    // 1. Allocate 3-page (12288-byte) memfd region and map it RW.
    let mut total_size: u64 = 12_288;
    let mut rw_port = MACH_PORT_NULL;
    assert_eq!(
        darwin_mach_make_memory_entry_64(
            MACH_TASK_SELF_PORT,
            &raw mut total_size,
            0,
            MAP_MEM_NAMED_CREATE | VM_PROT_RW,
            &raw mut rw_port,
            MACH_PORT_NULL,
        ),
        KERN_SUCCESS
    );
    let mut base: u64 = 0;
    assert_eq!(
        darwin_mach_vm_map(
            MACH_TASK_SELF_PORT,
            &raw mut base,
            12_288,
            0,
            VM_FLAGS_ANYWHERE,
            rw_port,
            0,
            0,
            VM_PROT_RW,
            VM_PROT_RW,
            VM_INHERIT_NONE,
        ),
        KERN_SUCCESS
    );
    let _ = darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, rw_port);

    unsafe {
        *(base as *mut u32) = 0x1111_0001;
        *((base + 4096) as *mut u32) = 0x2222_0002;
        *((base + 8192) as *mut u32) = 0x3333_0003;
    }

    // Deallocate ONLY the middle page [base + 4096, base + 8192), splitting the 3-page VM_MEMFD_BACKINGS entry.
    assert_eq!(
        darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, base + 4096, 4096),
        KERN_SUCCESS
    );

    // First page and third page must still live-alias independently without FD double-close/leak.
    let mut p0_sz: u64 = 4096;
    let mut p0_port = MACH_PORT_NULL;
    assert_eq!(
        darwin_mach_make_memory_entry_64(
            MACH_TASK_SELF_PORT,
            &raw mut p0_sz,
            base,
            VM_PROT_READ,
            &raw mut p0_port,
            MACH_PORT_NULL,
        ),
        KERN_SUCCESS
    );
    let mut p2_sz: u64 = 4096;
    let mut p2_port = MACH_PORT_NULL;
    assert_eq!(
        darwin_mach_make_memory_entry_64(
            MACH_TASK_SELF_PORT,
            &raw mut p2_sz,
            base + 8192,
            VM_PROT_READ,
            &raw mut p2_port,
            MACH_PORT_NULL,
        ),
        KERN_SUCCESS
    );

    unsafe {
        *(base as *mut u32) = 0xAAAA_0001;
        *((base + 8192) as *mut u32) = 0xCCCC_0003;
    }

    let mut p0_ro: u64 = 0;
    let mut p2_ro: u64 = 0;
    assert_eq!(
        darwin_mach_vm_map(
            MACH_TASK_SELF_PORT,
            &raw mut p0_ro,
            4096,
            0,
            VM_FLAGS_ANYWHERE,
            p0_port,
            0,
            0,
            VM_PROT_READ,
            VM_PROT_READ,
            VM_INHERIT_NONE,
        ),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_vm_map(
            MACH_TASK_SELF_PORT,
            &raw mut p2_ro,
            4096,
            0,
            VM_FLAGS_ANYWHERE,
            p2_port,
            0,
            0,
            VM_PROT_READ,
            VM_PROT_READ,
            VM_INHERIT_NONE,
        ),
        KERN_SUCCESS
    );
    unsafe {
        assert_eq!(*(p0_ro as *const u32), 0xAAAA_0001);
        assert_eq!(*(p2_ro as *const u32), 0xCCCC_0003);
    }

    // Clamping max_prot on page 0 via mach_vm_protect(set_maximum=1, READ) prevents subsequent RW entry creation.
    assert_eq!(
        darwin_mach_vm_protect(MACH_TASK_SELF_PORT, base, 4096, 1, VM_PROT_READ),
        KERN_SUCCESS
    );
    let mut clamped_sz: u64 = 4096;
    let mut clamped_port = MACH_PORT_NULL;
    assert_eq!(
        darwin_mach_make_memory_entry_64(
            MACH_TASK_SELF_PORT,
            &raw mut clamped_sz,
            base,
            VM_PROT_RW,
            &raw mut clamped_port,
            MACH_PORT_NULL,
        ),
        KERN_SUCCESS
    );
    let mut bad_rw: u64 = 0;
    assert_eq!(
        darwin_mach_vm_map(
            MACH_TASK_SELF_PORT,
            &raw mut bad_rw,
            4096,
            0,
            VM_FLAGS_ANYWHERE,
            clamped_port,
            0,
            0,
            VM_PROT_RW,
            VM_PROT_RW,
            VM_INHERIT_NONE,
        ),
        KERN_INVALID_RIGHT
    );

    assert_eq!(
        darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, clamped_port),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, p0_ro, 4096),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, p2_ro, 4096),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, p0_port),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, p2_port),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, base, 4096),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, base + 8192, 4096),
        KERN_SUCCESS
    );

    // 2. Verify MAP_MEM_VM_COPY preserves snapshot semantics (writes after entry creation are NOT visible).
    let mut copy_src_sz: u64 = 4096;
    let mut copy_src_port = MACH_PORT_NULL;
    assert_eq!(
        darwin_mach_make_memory_entry_64(
            MACH_TASK_SELF_PORT,
            &raw mut copy_src_sz,
            0,
            MAP_MEM_NAMED_CREATE | VM_PROT_RW,
            &raw mut copy_src_port,
            MACH_PORT_NULL,
        ),
        KERN_SUCCESS
    );
    let mut src_addr: u64 = 0;
    assert_eq!(
        darwin_mach_vm_map(
            MACH_TASK_SELF_PORT,
            &raw mut src_addr,
            4096,
            0,
            VM_FLAGS_ANYWHERE,
            copy_src_port,
            0,
            0,
            VM_PROT_RW,
            VM_PROT_RW,
            VM_INHERIT_NONE,
        ),
        KERN_SUCCESS
    );
    let _ = darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, copy_src_port);
    unsafe { *(src_addr as *mut u32) = 0x1234_5678 };

    let mut snap_sz: u64 = 4096;
    let mut snap_port = MACH_PORT_NULL;
    assert_eq!(
        darwin_mach_make_memory_entry_64(
            MACH_TASK_SELF_PORT,
            &raw mut snap_sz,
            src_addr,
            MAP_MEM_VM_COPY | VM_PROT_READ,
            &raw mut snap_port,
            MACH_PORT_NULL,
        ),
        KERN_SUCCESS
    );
    unsafe { *(src_addr as *mut u32) = 0x9999_9999 };

    let mut snap_addr: u64 = 0;
    assert_eq!(
        darwin_mach_vm_map(
            MACH_TASK_SELF_PORT,
            &raw mut snap_addr,
            4096,
            0,
            VM_FLAGS_ANYWHERE,
            snap_port,
            0,
            0,
            VM_PROT_READ,
            VM_PROT_READ,
            VM_INHERIT_NONE,
        ),
        KERN_SUCCESS
    );
    unsafe {
        assert_eq!(*(snap_addr as *const u32), 0x1234_5678);
    }

    assert_eq!(
        darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, snap_addr, 4096),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, src_addr, 4096),
        KERN_SUCCESS
    );
    assert_eq!(
        darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, snap_port),
        KERN_SUCCESS
    );
    let _ = c_int::from(0);
}

#[test]
fn concurrent_multithread_shm_create_subalias_map_and_deallocate_stress() {
    let _res = LibSystemResolver::new();
    const THREADS: usize = 12;
    const ITERS: usize = 250;
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(THREADS));

    let handles: Vec<_> = (0..THREADS)
        .map(|tid| {
            let b = barrier.clone();
            std::thread::spawn(move || {
                b.wait();
                for iter in 0..ITERS {
                    let mut sz: u64 = 12_288;
                    let mut h = MACH_PORT_NULL;
                    assert_eq!(
                        darwin_mach_make_memory_entry_64(
                            MACH_TASK_SELF_PORT,
                            &raw mut sz,
                            0,
                            MAP_MEM_NAMED_CREATE | VM_PROT_RW,
                            &raw mut h,
                            MACH_PORT_NULL,
                        ),
                        KERN_SUCCESS
                    );
                    assert_ne!(h, MACH_PORT_NULL);

                    let mut a1: u64 = 0;
                    assert_eq!(
                        darwin_mach_vm_map(
                            MACH_TASK_SELF_PORT,
                            &raw mut a1,
                            12_288,
                            0,
                            VM_FLAGS_ANYWHERE,
                            h,
                            0,
                            0,
                            VM_PROT_RW,
                            VM_PROT_RW,
                            VM_INHERIT_NONE,
                        ),
                        KERN_SUCCESS
                    );
                    assert_ne!(a1, 0);

                    let mut sub_sz: u64 = 4096;
                    let mut sub_h = MACH_PORT_NULL;
                    assert_eq!(
                        darwin_mach_make_memory_entry_64(
                            MACH_TASK_SELF_PORT,
                            &raw mut sub_sz,
                            a1 + 4096,
                            VM_PROT_RW,
                            &raw mut sub_h,
                            MACH_PORT_NULL,
                        ),
                        KERN_SUCCESS
                    );
                    assert_ne!(sub_h, MACH_PORT_NULL);

                    let mut a2: u64 = 0;
                    assert_eq!(
                        darwin_mach_vm_map(
                            MACH_TASK_SELF_PORT,
                            &raw mut a2,
                            4096,
                            0,
                            VM_FLAGS_ANYWHERE,
                            sub_h,
                            0,
                            0,
                            VM_PROT_RW,
                            VM_PROT_RW,
                            VM_INHERIT_NONE,
                        ),
                        KERN_SUCCESS
                    );
                    assert_ne!(a2, 0);

                    let val: u32 = ((tid * 1000 + iter + 1) as u32) | 0x8000_0000;
                    unsafe {
                        *(a2 as *mut u32) = val;
                        let observed = *((a1 + 4096) as *const u32);
                        assert_eq!(
                            observed, val,
                            "live alias mismatch on tid={tid} iter={iter}: a1={a1:#x} a2={a2:#x}"
                        );
                    }

                    assert_eq!(
                        darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, a2, 4096),
                        KERN_SUCCESS
                    );
                    assert_eq!(
                        darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, a1 + 4096, 4096),
                        KERN_SUCCESS
                    );
                    assert_eq!(
                        darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, a1, 4096),
                        KERN_SUCCESS
                    );
                    assert_eq!(
                        darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, a1 + 8192, 4096),
                        KERN_SUCCESS
                    );
                    assert_eq!(
                        darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, sub_h),
                        KERN_SUCCESS
                    );
                    assert_eq!(
                        darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, h),
                        KERN_SUCCESS
                    );
                }
            })
        })
        .collect();

    for h in handles {
        h.join().expect("stress worker thread panicked");
    }
}
