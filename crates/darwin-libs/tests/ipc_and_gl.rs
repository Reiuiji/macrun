use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::process::Command;
use std::sync::atomic::{AtomicI32, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

use darwin_dyld::SymbolResolver;
use darwin_libs::LibSystemResolver;
use darwin_libs::dispatch::{
    DISPATCH_SOURCE_TYPE_MACH_RECV, DISPATCH_SOURCE_TYPE_PROC, dispatch_get_context,
    dispatch_get_current_queue, dispatch_queue_create, dispatch_release, dispatch_resume,
    dispatch_set_context, dispatch_source_cancel, dispatch_source_create, dispatch_source_get_data,
    dispatch_source_get_handle, dispatch_source_set_cancel_handler_f,
    dispatch_source_set_event_handler, dispatch_source_set_event_handler_f,
    dispatch_source_testcancel,
};
use darwin_libs::mach::{
    AuditToken, BOOTSTRAP_SUCCESS, KERN_SUCCESS, MACH_BOOTSTRAP_PORT, MACH_MSG_SUCCESS,
    MACH_MSG_TYPE_COPY_SEND, MACH_MSG_TYPE_MAKE_SEND, MACH_MSG_TYPE_MAKE_SEND_ONCE,
    MACH_MSG_TYPE_MOVE_SEND, MACH_MSG_TYPE_MOVE_SEND_ONCE, MACH_MSGH_BITS_COMPLEX,
    MACH_PORT_DEAD, MACH_PORT_RIGHT_RECEIVE, MACH_RCV_MSG, MACH_RCV_TIMEOUT, MACH_SEND_MSG,
    MachMsgHeader, darwin_audit_token_to_pid, darwin_bootstrap_check_in, darwin_bootstrap_look_up,
    darwin_mach_make_memory_entry_64, darwin_mach_msg, darwin_mach_port_allocate,
    darwin_mach_port_deallocate, darwin_mach_port_destroy, darwin_mach_vm_deallocate,
    darwin_mach_vm_map, ensure_mach_dir,
};
use darwin_sys::mach::{MACH_PORT_NULL, MACH_TASK_SELF_PORT};

const DISPATCH_PROC_EXIT: usize = 0x8000_0000;

const MACH_MSG_PORT_DESCRIPTOR: u8 = 0;
const MACH_MSG_OOL_DESCRIPTOR: u8 = 1;
const MACH_RCV_TRAILER_AUDIT: u32 = 3 << 24;
const MAP_MEM_NAMED_CREATE: u32 = 0x0002_0000;
const VM_FLAGS_ANYWHERE: i32 = 0x0001;
const DARWIN_POSIX_SPAWN_CLOEXEC_DEFAULT: i16 = 0x4000;

const TEST_MEM_BYTES: &[u8] = b"MACRUN_SHARED_MEM_ENTRY_2026_OK";
const TEST_OOL_BYTES: &[u8] = b"MACRUN_OOL_DESCRIPTOR_PAYLOAD_9876543210";
const TEST_REQ_MAGIC: u64 = 0xCAFE_BABE_1234_5678;
const TEST_REPLY_MAGIC: u64 = 0x1337_BEEF_F00D_CAFE;

#[repr(C)]
struct BlockDescriptor {
    reserved: usize,
    size: usize,
}

#[repr(C)]
struct MachRecvBlock {
    isa: *const c_void,
    flags: i32,
    reserved: i32,
    invoke: extern "C" fn(*mut c_void),
    descriptor: *const BlockDescriptor,
    ctx: *mut ParentIpcContext,
}

struct ParentIpcContext {
    service_port: u32,
    expected_queue: usize,
    expected_child_pid: AtomicI32,
    done: Mutex<bool>,
    cvar: Condvar,
    cancel_done: Mutex<bool>,
    cancel_cvar: Condvar,
    cancel_hit_ctx: AtomicUsize,
    error: Mutex<Option<String>>,
}

extern "C" fn mach_recv_block_invoke(blk_raw: *mut c_void) {
    let blk = unsafe { &*(blk_raw as *const MachRecvBlock) };
    let ctx = unsafe { &*blk.ctx };

    let run = || -> Result<(), String> {
        let cur_q = dispatch_get_current_queue() as usize;
        if cur_q != ctx.expected_queue {
            return Err(format!(
                "DISPATCH_SOURCE_TYPE_MACH_RECV ran on queue 0x{cur_q:x}, expected 0x{:x}",
                ctx.expected_queue
            ));
        }

        let mut rcv_buf = [0u8; 512];
        let rc = darwin_mach_msg(
            rcv_buf.as_mut_ptr() as *mut c_void,
            MACH_RCV_MSG | MACH_RCV_TRAILER_AUDIT | MACH_RCV_TIMEOUT,
            0,
            rcv_buf.len() as u32,
            ctx.service_port,
            2000,
            MACH_PORT_NULL,
        );
        if rc != MACH_MSG_SUCCESS {
            return Err(format!("parent darwin_mach_msg receive failed: 0x{rc:x}"));
        }

        let hdr = unsafe { core::ptr::read_unaligned(rcv_buf.as_ptr() as *const MachMsgHeader) };
        if hdr.msgh_id != 0x4142 {
            return Err(format!("unexpected msgh_id: 0x{:x}", hdr.msgh_id));
        }
        if (hdr.msgh_bits & MACH_MSGH_BITS_COMPLEX) == 0 {
            return Err("expected MACH_MSGH_BITS_COMPLEX on received message".to_string());
        }
        if hdr.msgh_local_port != ctx.service_port {
            return Err(format!(
                "expected msgh_local_port={}, got {}",
                ctx.service_port, hdr.msgh_local_port
            ));
        }
        let reply_port = hdr.msgh_remote_port;
        if reply_port == MACH_PORT_NULL || reply_port == MACH_PORT_DEAD {
            return Err(format!("invalid child reply port: {reply_port}"));
        }

        // Verify MACH_RCV_TRAILER_AUDIT PID matches spawned child PID
        let audit_off = hdr.msgh_size as usize + 20;
        let token = unsafe {
            core::ptr::read_unaligned(rcv_buf.as_ptr().add(audit_off) as *const AuditToken)
        };
        let sender_pid = darwin_audit_token_to_pid(token);
        let expected_pid = ctx.expected_child_pid.load(Ordering::Acquire);
        if sender_pid != expected_pid {
            return Err(format!(
                "audit_token_to_pid mismatch: got {sender_pid}, expected {expected_pid}"
            ));
        }

        // Complex body (#pragma pack(4)): +24 desc_count, +28 desc[0] (12B port), +40 desc[1] (16B OOL), +56 u64 magic
        let desc_count = u32::from_le_bytes(rcv_buf[24..28].try_into().unwrap());
        if desc_count != 2 {
            return Err(format!("expected 2 descriptors, got {desc_count}"));
        }

        // Descriptor 0: MemoryEntry port descriptor (12 bytes at +28..40)
        let mem_port = u32::from_le_bytes(rcv_buf[28..32].try_into().unwrap());
        let mem_disp = rcv_buf[28 + 10] as u32;
        let mem_type = rcv_buf[28 + 11];
        if mem_type != MACH_MSG_PORT_DESCRIPTOR || mem_port == MACH_PORT_NULL {
            return Err(format!(
                "invalid memory entry descriptor: type={mem_type}, port={mem_port}"
            ));
        }
        if mem_disp != MACH_MSG_TYPE_MOVE_SEND {
            return Err(format!("unexpected mem_port disposition: {mem_disp}"));
        }

        let mut mapped_addr = 0u64;
        let map_rc = darwin_mach_vm_map(
            MACH_TASK_SELF_PORT,
            &raw mut mapped_addr,
            4096,
            0,
            VM_FLAGS_ANYWHERE,
            mem_port,
            0,
            0,
            0x1,
            0x3,
            1,
        );
        if map_rc != KERN_SUCCESS || mapped_addr == 0 {
            return Err(format!("parent mach_vm_map failed: {map_rc}"));
        }
        let mem_slice =
            unsafe { core::slice::from_raw_parts(mapped_addr as *const u8, TEST_MEM_BYTES.len()) };
        if mem_slice != TEST_MEM_BYTES {
            let _ = darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, mapped_addr, 4096);
            return Err(format!("shared memory mismatch: {:?}", mem_slice));
        }
        let _ = darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, mapped_addr, 4096);
        let _ = darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, mem_port);

        // Descriptor 1: OOL descriptor (16 bytes at +40..56)
        let ool_type = rcv_buf[40 + 11];
        let ool_addr = unsafe { core::ptr::read_unaligned(rcv_buf.as_ptr().add(40) as *const u64) };
        let ool_size = u32::from_le_bytes(rcv_buf[40 + 12..40 + 16].try_into().unwrap()) as usize;
        if ool_type != MACH_MSG_OOL_DESCRIPTOR || ool_addr == 0 || ool_size != TEST_OOL_BYTES.len()
        {
            return Err(format!(
                "invalid OOL descriptor: type={ool_type}, addr=0x{ool_addr:x}, size={ool_size}"
            ));
        }
        let ool_slice = unsafe { core::slice::from_raw_parts(ool_addr as *const u8, ool_size) };
        if ool_slice != TEST_OOL_BYTES {
            let _ = darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, ool_addr, ool_size as u64);
            return Err(format!("OOL bytes mismatch: {:?}", ool_slice));
        }
        let _ = darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, ool_addr, ool_size as u64);

        let inline_magic =
            unsafe { core::ptr::read_unaligned(rcv_buf.as_ptr().add(56) as *const u64) };
        if inline_magic != TEST_REQ_MAGIC {
            return Err(format!("inline request magic mismatch: 0x{inline_magic:x}"));
        }

        // Send complex reply containing a 12B MACH_MSG_PORT_DESCRIPTOR + 8B magic (48 bytes total, #pragma pack(4))
        let mut extra_port = MACH_PORT_NULL;
        let alloc_rc = darwin_mach_port_allocate(
            MACH_TASK_SELF_PORT,
            MACH_PORT_RIGHT_RECEIVE,
            &raw mut extra_port,
        );
        if alloc_rc != KERN_SUCCESS || extra_port == MACH_PORT_NULL {
            return Err(format!("failed to allocate reply descriptor port: {alloc_rc}"));
        }

        let mut reply_buf = [0u8; 48];
        let reply_hdr = MachMsgHeader {
            msgh_bits: MACH_MSGH_BITS_COMPLEX | MACH_MSG_TYPE_MOVE_SEND_ONCE,
            msgh_size: 48,
            msgh_remote_port: reply_port,
            msgh_local_port: MACH_PORT_NULL,
            msgh_voucher_port: 0,
            msgh_id: 0x4143,
        };
        unsafe {
            core::ptr::write_unaligned(reply_buf.as_mut_ptr() as *mut MachMsgHeader, reply_hdr);
            reply_buf[24..28].copy_from_slice(&1u32.to_le_bytes());
            reply_buf[28..32].copy_from_slice(&extra_port.to_le_bytes());
            reply_buf[28 + 10] = MACH_MSG_TYPE_MAKE_SEND as u8;
            reply_buf[28 + 11] = MACH_MSG_PORT_DESCRIPTOR;
            core::ptr::write_unaligned(
                reply_buf.as_mut_ptr().add(40) as *mut u64,
                TEST_REPLY_MAGIC,
            );
        }
        let send_rc = darwin_mach_msg(
            reply_buf.as_mut_ptr() as *mut c_void,
            MACH_SEND_MSG,
            48,
            0,
            MACH_PORT_NULL,
            0,
            MACH_PORT_NULL,
        );
        let _ = darwin_mach_port_destroy(MACH_TASK_SELF_PORT, extra_port);
        if send_rc != MACH_MSG_SUCCESS {
            return Err(format!("parent reply darwin_mach_msg failed: 0x{send_rc:x}"));
        }

        Ok(())
    };

    if let Err(msg) = run() {
        *ctx.error.lock().unwrap() = Some(msg);
    }
    *ctx.done.lock().unwrap() = true;
    ctx.cvar.notify_all();
}

extern "C" fn mach_recv_cancel_fn(raw_ctx: *mut c_void) {
    if raw_ctx.is_null() {
        return;
    }
    let ctx = unsafe { &*(raw_ctx as *const ParentIpcContext) };
    ctx.cancel_hit_ctx.store(raw_ctx as usize, Ordering::Release);
    *ctx.cancel_done.lock().unwrap() = true;
    ctx.cancel_cvar.notify_all();
}

fn run_ipc_test_child() {
    let _resolver = LibSystemResolver::new();
    let svc_name = std::env::var("MACRUN_IPC_SERVICE").expect("MACRUN_IPC_SERVICE missing");
    let svc_c = CString::new(svc_name).unwrap();

    let mut remote_port = MACH_PORT_NULL;
    let lu = darwin_bootstrap_look_up(MACH_BOOTSTRAP_PORT, svc_c.as_ptr(), &raw mut remote_port);
    assert_eq!(lu, BOOTSTRAP_SUCCESS, "child bootstrap_look_up failed");
    assert_ne!(remote_port, MACH_PORT_NULL);

    let mut reply_port = MACH_PORT_NULL;
    assert_eq!(
        darwin_mach_port_allocate(MACH_TASK_SELF_PORT, MACH_PORT_RIGHT_RECEIVE, &raw mut reply_port),
        KERN_SUCCESS
    );
    assert_ne!(reply_port, MACH_PORT_NULL);

    let mut mem_size = 4096u64;
    let mut mem_port = MACH_PORT_NULL;
    assert_eq!(
        darwin_mach_make_memory_entry_64(
            MACH_TASK_SELF_PORT,
            &raw mut mem_size,
            0,
            MAP_MEM_NAMED_CREATE | 0x3,
            &raw mut mem_port,
            MACH_PORT_NULL,
        ),
        KERN_SUCCESS
    );
    assert_ne!(mem_port, MACH_PORT_NULL);

    let mut mapped_addr = 0u64;
    assert_eq!(
        darwin_mach_vm_map(
            MACH_TASK_SELF_PORT,
            &raw mut mapped_addr,
            4096,
            0,
            VM_FLAGS_ANYWHERE,
            mem_port,
            0,
            0,
            0x3,
            0x7,
            1,
        ),
        KERN_SUCCESS
    );
    unsafe {
        core::ptr::copy_nonoverlapping(
            TEST_MEM_BYTES.as_ptr(),
            mapped_addr as *mut u8,
            TEST_MEM_BYTES.len(),
        );
    }

    let ool_vec = TEST_OOL_BYTES.to_vec();
    let mut req_buf = [0u8; 64];
    let req_hdr = MachMsgHeader {
        msgh_bits: MACH_MSGH_BITS_COMPLEX
            | (MACH_MSG_TYPE_MAKE_SEND_ONCE << 8)
            | MACH_MSG_TYPE_COPY_SEND,
        msgh_size: 64,
        msgh_remote_port: remote_port,
        msgh_local_port: reply_port,
        msgh_voucher_port: 0,
        msgh_id: 0x4142,
    };
    unsafe {
        core::ptr::write_unaligned(req_buf.as_mut_ptr() as *mut MachMsgHeader, req_hdr);
        req_buf[24..28].copy_from_slice(&2u32.to_le_bytes());

        // Descriptor 0: MemoryEntry port (12 bytes at +28..40)
        req_buf[28..32].copy_from_slice(&mem_port.to_le_bytes());
        req_buf[28 + 10] = MACH_MSG_TYPE_COPY_SEND as u8;
        req_buf[28 + 11] = MACH_MSG_PORT_DESCRIPTOR;

        // Descriptor 1: OOL buffer (16 bytes at +40..56; 4-byte packed alignment under #pragma pack(4))
        core::ptr::write_unaligned(
            req_buf.as_mut_ptr().add(40) as *mut u64,
            ool_vec.as_ptr() as u64,
        );
        req_buf[40 + 8] = 0; // deallocate
        req_buf[40 + 9] = 0; // copy
        req_buf[40 + 11] = MACH_MSG_OOL_DESCRIPTOR;
        req_buf[40 + 12..40 + 16].copy_from_slice(&(ool_vec.len() as u32).to_le_bytes());

        core::ptr::write_unaligned(req_buf.as_mut_ptr().add(56) as *mut u64, TEST_REQ_MAGIC);
    }

    assert_eq!(
        darwin_mach_msg(
            req_buf.as_mut_ptr() as *mut c_void,
            MACH_SEND_MSG,
            64,
            0,
            MACH_PORT_NULL,
            0,
            MACH_PORT_NULL,
        ),
        MACH_MSG_SUCCESS
    );

    let mut reply_buf = [0u8; 256];
    assert_eq!(
        darwin_mach_msg(
            reply_buf.as_mut_ptr() as *mut c_void,
            MACH_RCV_MSG | MACH_RCV_TIMEOUT,
            0,
            reply_buf.len() as u32,
            reply_port,
            5000,
            MACH_PORT_NULL,
        ),
        MACH_MSG_SUCCESS
    );

    let reply_hdr = unsafe { core::ptr::read_unaligned(reply_buf.as_ptr() as *const MachMsgHeader) };
    assert_eq!(reply_hdr.msgh_id, 0x4143);
    assert_ne!(reply_hdr.msgh_bits & MACH_MSGH_BITS_COMPLEX, 0);
    assert_eq!(reply_hdr.msgh_local_port, reply_port);
    assert_eq!(
        u32::from_le_bytes(reply_buf[24..28].try_into().unwrap()),
        1
    );
    let returned_port = u32::from_le_bytes(reply_buf[28..32].try_into().unwrap());
    assert_ne!(returned_port, MACH_PORT_NULL);
    assert_ne!(returned_port, MACH_PORT_DEAD);
    assert_eq!(reply_buf[28 + 10], MACH_MSG_TYPE_MOVE_SEND as u8);
    assert_eq!(reply_buf[28 + 11], MACH_MSG_PORT_DESCRIPTOR);
    let reply_magic = unsafe { core::ptr::read_unaligned(reply_buf.as_ptr().add(40) as *const u64) };
    assert_eq!(reply_magic, TEST_REPLY_MAGIC);

    let _ = darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, returned_port);
    let _ = darwin_mach_vm_deallocate(MACH_TASK_SELF_PORT, mapped_addr, 4096);
    let _ = darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, mem_port);
    let _ = darwin_mach_port_deallocate(MACH_TASK_SELF_PORT, remote_port);
    let _ = darwin_mach_port_destroy(MACH_TASK_SELF_PORT, reply_port);
}

#[test]
fn cross_process_mach_ipc_and_dispatch_source() {
    if std::env::var("MACRUN_IPC_TEST_CHILD").as_deref() == Ok("1") {
        run_ipc_test_child();
        return;
    }

    let resolver = LibSystemResolver::new();
    let mach_dir = ensure_mach_dir();
    let svc_name = format!("org.macrun.test.cross_ipc.{}", std::process::id());
    let svc_c = CString::new(svc_name.as_str()).unwrap();

    let mut service_port = MACH_PORT_NULL;
    assert_eq!(
        darwin_bootstrap_check_in(MACH_BOOTSTRAP_PORT, svc_c.as_ptr(), &raw mut service_port),
        BOOTSTRAP_SUCCESS
    );
    assert_ne!(service_port, MACH_PORT_NULL);

    let queue = dispatch_queue_create(c"org.macrun.test.ipc_serial".as_ptr(), core::ptr::null());
    assert!(!queue.is_null());

    let src = dispatch_source_create(
        (&raw const DISPATCH_SOURCE_TYPE_MACH_RECV) as *const c_void,
        service_port as usize,
        0,
        queue,
    );
    assert!(!src.is_null());
    assert_eq!(dispatch_source_get_handle(src), service_port as usize);

    let ctx = Box::new(ParentIpcContext {
        service_port,
        expected_queue: queue as usize,
        expected_child_pid: AtomicI32::new(0),
        done: Mutex::new(false),
        cvar: Condvar::new(),
        cancel_done: Mutex::new(false),
        cancel_cvar: Condvar::new(),
        cancel_hit_ctx: AtomicUsize::new(0),
        error: Mutex::new(None),
    });
    let ctx_ptr = Box::into_raw(ctx);
    dispatch_set_context(src, ctx_ptr as *mut c_void);
    assert_eq!(dispatch_get_context(src), ctx_ptr as *mut c_void);

    let desc = BlockDescriptor {
        reserved: 0,
        size: core::mem::size_of::<MachRecvBlock>(),
    };
    let stack_blk_isa = resolver
        .resolve(None, "__NSConcreteStackBlock")
        .expect("__NSConcreteStackBlock missing") as *const c_void;
    let mut blk = MachRecvBlock {
        isa: stack_blk_isa,
        flags: 0,
        reserved: 0,
        invoke: mach_recv_block_invoke,
        descriptor: &raw const desc,
        ctx: ctx_ptr,
    };
    dispatch_source_set_event_handler(src, (&raw mut blk) as *mut c_void);
    dispatch_source_set_cancel_handler_f(src, Some(mach_recv_cancel_fn));
    dispatch_resume(src);

    let exe = std::env::current_exe().unwrap();
    let mut child = Command::new(exe)
        .arg("--exact")
        .arg("cross_process_mach_ipc_and_dispatch_source")
        .env("MACRUN_IPC_TEST_CHILD", "1")
        .env("MACRUN_MACH_DIR", &mach_dir)
        .env("MACRUN_IPC_SERVICE", &svc_name)
        .spawn()
        .expect("failed to spawn cross-process IPC test child");

    unsafe {
        (*ctx_ptr)
            .expected_child_pid
            .store(child.id() as i32, Ordering::Release);
    }

    // Wait for DISPATCH_SOURCE_TYPE_MACH_RECV handler completion
    {
        let ctx_ref = unsafe { &*ctx_ptr };
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut done = ctx_ref.done.lock().unwrap();
        while !*done {
            let rem = deadline.saturating_duration_since(Instant::now());
            assert!(!rem.is_zero(), "timed out waiting for MACH_RECV dispatch handler");
            let (ng, res) = ctx_ref.cvar.wait_timeout(done, rem).unwrap();
            done = ng;
            if res.timed_out() && !*done {
                panic!("timed out waiting for MACH_RECV dispatch handler");
            }
        }
        if let Some(err) = ctx_ref.error.lock().unwrap().take() {
            panic!("MACH_RECV handler error: {err}");
        }
    }

    let status = child.wait().expect("failed to wait on IPC child");
    assert!(status.success(), "IPC child exited with {status}");

    // Test dispatch_source_cancel + cancel handler invocation
    assert_eq!(dispatch_source_testcancel(src), 0);
    dispatch_source_cancel(src);
    assert_ne!(dispatch_source_testcancel(src), 0);

    {
        let ctx_ref = unsafe { &*ctx_ptr };
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut cdone = ctx_ref.cancel_done.lock().unwrap();
        while !*cdone {
            let rem = deadline.saturating_duration_since(Instant::now());
            assert!(!rem.is_zero(), "timed out waiting for cancel handler");
            let (ng, _) = ctx_ref.cancel_cvar.wait_timeout(cdone, rem).unwrap();
            cdone = ng;
        }
        assert_eq!(
            ctx_ref.cancel_hit_ctx.load(Ordering::Acquire),
            ctx_ptr as usize
        );
    }

    dispatch_release(src);
    dispatch_release(queue);
    let _ = darwin_mach_port_destroy(MACH_TASK_SELF_PORT, service_port);
    unsafe { drop(Box::from_raw(ctx_ptr)) };
}

struct ProcExitContext {
    done: Mutex<bool>,
    cvar: Condvar,
    seen_data: AtomicUsize,
}

extern "C" fn proc_exit_handler(raw_ctx: *mut c_void) {
    if raw_ctx.is_null() {
        return;
    }
    let ctx = unsafe { &*(raw_ctx as *const ProcExitContext) };
    ctx.seen_data.fetch_add(1, Ordering::AcqRel);
    *ctx.done.lock().unwrap() = true;
    ctx.cvar.notify_all();
}

#[test]
fn dispatch_source_proc_fires_on_child_exit() {
    if std::env::var("MACRUN_PROC_TEST_CHILD").as_deref() == Ok("1") {
        std::thread::sleep(Duration::from_millis(60));
        return;
    }

    let _resolver = LibSystemResolver::new();
    let exe = std::env::current_exe().unwrap();
    let mut child = Command::new(exe)
        .arg("--exact")
        .arg("dispatch_source_proc_fires_on_child_exit")
        .env("MACRUN_PROC_TEST_CHILD", "1")
        .spawn()
        .expect("failed to spawn proc test child");

    let child_pid = child.id() as usize;
    let queue = dispatch_queue_create(c"org.macrun.test.proc_q".as_ptr(), core::ptr::null());
    let src = dispatch_source_create(
        (&raw const DISPATCH_SOURCE_TYPE_PROC) as *const c_void,
        child_pid,
        DISPATCH_PROC_EXIT,
        queue,
    );
    assert!(!src.is_null());
    assert_eq!(dispatch_source_get_handle(src), child_pid);

    let ctx = Box::new(ProcExitContext {
        done: Mutex::new(false),
        cvar: Condvar::new(),
        seen_data: AtomicUsize::new(0),
    });
    let ctx_ptr = Box::into_raw(ctx);
    dispatch_set_context(src, ctx_ptr as *mut c_void);
    dispatch_source_set_event_handler_f(src, Some(proc_exit_handler));
    dispatch_resume(src);

    {
        let ctx_ref = unsafe { &*ctx_ptr };
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut done = ctx_ref.done.lock().unwrap();
        while !*done {
            let rem = deadline.saturating_duration_since(Instant::now());
            assert!(!rem.is_zero(), "timed out waiting for DISPATCH_SOURCE_TYPE_PROC");
            let (ng, _) = ctx_ref.cvar.wait_timeout(done, rem).unwrap();
            done = ng;
        }
        assert!(ctx_ref.seen_data.load(Ordering::Acquire) >= 1);
    }

    let status = child.wait().expect("failed to wait on proc test child");
    assert!(status.success());
    let data = dispatch_source_get_data(src);
    assert_ne!(data & DISPATCH_PROC_EXIT, 0);

    dispatch_source_cancel(src);
    dispatch_release(src);
    dispatch_release(queue);
    unsafe { drop(Box::from_raw(ctx_ptr)) };
}

fn run_sandbox_apply_child() {
    let resolver = LibSystemResolver::new();
    let getpid: extern "C" fn() -> c_int =
        unsafe { core::mem::transmute(resolver.resolve(None, "_getpid").unwrap()) };
    let sandbox_check: extern "C" fn(c_int, *const c_char, c_int) -> c_int =
        unsafe { core::mem::transmute(resolver.resolve(None, "_sandbox_check").unwrap()) };
    let create_params: extern "C" fn() -> *mut c_void = unsafe {
        core::mem::transmute(resolver.resolve(None, "_sandbox_create_params").unwrap())
    };
    let compile_str: extern "C" fn(*const c_char, *mut c_void, *mut *mut c_char) -> *mut c_void = unsafe {
        core::mem::transmute(resolver.resolve(None, "_sandbox_compile_string").unwrap())
    };
    let apply: extern "C" fn(*mut c_void) -> c_int =
        unsafe { core::mem::transmute(resolver.resolve(None, "_sandbox_apply").unwrap()) };
    let free_prof: extern "C" fn(*mut c_void) =
        unsafe { core::mem::transmute(resolver.resolve(None, "_sandbox_free_profile").unwrap()) };
    let free_params: extern "C" fn(*mut c_void) =
        unsafe { core::mem::transmute(resolver.resolve(None, "_sandbox_free_params").unwrap()) };

    let pid = getpid();
    assert_eq!(sandbox_check(pid, core::ptr::null(), 0), 0);
    assert_eq!(sandbox_check(pid, c"file-read-data".as_ptr(), 0), 0);

    let params = create_params();
    assert!(!params.is_null());
    let mut err: *mut c_char = core::ptr::null_mut();
    let prof = compile_str(c"(version 1)(allow default)".as_ptr(), params, &raw mut err);
    assert!(!prof.is_null());
    assert!(err.is_null());
    assert_eq!(apply(prof), 0);
    free_prof(prof);
    free_params(params);

    assert_eq!(sandbox_check(pid, core::ptr::null(), 0), 1);
    assert_eq!(sandbox_check(pid, c"file-read-data".as_ptr(), 0), 0);
}

fn run_sandbox_init_child() {
    let resolver = LibSystemResolver::new();
    let getpid: extern "C" fn() -> c_int =
        unsafe { core::mem::transmute(resolver.resolve(None, "_getpid").unwrap()) };
    let sandbox_check: extern "C" fn(c_int, *const c_char, c_int) -> c_int =
        unsafe { core::mem::transmute(resolver.resolve(None, "_sandbox_check").unwrap()) };
    let sandbox_init_with_params: extern "C" fn(
        *const c_char,
        u64,
        *const *const c_char,
        *mut *mut c_char,
    ) -> c_int = unsafe {
        core::mem::transmute(
            resolver
                .resolve(None, "_sandbox_init_with_parameters")
                .unwrap(),
        )
    };

    let pid = getpid();
    assert_eq!(sandbox_check(pid, core::ptr::null(), 0), 0);

    let mut err: *mut c_char = core::ptr::null_mut();
    let params = [core::ptr::null::<c_char>()];
    assert_eq!(
        sandbox_init_with_params(
            c"pure-computation".as_ptr(),
            0,
            params.as_ptr(),
            &raw mut err
        ),
        0
    );
    assert!(err.is_null());
    assert_eq!(sandbox_check(pid, core::ptr::null(), 0), 1);
    assert_eq!(sandbox_check(pid, c"file-read-data".as_ptr(), 0), 0);
}

#[test]
fn sandbox_check_tracks_sandbox_apply_and_init_in_isolated_subprocesses() {
    match std::env::var("MACRUN_SANDBOX_CHILD").as_deref() {
        Ok("apply") => {
            run_sandbox_apply_child();
            return;
        }
        Ok("init_params") => {
            run_sandbox_init_child();
            return;
        }
        _ => {}
    }

    let exe = std::env::current_exe().unwrap();
    for mode in ["apply", "init_params"] {
        let status = Command::new(&exe)
            .arg("--exact")
            .arg("sandbox_check_tracks_sandbox_apply_and_init_in_isolated_subprocesses")
            .env("MACRUN_SANDBOX_CHILD", mode)
            .status()
            .expect("failed to run isolated sandbox child");
        assert!(status.success(), "sandbox child ({mode}) failed: {status}");
    }
}

#[test]
fn posix_spawn_cloexec_default_inherits_only_specified_fd() {
    unsafe extern "C" {
        fn pipe(fds: *mut c_int) -> c_int;
        fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
        fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
        fn close(fd: c_int) -> c_int;
        fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
        fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
    }
    const LINUX_F_GETFD: c_int = 1;

    if std::env::var("MACRUN_SPAWN_CLOEXEC_CHILD").as_deref() == Ok("1") {
        let rfd: c_int = std::env::var("MACRUN_TEST_READ_FD")
            .unwrap()
            .parse()
            .unwrap();
        let wfd: c_int = std::env::var("MACRUN_TEST_WRITE_FD")
            .unwrap()
            .parse()
            .unwrap();

        // Non-inherited write_fd MUST be closed by POSIX_SPAWN_CLOEXEC_DEFAULT
        assert_eq!(unsafe { fcntl(wfd, LINUX_F_GETFD) }, -1);

        let mut out = Vec::new();
        let mut buf = [0u8; 64];
        loop {
            let n = unsafe { read(rfd, buf.as_mut_ptr() as *mut c_void, buf.len()) };
            if n == 0 {
                break;
            }
            assert!(n > 0, "read on inherited fd failed: {n}");
            out.extend_from_slice(&buf[..n as usize]);
        }
        assert_eq!(out, b"CLOEXEC_DEFAULT_OK");
        unsafe { close(rfd) };
        return;
    }

    let resolver = LibSystemResolver::new();
    let posix_spawn: extern "C" fn(
        *mut c_int,
        *const c_char,
        *const *mut c_void,
        *const *mut c_void,
        *const *const c_char,
        *const *const c_char,
    ) -> c_int = unsafe { core::mem::transmute(resolver.resolve(None, "_posix_spawn").unwrap()) };
    let attr_init: extern "C" fn(*mut *mut c_void) -> c_int = unsafe {
        core::mem::transmute(resolver.resolve(None, "_posix_spawnattr_init").unwrap())
    };
    let attr_setflags: extern "C" fn(*mut *mut c_void, i16) -> c_int = unsafe {
        core::mem::transmute(resolver.resolve(None, "_posix_spawnattr_setflags").unwrap())
    };
    let attr_destroy: extern "C" fn(*mut *mut c_void) -> c_int = unsafe {
        core::mem::transmute(resolver.resolve(None, "_posix_spawnattr_destroy").unwrap())
    };
    let fa_init: extern "C" fn(*mut *mut c_void) -> c_int = unsafe {
        core::mem::transmute(
            resolver
                .resolve(None, "_posix_spawn_file_actions_init")
                .unwrap(),
        )
    };
    let fa_addinherit: extern "C" fn(*mut *mut c_void, c_int) -> c_int = unsafe {
        core::mem::transmute(
            resolver
                .resolve(None, "_posix_spawn_file_actions_addinherit_np")
                .unwrap(),
        )
    };
    let fa_destroy: extern "C" fn(*mut *mut c_void) -> c_int = unsafe {
        core::mem::transmute(
            resolver
                .resolve(None, "_posix_spawn_file_actions_destroy")
                .unwrap(),
        )
    };

    // Open pipe WITHOUT O_CLOEXEC
    let mut fds = [-1i32; 2];
    assert_eq!(unsafe { pipe(fds.as_mut_ptr()) }, 0);
    let read_fd = fds[0];
    let write_fd = fds[1];

    let mut attr: *mut c_void = core::ptr::null_mut();
    let mut fa: *mut c_void = core::ptr::null_mut();
    assert_eq!(attr_init(&raw mut attr), 0);
    assert_eq!(attr_setflags(&raw mut attr, DARWIN_POSIX_SPAWN_CLOEXEC_DEFAULT), 0);
    assert_eq!(fa_init(&raw mut fa), 0);
    assert_eq!(fa_addinherit(&raw mut fa, read_fd), 0);

    let exe = CString::new(std::env::current_exe().unwrap().to_string_lossy().as_bytes()).unwrap();
    let arg_exact = c"--exact";
    let arg_name = c"posix_spawn_cloexec_default_inherits_only_specified_fd";
    let argv = [exe.as_ptr(), arg_exact.as_ptr(), arg_name.as_ptr(), core::ptr::null()];

    let env_child = CString::new("MACRUN_SPAWN_CLOEXEC_CHILD=1").unwrap();
    let env_rfd = CString::new(format!("MACRUN_TEST_READ_FD={read_fd}")).unwrap();
    let env_wfd = CString::new(format!("MACRUN_TEST_WRITE_FD={write_fd}")).unwrap();
    let envp = [
        env_child.as_ptr(),
        env_rfd.as_ptr(),
        env_wfd.as_ptr(),
        core::ptr::null(),
    ];

    let mut pid: c_int = 0;
    let rc = posix_spawn(
        &raw mut pid,
        exe.as_ptr(),
        &raw const fa,
        &raw const attr,
        argv.as_ptr(),
        envp.as_ptr(),
    );
    assert_eq!(rc, 0);
    assert!(pid > 0);

    assert_eq!(fa_destroy(&raw mut fa), 0);
    assert_eq!(attr_destroy(&raw mut attr), 0);

    // Parent closes read_fd, writes payload, and closes write_fd; child sees EOF only if write_fd wasn't leaked
    unsafe { close(read_fd) };
    let msg = b"CLOEXEC_DEFAULT_OK";
    assert_eq!(
        unsafe { write(write_fd, msg.as_ptr() as *const c_void, msg.len()) },
        msg.len() as isize
    );
    unsafe { close(write_fd) };

    let mut status: c_int = -1;
    assert_eq!(unsafe { waitpid(pid, &raw mut status, 0) }, pid);
    assert_eq!(status, 0);
}

#[test]
fn nsopengl_pixel_format_context_and_gl_get_string() {
    let resolver = LibSystemResolver::new();
    let look_up_class: extern "C" fn(*const c_char) -> *const c_void =
        unsafe { core::mem::transmute(resolver.resolve(None, "_objc_lookUpClass").unwrap()) };
    let sel_reg: extern "C" fn(*const c_char) -> *const c_char =
        unsafe { core::mem::transmute(resolver.resolve(None, "_sel_registerName").unwrap()) };
    let objc_alloc: extern "C" fn(*mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(resolver.resolve(None, "_objc_alloc").unwrap()) };
    let objc_release: extern "C" fn(*mut c_void) =
        unsafe { core::mem::transmute(resolver.resolve(None, "_objc_release").unwrap()) };
    let msg_addr = resolver.resolve(None, "_objc_msgSend").unwrap();

    let pf_cls = look_up_class(c"NSOpenGLPixelFormat".as_ptr()) as *mut c_void;
    let ctx_cls = look_up_class(c"NSOpenGLContext".as_ptr()) as *mut c_void;
    assert!(!pf_cls.is_null());
    assert!(!ctx_cls.is_null());

    let attribs: [c_int; 13] = [
        73, // NSOpenGLPFAAccelerated
        5,  // NSOpenGLPFADoubleBuffer
        8, 24, // NSOpenGLPFAColorSize
        11, 8, // NSOpenGLPFAAlphaSize
        12, 24, // NSOpenGLPFADepthSize
        13, 8, // NSOpenGLPFAStencilSize
        99, 0x3200, // NSOpenGLPFAOpenGLProfile = 3.2 Core
        0,
    ];

    let msg_ptr_ptr: extern "C" fn(*mut c_void, *const c_char, *const c_int) -> *mut c_void =
        unsafe { core::mem::transmute(msg_addr) };
    let msg_init_ctx: extern "C" fn(
        *mut c_void,
        *const c_char,
        *mut c_void,
        *mut c_void,
    ) -> *mut c_void = unsafe { core::mem::transmute(msg_addr) };
    let msg_noarg: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
        unsafe { core::mem::transmute(msg_addr) };

    let pf_alloc = objc_alloc(pf_cls);
    assert!(!pf_alloc.is_null());
    let pf = msg_ptr_ptr(
        pf_alloc,
        sel_reg(c"initWithAttributes:".as_ptr()),
        attribs.as_ptr(),
    );
    assert!(!pf.is_null());

    // kCGLPFAScreenMask (84) must return a non-zero display mask (1) for virtual screen 0
    let msg_get_val: extern "C" fn(*mut c_void, *const c_char, *mut c_int, c_int, c_int) -> *mut c_void =
        unsafe { core::mem::transmute(msg_addr) };
    let mut screen_mask: c_int = 0;
    let _ = msg_get_val(
        pf,
        sel_reg(c"getValues:forAttribute:forVirtualScreen:".as_ptr()),
        &raw mut screen_mask,
        84,
        0,
    );
    assert_eq!(screen_mask, 1);

    let ctx1_alloc = objc_alloc(ctx_cls);
    let ctx1 = msg_init_ctx(
        ctx1_alloc,
        sel_reg(c"initWithFormat:shareContext:".as_ptr()),
        pf,
        core::ptr::null_mut(),
    );
    assert!(!ctx1.is_null());
    assert_eq!(msg_noarg(ctx1, sel_reg(c"pixelFormat".as_ptr())), pf);
    assert!(!msg_noarg(ctx1, sel_reg(c"CGLContextObj".as_ptr())).is_null());

    // Create shared context
    let ctx2_alloc = objc_alloc(ctx_cls);
    let ctx2 = msg_init_ctx(
        ctx2_alloc,
        sel_reg(c"initWithFormat:shareContext:".as_ptr()),
        pf,
        ctx1,
    );
    assert!(!ctx2.is_null());

    // Make ctx1 current and query glGetString(GL_VERSION)
    let _ = msg_noarg(ctx1, sel_reg(c"makeCurrentContext".as_ptr()));
    assert_eq!(
        msg_noarg(ctx_cls, sel_reg(c"currentContext".as_ptr())),
        ctx1
    );

    let gl_get_string_addr = resolver
        .resolve(
            Some("/System/Library/Frameworks/OpenGL.framework/OpenGL"),
            "_glGetString",
        )
        .expect("_glGetString must resolve via OpenGL.framework");
    let gl_get_string: extern "C" fn(u32) -> *const c_char =
        unsafe { core::mem::transmute(gl_get_string_addr) };
    let ver_ptr = gl_get_string(0x1F02); // GL_VERSION
    assert!(!ver_ptr.is_null());
    let ver_str = unsafe { CStr::from_ptr(ver_ptr) }
        .to_str()
        .expect("GL_VERSION must be valid UTF-8");
    assert!(!ver_str.is_empty());

    // Switch to shared ctx2 and back to clearCurrentContext
    let _ = msg_noarg(ctx2, sel_reg(c"makeCurrentContext".as_ptr()));
    assert_eq!(
        msg_noarg(ctx_cls, sel_reg(c"currentContext".as_ptr())),
        ctx2
    );
    let _ = msg_noarg(ctx_cls, sel_reg(c"clearCurrentContext".as_ptr()));
    assert!(msg_noarg(ctx_cls, sel_reg(c"currentContext".as_ptr())).is_null());

    objc_release(ctx2);
    objc_release(ctx1);
    objc_release(pf);
}

#[test]
fn nsapp_global_starts_null_until_shared_application() {
    if std::env::var("MACRUN_NSAPP_CHILD").as_deref() == Ok("1") {
        let resolver = LibSystemResolver::new();
        let nsapp_ptr = resolver
            .resolve(None, "_NSApp")
            .expect("_NSApp must resolve") as *const usize;
        assert_eq!(unsafe { *nsapp_ptr }, 0, "_NSApp must start null before sharedApplication");

        let look_up_class: extern "C" fn(*const c_char) -> *const c_void =
            unsafe { core::mem::transmute(resolver.resolve(None, "_objc_lookUpClass").unwrap()) };
        let sel_reg: extern "C" fn(*const c_char) -> *const c_char =
            unsafe { core::mem::transmute(resolver.resolve(None, "_sel_registerName").unwrap()) };
        let msg_noarg: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
            unsafe { core::mem::transmute(resolver.resolve(None, "_objc_msgSend").unwrap()) };

        let app_cls = look_up_class(c"NSApplication".as_ptr()) as *mut c_void;
        assert!(!app_cls.is_null());
        let app = msg_noarg(app_cls, sel_reg(c"sharedApplication".as_ptr()));
        assert!(!app.is_null());
        assert_eq!(unsafe { *nsapp_ptr }, app as usize);
        return;
    }

    let exe = std::env::current_exe().unwrap();
    let status = Command::new(exe)
        .arg("--exact")
        .arg("nsapp_global_starts_null_until_shared_application")
        .env("MACRUN_NSAPP_CHILD", "1")
        .status()
        .expect("failed to run isolated NSApp child");
    assert!(status.success(), "NSApp child failed: {status}");
}

#[repr(C)]
struct RunLoopPerformBlock {
    isa: *const c_void,
    flags: i32,
    reserved: i32,
    invoke: extern "C" fn(*mut c_void),
    descriptor: *const BlockDescriptor,
    counter: *const AtomicUsize,
}

extern "C" fn runloop_perform_block_invoke(blk_raw: *mut c_void) {
    let blk = unsafe { &*(blk_raw as *const RunLoopPerformBlock) };
    unsafe { &*blk.counter }.fetch_add(1, Ordering::SeqCst);
}

#[repr(C)]
struct LinuxTimespec {
    tv_sec: i64,
    tv_nsec: i64,
}

unsafe extern "C" {
    fn clock_gettime(clk_id: c_int, tp: *mut LinuxTimespec) -> c_int;
}

fn thread_cpu_time_ns() -> u64 {
    const CLOCK_THREAD_CPUTIME_ID: c_int = 3;
    let mut ts = LinuxTimespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    let rc = unsafe { clock_gettime(CLOCK_THREAD_CPUTIME_ID, &raw mut ts) };
    assert_eq!(rc, 0, "clock_gettime(CLOCK_THREAD_CPUTIME_ID) failed");
    (ts.tv_sec as u64) * 1_000_000_000 + (ts.tv_nsec as u64)
}

#[test]
fn nsrunloop_distant_future_wakes_on_perform_block_and_stop_without_busy_spin() {
    std::thread::spawn(|| {
        let resolver = LibSystemResolver::new();
        let look_up_class: extern "C" fn(*const c_char) -> *const c_void =
            unsafe { core::mem::transmute(resolver.resolve(None, "_objc_lookUpClass").unwrap()) };
        let sel_reg: extern "C" fn(*const c_char) -> *const c_char =
            unsafe { core::mem::transmute(resolver.resolve(None, "_sel_registerName").unwrap()) };
        let msg_noarg: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
            unsafe { core::mem::transmute(resolver.resolve(None, "_objc_msgSend").unwrap()) };
        let msg_run_mode: extern "C" fn(
            *mut c_void,
            *const c_char,
            *mut c_void,
            *mut c_void,
        ) -> usize =
            unsafe { core::mem::transmute(resolver.resolve(None, "_objc_msgSend").unwrap()) };

        let cf_run_loop_stop: extern "C" fn(*mut c_void) =
            unsafe { core::mem::transmute(resolver.resolve(None, "_CFRunLoopStop").unwrap()) };
        let cf_run_loop_perform_block: extern "C" fn(*mut c_void, *const c_void, *mut c_void) =
            unsafe {
                core::mem::transmute(resolver.resolve(None, "_CFRunLoopPerformBlock").unwrap())
            };
        let cf_run_loop_run_in_mode: extern "C" fn(*const c_void, f64, u8) -> c_int =
            unsafe { core::mem::transmute(resolver.resolve(None, "_CFRunLoopRunInMode").unwrap()) };

        let default_mode_sym = resolver
            .resolve(None, "_NSDefaultRunLoopMode")
            .expect("_NSDefaultRunLoopMode must resolve")
            as *const *mut c_void;
        let default_mode = unsafe { *default_mode_sym };
        assert!(!default_mode.is_null());

        let stack_block_isa = resolver
            .resolve(None, "__NSConcreteStackBlock")
            .expect("__NSConcreteStackBlock must resolve")
            as *const c_void;

        let rl_cls = look_up_class(c"NSRunLoop".as_ptr()) as *mut c_void;
        let date_cls = look_up_class(c"NSDate".as_ptr()) as *mut c_void;
        assert!(!rl_cls.is_null() && !date_cls.is_null());

        let ns_rl = msg_noarg(rl_cls, sel_reg(c"currentRunLoop".as_ptr()));
        let cf_rl = msg_noarg(ns_rl, sel_reg(c"getCFRunLoop".as_ptr()));
        let distant_future = msg_noarg(date_cls, sel_reg(c"distantFuture".as_ptr()));
        assert!(!ns_rl.is_null() && !cf_rl.is_null() && !distant_future.is_null());

        // 1. CFRunLoopPerformBlock from a background thread wakes runMode:beforeDate:[NSDate distantFuture]
        let counter = std::sync::Arc::new(AtomicUsize::new(0));
        let counter_ptr = std::sync::Arc::as_ptr(&counter) as usize;
        let cf_rl_addr = cf_rl as usize;
        let mode_addr = default_mode as usize;
        let isa_addr = stack_block_isa as usize;

        let t_perform = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            let desc = BlockDescriptor {
                reserved: 0,
                size: core::mem::size_of::<RunLoopPerformBlock>(),
            };
            let mut blk = RunLoopPerformBlock {
                isa: isa_addr as *const c_void,
                flags: 0,
                reserved: 0,
                invoke: runloop_perform_block_invoke,
                descriptor: &raw const desc,
                counter: counter_ptr as *const AtomicUsize,
            };
            cf_run_loop_perform_block(
                cf_rl_addr as *mut c_void,
                mode_addr as *const c_void,
                (&raw mut blk) as *mut c_void,
            );
        });

        let t0 = Instant::now();
        let ran = msg_run_mode(
            ns_rl,
            sel_reg(c"runMode:beforeDate:".as_ptr()),
            default_mode,
            distant_future,
        );
        let elapsed_perform = t0.elapsed();
        t_perform.join().unwrap();
        assert_eq!(ran, 1, "runMode:beforeDate: must return YES when woken by performBlock");
        assert_eq!(counter.load(Ordering::SeqCst), 1, "performed block must execute");
        assert!(
            elapsed_perform < Duration::from_secs(2),
            "performBlock wake took too long: {elapsed_perform:?}"
        );

        // 2. CFRunLoopStop from a background thread wakes runMode:beforeDate:[NSDate distantFuture]
        let t_stop = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(50));
            cf_run_loop_stop(cf_rl_addr as *mut c_void);
        });

        let t1 = Instant::now();
        let stopped = msg_run_mode(
            ns_rl,
            sel_reg(c"runMode:beforeDate:".as_ptr()),
            default_mode,
            distant_future,
        );
        let elapsed_stop = t1.elapsed();
        t_stop.join().unwrap();
        assert_eq!(stopped, 1, "runMode:beforeDate: must return YES when stopped");
        assert!(
            elapsed_stop < Duration::from_secs(2),
            "CFRunLoopStop wake took too long: {elapsed_stop:?}"
        );

        // 3. Timed wait sleeps cleanly without 100% CPU busy-spin
        let wall_start = Instant::now();
        let cpu_start = thread_cpu_time_ns();
        let run_res = cf_run_loop_run_in_mode(default_mode, 0.15, 1);
        let wall_elapsed = wall_start.elapsed();
        let cpu_delta_ns = thread_cpu_time_ns().saturating_sub(cpu_start);
        assert_eq!(run_res, 3, "timed CFRunLoopRunInMode must return kCFRunLoopRunTimedOut (3)");
        assert!(
            wall_elapsed >= Duration::from_millis(100),
            "CFRunLoopRunInMode returned early: {wall_elapsed:?}"
        );
        assert!(
            cpu_delta_ns < 50_000_000,
            "CFRunLoopRunInMode busy-spun: cpu_delta_ns={cpu_delta_ns} over wall={wall_elapsed:?}"
        );
    })
    .join()
    .unwrap();
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RegTestMachMsgBody {
    msgh_descriptor_count: u32,
}

#[repr(C, packed(4))]
#[derive(Clone, Copy)]
struct RegTestMachMsgPortDescriptor {
    name: u32,
    pad1: u32,
    pad2: u16,
    disposition: u8,
    type_: u8,
}

#[repr(C, packed(4))]
struct RegTestPortMsgSend {
    hdr: MachMsgHeader,
    body: RegTestMachMsgBody,
    desc: RegTestMachMsgPortDescriptor,
    tag: u32,
}

#[repr(C, packed(4))]
struct RegTestPortMsgRecv {
    hdr: MachMsgHeader,
    body: RegTestMachMsgBody,
    desc: RegTestMachMsgPortDescriptor,
    tag: u32,
    trailer: [u32; 2],
}

#[repr(C)]
struct RegTestSimpleMsgSend {
    hdr: MachMsgHeader,
    val: u64,
}

#[repr(C)]
struct RegTestSimpleMsgRecv {
    hdr: MachMsgHeader,
    val: u64,
    trailer: [u32; 2],
}

fn reg_wait_service(
    bootstrap_look_up: extern "C" fn(u32, *const c_char, *mut u32) -> c_int,
    bootstrap_port: u32,
    name: &CString,
) -> u32 {
    let mut port = MACH_PORT_NULL;
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(5) {
        let kr = bootstrap_look_up(bootstrap_port, name.as_ptr(), &raw mut port);
        if kr == BOOTSTRAP_SUCCESS && port != MACH_PORT_NULL {
            return port;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("timed out waiting for bootstrap service {:?}", name);
}

fn run_move_receive_3proc_role(test_name: &str, with_local_send: bool, role: &str) {
    let resolver = LibSystemResolver::new();
    let task = MACH_TASK_SELF_PORT;
    let bootstrap_port = unsafe {
        *(resolver
            .resolve(None, "_bootstrap_port")
            .expect("_bootstrap_port missing") as *const u32)
    };
    let bootstrap_register: extern "C" fn(u32, *const c_char, u32) -> c_int =
        unsafe { core::mem::transmute(resolver.resolve(None, "_bootstrap_register").unwrap()) };
    let bootstrap_look_up: extern "C" fn(u32, *const c_char, *mut u32) -> c_int =
        unsafe { core::mem::transmute(resolver.resolve(None, "_bootstrap_look_up").unwrap()) };
    let port_insert_right: extern "C" fn(u32, u32, u32, u32) -> c_int =
        unsafe { core::mem::transmute(resolver.resolve(None, "_mach_port_insert_right").unwrap()) };
    let port_get_refs: extern "C" fn(u32, u32, u32, *mut u32) -> c_int =
        unsafe { core::mem::transmute(resolver.resolve(None, "_mach_port_get_refs").unwrap()) };

    let svc_target = CString::new(format!("org.macrun.reg.{test_name}.target")).unwrap();
    let svc_ready = CString::new(format!("org.macrun.reg.{test_name}.ready")).unwrap();
    let svc_c = CString::new(format!("org.macrun.reg.{test_name}.proc_c")).unwrap();
    let svc_moved = CString::new(format!("org.macrun.reg.{test_name}.moved")).unwrap();
    let svc_done = CString::new(format!("org.macrun.reg.{test_name}.done")).unwrap();

    match role {
        "a" => {
            let mut target = MACH_PORT_NULL;
            let mut ready = MACH_PORT_NULL;
            let mut done = MACH_PORT_NULL;
            assert_eq!(
                darwin_mach_port_allocate(task, MACH_PORT_RIGHT_RECEIVE, &raw mut target),
                KERN_SUCCESS
            );
            if with_local_send {
                assert_eq!(
                    port_insert_right(task, target, target, MACH_MSG_TYPE_MAKE_SEND),
                    KERN_SUCCESS
                );
            }
            let mut refs_send = 999u32;
            let _ = port_get_refs(task, target, 0, &raw mut refs_send);
            assert_eq!(refs_send, u32::from(with_local_send));

            assert_eq!(
                bootstrap_register(bootstrap_port, svc_target.as_ptr(), target),
                BOOTSTRAP_SUCCESS
            );
            assert_eq!(
                darwin_mach_port_allocate(task, MACH_PORT_RIGHT_RECEIVE, &raw mut ready),
                KERN_SUCCESS
            );
            assert_eq!(
                bootstrap_register(bootstrap_port, svc_ready.as_ptr(), ready),
                BOOTSTRAP_SUCCESS
            );
            assert_eq!(
                darwin_mach_port_allocate(task, MACH_PORT_RIGHT_RECEIVE, &raw mut done),
                KERN_SUCCESS
            );
            assert_eq!(
                bootstrap_register(bootstrap_port, svc_done.as_ptr(), done),
                BOOTSTRAP_SUCCESS
            );

            // Wait for B to send m1 (queued in A's receive queue) before moving receive right
            let mut sig = RegTestSimpleMsgRecv {
                hdr: MachMsgHeader::default(),
                val: 0,
                trailer: [0; 2],
            };
            assert_eq!(
                darwin_mach_msg(
                    (&raw mut sig) as *mut c_void,
                    MACH_RCV_MSG | MACH_RCV_TIMEOUT,
                    0,
                    core::mem::size_of::<RegTestSimpleMsgRecv>() as u32,
                    ready,
                    5000,
                    MACH_PORT_NULL,
                ),
                MACH_MSG_SUCCESS
            );
            // Allow A's reactor thread to enqueue m1 on `target`
            std::thread::sleep(Duration::from_millis(80));

            let proc_c = reg_wait_service(bootstrap_look_up, bootstrap_port, &svc_c);
            let mut mv = RegTestPortMsgSend {
                hdr: MachMsgHeader {
                    msgh_bits: MACH_MSGH_BITS_COMPLEX | MACH_MSG_TYPE_COPY_SEND,
                    msgh_size: core::mem::size_of::<RegTestPortMsgSend>() as u32,
                    msgh_remote_port: proc_c,
                    msgh_local_port: MACH_PORT_NULL,
                    msgh_voucher_port: 0,
                    msgh_id: 500,
                },
                body: RegTestMachMsgBody {
                    msgh_descriptor_count: 1,
                },
                desc: RegTestMachMsgPortDescriptor {
                    name: target,
                    pad1: 0,
                    pad2: 0,
                    disposition: darwin_libs::mach::MACH_MSG_TYPE_MOVE_RECEIVE as u8,
                    type_: MACH_MSG_PORT_DESCRIPTOR,
                },
                tag: 0x500,
            };
            assert_eq!(
                darwin_mach_msg(
                    (&raw mut mv) as *mut c_void,
                    MACH_SEND_MSG,
                    core::mem::size_of::<RegTestPortMsgSend>() as u32,
                    0,
                    MACH_PORT_NULL,
                    0,
                    MACH_PORT_NULL,
                ),
                MACH_MSG_SUCCESS
            );

            // Keep Proc A alive until Proc C confirms both pre-move and post-move messages arrived
            let mut fin = RegTestSimpleMsgRecv {
                hdr: MachMsgHeader::default(),
                val: 0,
                trailer: [0; 2],
            };
            assert_eq!(
                darwin_mach_msg(
                    (&raw mut fin) as *mut c_void,
                    MACH_RCV_MSG | MACH_RCV_TIMEOUT,
                    0,
                    core::mem::size_of::<RegTestSimpleMsgRecv>() as u32,
                    done,
                    5000,
                    MACH_PORT_NULL,
                ),
                MACH_MSG_SUCCESS
            );
        }
        "b" => {
            let target = reg_wait_service(bootstrap_look_up, bootstrap_port, &svc_target);
            let ready = reg_wait_service(bootstrap_look_up, bootstrap_port, &svc_ready);

            let mut cb1 = MACH_PORT_NULL;
            assert_eq!(
                darwin_mach_port_allocate(task, MACH_PORT_RIGHT_RECEIVE, &raw mut cb1),
                KERN_SUCCESS
            );

            // Queue m1 with MAKE_SEND_ONCE reply port before MOVE_RECEIVE
            let mut m1 = RegTestSimpleMsgSend {
                hdr: MachMsgHeader {
                    msgh_bits: (MACH_MSG_TYPE_MAKE_SEND_ONCE << 8) | MACH_MSG_TYPE_COPY_SEND,
                    msgh_size: core::mem::size_of::<RegTestSimpleMsgSend>() as u32,
                    msgh_remote_port: target,
                    msgh_local_port: cb1,
                    msgh_voucher_port: 0,
                    msgh_id: 701,
                },
                val: 0xB001,
            };
            assert_eq!(
                darwin_mach_msg(
                    (&raw mut m1) as *mut c_void,
                    MACH_SEND_MSG,
                    core::mem::size_of::<RegTestSimpleMsgSend>() as u32,
                    0,
                    MACH_PORT_NULL,
                    0,
                    MACH_PORT_NULL,
                ),
                MACH_MSG_SUCCESS
            );

            let mut sig = RegTestSimpleMsgSend {
                hdr: MachMsgHeader {
                    msgh_bits: MACH_MSG_TYPE_COPY_SEND,
                    msgh_size: core::mem::size_of::<RegTestSimpleMsgSend>() as u32,
                    msgh_remote_port: ready,
                    msgh_local_port: MACH_PORT_NULL,
                    msgh_voucher_port: 0,
                    msgh_id: 1,
                },
                val: 1,
            };
            assert_eq!(
                darwin_mach_msg(
                    (&raw mut sig) as *mut c_void,
                    MACH_SEND_MSG,
                    core::mem::size_of::<RegTestSimpleMsgSend>() as u32,
                    0,
                    MACH_PORT_NULL,
                    0,
                    MACH_PORT_NULL,
                ),
                MACH_MSG_SUCCESS
            );

            // Wait deterministically until C signals it received the moved receive right
            let _ = reg_wait_service(bootstrap_look_up, bootstrap_port, &svc_moved);

            // Send m2 using B's pre-existing remote send right after MOVE_RECEIVE
            let mut m2 = RegTestSimpleMsgSend {
                hdr: MachMsgHeader {
                    msgh_bits: MACH_MSG_TYPE_COPY_SEND,
                    msgh_size: core::mem::size_of::<RegTestSimpleMsgSend>() as u32,
                    msgh_remote_port: target,
                    msgh_local_port: MACH_PORT_NULL,
                    msgh_voucher_port: 0,
                    msgh_id: 702,
                },
                val: 0xB002,
            };
            assert_eq!(
                darwin_mach_msg(
                    (&raw mut m2) as *mut c_void,
                    MACH_SEND_MSG,
                    core::mem::size_of::<RegTestSimpleMsgSend>() as u32,
                    0,
                    MACH_PORT_NULL,
                    0,
                    MACH_PORT_NULL,
                ),
                MACH_MSG_SUCCESS
            );

            // Receive C's reply on cb1 (via the forwarded MAKE_SEND_ONCE reply port from m1)
            let mut rep = RegTestSimpleMsgRecv {
                hdr: MachMsgHeader::default(),
                val: 0,
                trailer: [0; 2],
            };
            assert_eq!(
                darwin_mach_msg(
                    (&raw mut rep) as *mut c_void,
                    MACH_RCV_MSG | MACH_RCV_TIMEOUT,
                    0,
                    core::mem::size_of::<RegTestSimpleMsgRecv>() as u32,
                    cb1,
                    4000,
                    MACH_PORT_NULL,
                ),
                MACH_MSG_SUCCESS,
                "B did not receive reply on cb1 from forwarded queued message m1"
            );
            assert_eq!(rep.val, 0xC0DE);
        }
        "c" => {
            let mut my_recv = MACH_PORT_NULL;
            assert_eq!(
                darwin_mach_port_allocate(task, MACH_PORT_RIGHT_RECEIVE, &raw mut my_recv),
                KERN_SUCCESS
            );
            assert_eq!(
                bootstrap_register(bootstrap_port, svc_c.as_ptr(), my_recv),
                BOOTSTRAP_SUCCESS
            );

            let mut mv = RegTestPortMsgRecv {
                hdr: MachMsgHeader::default(),
                body: RegTestMachMsgBody::default(),
                desc: RegTestMachMsgPortDescriptor {
                    name: 0,
                    pad1: 0,
                    pad2: 0,
                    disposition: 0,
                    type_: 0,
                },
                tag: 0,
                trailer: [0; 2],
            };
            assert_eq!(
                darwin_mach_msg(
                    (&raw mut mv) as *mut c_void,
                    MACH_RCV_MSG | MACH_RCV_TIMEOUT,
                    0,
                    core::mem::size_of::<RegTestPortMsgRecv>() as u32,
                    my_recv,
                    5000,
                    MACH_PORT_NULL,
                ),
                MACH_MSG_SUCCESS
            );
            let moved_target = mv.desc.name;
            assert_ne!(moved_target, MACH_PORT_NULL);

            // Receive queued m1 BEFORE signalling `svc_moved` so order m1 -> m2 is deterministic
            let mut r1 = RegTestSimpleMsgRecv {
                hdr: MachMsgHeader::default(),
                val: 0,
                trailer: [0; 2],
            };
            assert_eq!(
                darwin_mach_msg(
                    (&raw mut r1) as *mut c_void,
                    MACH_RCV_MSG | MACH_RCV_TIMEOUT,
                    0,
                    core::mem::size_of::<RegTestSimpleMsgRecv>() as u32,
                    moved_target,
                    4000,
                    MACH_PORT_NULL,
                ),
                MACH_MSG_SUCCESS,
                "C did not receive queued message m1 after MOVE_RECEIVE"
            );
            assert_eq!(r1.val, 0xB001);
            assert_ne!(r1.hdr.msgh_remote_port, MACH_PORT_NULL);

            let mut rep = RegTestSimpleMsgSend {
                hdr: MachMsgHeader {
                    msgh_bits: MACH_MSG_TYPE_MOVE_SEND_ONCE,
                    msgh_size: core::mem::size_of::<RegTestSimpleMsgSend>() as u32,
                    msgh_remote_port: r1.hdr.msgh_remote_port,
                    msgh_local_port: MACH_PORT_NULL,
                    msgh_voucher_port: 0,
                    msgh_id: 999,
                },
                val: 0xC0DE,
            };
            assert_eq!(
                darwin_mach_msg(
                    (&raw mut rep) as *mut c_void,
                    MACH_SEND_MSG,
                    core::mem::size_of::<RegTestSimpleMsgSend>() as u32,
                    0,
                    MACH_PORT_NULL,
                    0,
                    MACH_PORT_NULL,
                ),
                MACH_MSG_SUCCESS
            );

            // Notify B that MOVE_RECEIVE is complete so B sends m2 via its pre-existing send right
            let mut moved_sig = MACH_PORT_NULL;
            assert_eq!(
                darwin_mach_port_allocate(task, MACH_PORT_RIGHT_RECEIVE, &raw mut moved_sig),
                KERN_SUCCESS
            );
            assert_eq!(
                bootstrap_register(bootstrap_port, svc_moved.as_ptr(), moved_sig),
                BOOTSTRAP_SUCCESS
            );

            let mut r2 = RegTestSimpleMsgRecv {
                hdr: MachMsgHeader::default(),
                val: 0,
                trailer: [0; 2],
            };
            assert_eq!(
                darwin_mach_msg(
                    (&raw mut r2) as *mut c_void,
                    MACH_RCV_MSG | MACH_RCV_TIMEOUT,
                    0,
                    core::mem::size_of::<RegTestSimpleMsgRecv>() as u32,
                    moved_target,
                    4000,
                    MACH_PORT_NULL,
                ),
                MACH_MSG_SUCCESS,
                "C did not receive post-move message m2 from remote send holder"
            );
            assert_eq!(r2.val, 0xB002);

            let done = reg_wait_service(bootstrap_look_up, bootstrap_port, &svc_done);
            let mut fin = RegTestSimpleMsgSend {
                hdr: MachMsgHeader {
                    msgh_bits: MACH_MSG_TYPE_COPY_SEND,
                    msgh_size: core::mem::size_of::<RegTestSimpleMsgSend>() as u32,
                    msgh_remote_port: done,
                    msgh_local_port: MACH_PORT_NULL,
                    msgh_voucher_port: 0,
                    msgh_id: 2,
                },
                val: 1,
            };
            let _ = darwin_mach_msg(
                (&raw mut fin) as *mut c_void,
                MACH_SEND_MSG,
                core::mem::size_of::<RegTestSimpleMsgSend>() as u32,
                0,
                MACH_PORT_NULL,
                0,
                MACH_PORT_NULL,
            );
        }
        other => panic!("unexpected MACRUN_MOVE_RCV_ROLE={other}"),
    }
}

fn spawn_move_receive_3proc_test(test_name: &str, with_local_send: bool) {
    if let Ok(role) = std::env::var("MACRUN_MOVE_RCV_ROLE") {
        run_move_receive_3proc_role(test_name, with_local_send, &role);
        return;
    }

    let dir = std::env::temp_dir().join(format!(
        "mr_{}_{}",
        u8::from(with_local_send),
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let dir_str = dir.to_str().unwrap();

    let exe = std::env::current_exe().unwrap();
    let mut children = Vec::new();
    for role in ["a", "b", "c"] {
        let child = Command::new(&exe)
            .arg("--exact")
            .arg(test_name)
            .env("MACRUN_MOVE_RCV_ROLE", role)
            .env("MACRUN_MACH_DIR", dir_str)
            .spawn()
            .expect("spawn move_receive role child");
        children.push((role, child));
    }

    for (role, mut child) in children {
        let status = child.wait().expect("wait move_receive role child");
        assert!(
            status.success(),
            "{test_name} role={role} exited with {status}"
        );
    }

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn mach_move_receive_with_queued_reply_port_and_local_send() {
    spawn_move_receive_3proc_test("mach_move_receive_with_queued_reply_port_and_local_send", true);
}

#[test]
fn mach_move_receive_with_zero_local_send_preserves_remote_send_right() {
    spawn_move_receive_3proc_test(
        "mach_move_receive_with_zero_local_send_preserves_remote_send_right",
        false,
    );
}

#[test]
fn nsview_init_with_zero_rect_preserves_zero_frame() {
    let resolver = LibSystemResolver::new();
    let look_up_class: extern "C" fn(*const c_char) -> *const c_void =
        unsafe { core::mem::transmute(resolver.resolve(None, "_objc_lookUpClass").unwrap()) };
    let sel_reg: extern "C" fn(*const c_char) -> *const c_char =
        unsafe { core::mem::transmute(resolver.resolve(None, "_sel_registerName").unwrap()) };
    let objc_alloc: extern "C" fn(*mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(resolver.resolve(None, "_objc_alloc").unwrap()) };
    let objc_release: extern "C" fn(*mut c_void) =
        unsafe { core::mem::transmute(resolver.resolve(None, "_objc_release").unwrap()) };
    let msg_rect_arg: extern "C" fn(
        *mut c_void,
        *const c_char,
        darwin_gui::coregraphics::CGRect,
    ) -> *mut c_void =
        unsafe { core::mem::transmute(resolver.resolve(None, "_objc_msgSend").unwrap()) };
    let msg_stret: extern "C" fn(*mut darwin_gui::coregraphics::CGRect, *mut c_void, *const c_char) =
        unsafe { core::mem::transmute(resolver.resolve(None, "_objc_msgSend_stret").unwrap()) };

    let nsview_cls = look_up_class(c"NSView".as_ptr()) as *mut c_void;
    assert!(!nsview_cls.is_null());

    let zero_view = msg_rect_arg(
        objc_alloc(nsview_cls),
        sel_reg(c"initWithFrame:".as_ptr()),
        darwin_gui::coregraphics::CGRect::default(),
    );
    assert!(!zero_view.is_null());

    let mut frame = darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint { x: 99.0, y: 99.0 },
        size: darwin_gui::coregraphics::CGSize {
            width: 99.0,
            height: 99.0,
        },
    };
    msg_stret(&raw mut frame, zero_view, sel_reg(c"frame".as_ptr()));
    assert_eq!(frame.origin.x, 0.0);
    assert_eq!(frame.origin.y, 0.0);
    assert_eq!(frame.size.width, 0.0);
    assert_eq!(frame.size.height, 0.0);

    // Non-zero subview still preserves its explicit frame and (0,0)-based bounds
    let sized_view = msg_rect_arg(
        objc_alloc(nsview_cls),
        sel_reg(c"initWithFrame:".as_ptr()),
        darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 10.0, y: 20.0 },
            size: darwin_gui::coregraphics::CGSize {
                width: 300.0,
                height: 200.0,
            },
        },
    );
    assert!(!sized_view.is_null());
    let mut sized_frame = darwin_gui::coregraphics::CGRect::default();
    let mut sized_bounds = darwin_gui::coregraphics::CGRect::default();
    msg_stret(&raw mut sized_frame, sized_view, sel_reg(c"frame".as_ptr()));
    msg_stret(&raw mut sized_bounds, sized_view, sel_reg(c"bounds".as_ptr()));
    assert_eq!(sized_frame.origin.x, 10.0);
    assert_eq!(sized_frame.origin.y, 20.0);
    assert_eq!(sized_frame.size.width, 300.0);
    assert_eq!(sized_frame.size.height, 200.0);
    assert_eq!(sized_bounds.origin.x, 0.0);
    assert_eq!(sized_bounds.origin.y, 0.0);
    assert_eq!(sized_bounds.size.width, 300.0);
    assert_eq!(sized_bounds.size.height, 200.0);

    objc_release(sized_view);
    objc_release(zero_view);
}

#[repr(C)]
struct RegCfRunLoopSourceContext {
    version: isize,
    info: *mut c_void,
    retain: *const c_void,
    release: *const c_void,
    copy_description: *const c_void,
    equal: *const c_void,
    hash: *const c_void,
    schedule: *const c_void,
    cancel: *const c_void,
    perform: Option<extern "C" fn(*mut c_void)>,
}

#[repr(C)]
struct RegCfRunLoopObserverContext {
    version: isize,
    info: *mut c_void,
    retain: *const c_void,
    release: *const c_void,
    copy_description: *const c_void,
}

struct ObserverTrace {
    activities: Mutex<Vec<usize>>,
}

struct SourceTrace {
    label: &'static str,
    log: *const Mutex<Vec<&'static str>>,
}

extern "C" fn test_runloop_observer_callout(
    _observer: *mut c_void,
    activity: usize,
    info: *mut c_void,
) {
    let trace = unsafe { &*(info as *const ObserverTrace) };
    trace.activities.lock().unwrap().push(activity);
}

extern "C" fn test_runloop_source_perform(info: *mut c_void) {
    let st = unsafe { &*(info as *const SourceTrace) };
    unsafe { &*st.log }.lock().unwrap().push(st.label);
}

#[test]
fn cfrunloop_observer_lifecycle_and_source_order() {
    std::thread::spawn(|| {
        const K_ENTRY: usize = 1 << 0;
        const K_BEFORE_TIMERS: usize = 1 << 1;
        const K_BEFORE_SOURCES: usize = 1 << 2;
        const K_BEFORE_WAITING: usize = 1 << 5;
        const K_AFTER_WAITING: usize = 1 << 6;
        const K_EXIT: usize = 1 << 7;
        const ALL_ACTIVITIES: usize =
            K_ENTRY | K_BEFORE_TIMERS | K_BEFORE_SOURCES | K_BEFORE_WAITING | K_AFTER_WAITING | K_EXIT;

        let resolver = LibSystemResolver::new();
        let cf_get_current: extern "C" fn() -> *mut c_void = unsafe {
            core::mem::transmute(resolver.resolve(None, "_CFRunLoopGetCurrent").unwrap())
        };
        let cf_run_in_mode: extern "C" fn(*const c_void, f64, u8) -> c_int = unsafe {
            core::mem::transmute(resolver.resolve(None, "_CFRunLoopRunInMode").unwrap())
        };
        let cf_stop: extern "C" fn(*mut c_void) =
            unsafe { core::mem::transmute(resolver.resolve(None, "_CFRunLoopStop").unwrap()) };
        let obs_create: extern "C" fn(
            *const c_void,
            usize,
            u8,
            isize,
            extern "C" fn(*mut c_void, usize, *mut c_void),
            *const RegCfRunLoopObserverContext,
        ) -> *mut c_void = unsafe {
            core::mem::transmute(resolver.resolve(None, "_CFRunLoopObserverCreate").unwrap())
        };
        let add_obs: extern "C" fn(*mut c_void, *mut c_void, *const c_void) = unsafe {
            core::mem::transmute(resolver.resolve(None, "_CFRunLoopAddObserver").unwrap())
        };
        let remove_obs: extern "C" fn(*mut c_void, *mut c_void, *const c_void) = unsafe {
            core::mem::transmute(resolver.resolve(None, "_CFRunLoopRemoveObserver").unwrap())
        };
        let obs_invalidate: extern "C" fn(*mut c_void) = unsafe {
            core::mem::transmute(resolver.resolve(None, "_CFRunLoopObserverInvalidate").unwrap())
        };
        let obs_is_valid: extern "C" fn(*const c_void) -> u8 = unsafe {
            core::mem::transmute(resolver.resolve(None, "_CFRunLoopObserverIsValid").unwrap())
        };
        let src_create: extern "C" fn(
            *const c_void,
            isize,
            *const RegCfRunLoopSourceContext,
        ) -> *mut c_void = unsafe {
            core::mem::transmute(resolver.resolve(None, "_CFRunLoopSourceCreate").unwrap())
        };
        let add_src: extern "C" fn(*mut c_void, *mut c_void, *const c_void) = unsafe {
            core::mem::transmute(resolver.resolve(None, "_CFRunLoopAddSource").unwrap())
        };
        let remove_src: extern "C" fn(*mut c_void, *mut c_void, *const c_void) = unsafe {
            core::mem::transmute(resolver.resolve(None, "_CFRunLoopRemoveSource").unwrap())
        };
        let src_signal: extern "C" fn(*mut c_void) = unsafe {
            core::mem::transmute(resolver.resolve(None, "_CFRunLoopSourceSignal").unwrap())
        };
        let src_invalidate: extern "C" fn(*mut c_void) = unsafe {
            core::mem::transmute(resolver.resolve(None, "_CFRunLoopSourceInvalidate").unwrap())
        };
        let default_mode = unsafe {
            *(resolver
                .resolve(None, "_kCFRunLoopDefaultMode")
                .expect("_kCFRunLoopDefaultMode missing") as *const *const c_void)
        };

        let rl = cf_get_current();
        assert!(!rl.is_null());

        let obs_trace = Box::new(ObserverTrace {
            activities: Mutex::new(Vec::new()),
        });
        let obs_trace_ptr = Box::into_raw(obs_trace);
        let obs_ctx = RegCfRunLoopObserverContext {
            version: 0,
            info: obs_trace_ptr as *mut c_void,
            retain: core::ptr::null(),
            release: core::ptr::null(),
            copy_description: core::ptr::null(),
        };
        let observer = obs_create(
            core::ptr::null(),
            ALL_ACTIVITIES,
            1,
            0,
            test_runloop_observer_callout,
            &raw const obs_ctx,
        );
        assert!(!observer.is_null());
        assert_ne!(obs_is_valid(observer), 0);
        add_obs(rl, observer, default_mode);

        let src_log = Mutex::new(Vec::new());
        let trace_1 = SourceTrace {
            label: "order_1",
            log: &raw const src_log,
        };
        let trace_0 = SourceTrace {
            label: "order_0",
            log: &raw const src_log,
        };
        let ctx_1 = RegCfRunLoopSourceContext {
            version: 0,
            info: (&raw const trace_1) as *mut c_void,
            retain: core::ptr::null(),
            release: core::ptr::null(),
            copy_description: core::ptr::null(),
            equal: core::ptr::null(),
            hash: core::ptr::null(),
            schedule: core::ptr::null(),
            cancel: core::ptr::null(),
            perform: Some(test_runloop_source_perform),
        };
        let ctx_0 = RegCfRunLoopSourceContext {
            version: 0,
            info: (&raw const trace_0) as *mut c_void,
            retain: core::ptr::null(),
            release: core::ptr::null(),
            copy_description: core::ptr::null(),
            equal: core::ptr::null(),
            hash: core::ptr::null(),
            schedule: core::ptr::null(),
            cancel: core::ptr::null(),
            perform: Some(test_runloop_source_perform),
        };

        // Add order=1 BEFORE order=0 so ascending order sorting is verified
        let src_1 = src_create(core::ptr::null(), 1, &raw const ctx_1);
        let src_0 = src_create(core::ptr::null(), 0, &raw const ctx_0);
        assert!(!src_1.is_null() && !src_0.is_null());
        add_src(rl, src_1, default_mode);
        add_src(rl, src_0, default_mode);
        src_signal(src_1);
        src_signal(src_0);

        let rl_addr = rl as usize;
        let stop_thread = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(45));
            cf_stop(rl_addr as *mut c_void);
        });

        let res = cf_run_in_mode(default_mode, 0.5, 0);
        stop_thread.join().unwrap();
        assert_eq!(res, 2, "expected kCFRunLoopRunStopped (2), got {res}");

        let fired_sources = src_log.lock().unwrap().clone();
        assert_eq!(
            fired_sources,
            vec!["order_0", "order_1"],
            "sources must fire in ascending order (0 before 1)"
        );

        let acts = unsafe { &*obs_trace_ptr }.activities.lock().unwrap().clone();
        assert_eq!(acts.first().copied(), Some(K_ENTRY), "acts={acts:?}");
        assert_eq!(acts.last().copied(), Some(K_EXIT), "acts={acts:?}");
        for expected in [
            K_ENTRY,
            K_BEFORE_TIMERS,
            K_BEFORE_SOURCES,
            K_BEFORE_WAITING,
            K_AFTER_WAITING,
            K_EXIT,
        ] {
            assert!(
                acts.contains(&expected),
                "missing observer activity 0x{expected:x} in {acts:?}"
            );
        }
        let pos_bt = acts.iter().position(|&a| a == K_BEFORE_TIMERS).unwrap();
        let pos_bs = acts.iter().position(|&a| a == K_BEFORE_SOURCES).unwrap();
        let pos_bw = acts.iter().position(|&a| a == K_BEFORE_WAITING).unwrap();
        let pos_aw = acts.iter().position(|&a| a == K_AFTER_WAITING).unwrap();
        assert!(pos_bt < pos_bs && pos_bs < pos_bw && pos_bw < pos_aw, "acts={acts:?}");

        remove_src(rl, src_0, default_mode);
        remove_src(rl, src_1, default_mode);
        src_invalidate(src_0);
        src_invalidate(src_1);
        remove_obs(rl, observer, default_mode);
        obs_invalidate(observer);
        assert_eq!(obs_is_valid(observer), 0);
        unsafe { drop(Box::from_raw(obs_trace_ptr)) };
    })
    .join()
    .unwrap();
}

#[test]
fn direct_nsapp_run_pumps_runloop_until_stop() {
    if std::env::var("MACRUN_NSAPP_RUN_CHILD").as_deref() != Ok("1") {
        let exe = std::env::current_exe().unwrap();
        let status = Command::new(exe)
            .arg("--exact")
            .arg("direct_nsapp_run_pumps_runloop_until_stop")
            .env("MACRUN_NSAPP_RUN_CHILD", "1")
            .status()
            .expect("spawn child test");
        assert!(status.success(), "child test failed: {status}");
        return;
    }
    use core::ffi::c_char;
    let resolver = LibSystemResolver::new();
    let msg_send: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(resolver.resolve(None, "_objc_msgSend").unwrap()) };
    let sel_reg: extern "C" fn(*const c_char) -> *const c_char =
        unsafe { core::mem::transmute(resolver.resolve(None, "_sel_registerName").unwrap()) };
    let cls_get: extern "C" fn(*const c_char) -> *mut c_void =
        unsafe { core::mem::transmute(resolver.resolve(None, "_objc_getClass").unwrap()) };
    let rl_main: extern "C" fn() -> *mut c_void =
        unsafe { core::mem::transmute(resolver.resolve(None, "_CFRunLoopGetMain").unwrap()) };
    let src_create: extern "C" fn(*const c_void, isize, *const RegCfRunLoopSourceContext) -> *mut c_void =
        unsafe { core::mem::transmute(resolver.resolve(None, "_CFRunLoopSourceCreate").unwrap()) };
    let add_src: extern "C" fn(*mut c_void, *mut c_void, *const c_void) =
        unsafe { core::mem::transmute(resolver.resolve(None, "_CFRunLoopAddSource").unwrap()) };
    let remove_src: extern "C" fn(*mut c_void, *mut c_void, *const c_void) =
        unsafe { core::mem::transmute(resolver.resolve(None, "_CFRunLoopRemoveSource").unwrap()) };
    let src_signal: extern "C" fn(*mut c_void) =
        unsafe { core::mem::transmute(resolver.resolve(None, "_CFRunLoopSourceSignal").unwrap()) };
    let rl_wake: extern "C" fn(*mut c_void) =
        unsafe { core::mem::transmute(resolver.resolve(None, "_CFRunLoopWakeUp").unwrap()) };
    let src_invalidate: extern "C" fn(*mut c_void) =
        unsafe { core::mem::transmute(resolver.resolve(None, "_CFRunLoopSourceInvalidate").unwrap()) };
    let default_mode_ptr: *const *const c_void =
        resolver.resolve(None, "_kCFRunLoopDefaultMode").unwrap() as *const *const c_void;
    let default_mode = unsafe { *default_mode_ptr };

    struct StopCtx {
        app: usize,
        msg_send: usize,
        sel_stop: usize,
        fired: std::sync::atomic::AtomicBool,
    }
    extern "C" fn stop_cb(info: *mut c_void) {
        let ctx = unsafe { &*(info as *const StopCtx) };
        ctx.fired.store(true, Ordering::Release);
        let send: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(ctx.msg_send) };
        send(ctx.app as *mut c_void, ctx.sel_stop as *const c_char, core::ptr::null_mut());
    }

    let nsapp_cls = cls_get(c"NSApplication".as_ptr());
    let app = msg_send(nsapp_cls, sel_reg(c"sharedApplication".as_ptr()), core::ptr::null_mut());
    assert!(!app.is_null());

    let ctx = Box::into_raw(Box::new(StopCtx {
        app: app as usize,
        msg_send: msg_send as *const () as usize,
        sel_stop: sel_reg(c"stop:".as_ptr()) as usize,
        fired: std::sync::atomic::AtomicBool::new(false),
    }));
    let src_ctx = RegCfRunLoopSourceContext {
        version: 0,
        info: ctx as *mut c_void,
        retain: core::ptr::null(),
        release: core::ptr::null(),
        copy_description: core::ptr::null(),
        equal: core::ptr::null(),
        hash: core::ptr::null(),
        schedule: core::ptr::null(),
        cancel: core::ptr::null(),
        perform: Some(stop_cb),
    };
    let rl = rl_main();
    let src = src_create(core::ptr::null(), 0, &raw const src_ctx);
    add_src(rl, src, default_mode);

    let rl_addr = rl as usize;
    let src_addr = src as usize;
    let trigger = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(45));
        src_signal(src_addr as *mut c_void);
        rl_wake(rl_addr as *mut c_void);
    });

    let t0 = Instant::now();
    msg_send(app, sel_reg(c"run".as_ptr()), core::ptr::null_mut());
    let elapsed = t0.elapsed();
    trigger.join().unwrap();

    assert!(unsafe { &*ctx }.fired.load(Ordering::Acquire), "run() returned before source fired");
    assert!(elapsed >= Duration::from_millis(30), "run() returned too early: {elapsed:?}");

    remove_src(rl, src, default_mode);
    src_invalidate(src);
    unsafe { drop(Box::from_raw(ctx)) };
}
