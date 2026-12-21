use super::*;
use crate::sys::*;
use darwin_dyld::SymbolResolver;
use darwin_sys::vfs;
use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[test]
fn signal_abi_structs_do_not_overflow_darwin_stack_slots() {
    assert_eq!(core::mem::size_of::<DarwinSigaction>(), 16);

    // Verify sigprocmask writes only 4 bytes (not Linux's 128-byte sigset_t)
    let mut set_guard = [0xdead_beef_u32; 4];
    set_guard[1] = 0x1234_5678;
    assert_eq!(darwin_sigprocmask(1, core::ptr::null(), &raw mut set_guard[1]), 0);
    assert_eq!(set_guard, [0xdead_beef, 0, 0xdead_beef, 0xdead_beef]);

    // Verify sigaction writes only 16 bytes and protects SIGSEGV / SIGSYS / SIGBUS
    let mut sa_buf = [0x55aa_55aa_55aa_55aa_u64; 4];
    let oact = (&raw mut sa_buf[1]) as *mut DarwinSigaction;
    let act = DarwinSigaction {
        sa_handler: 0x1234,
        sa_mask: 0,
        sa_flags: 0,
    };
    assert_eq!(darwin_sigaction(11, &raw const act, oact), 0); // SIGSEGV
    assert_eq!(darwin_sigaction(12, &raw const act, oact), 0); // Darwin SIGSYS -> Linux 31
    assert_eq!(darwin_sigaction(10, &raw const act, oact), 0); // Darwin SIGBUS -> Linux 7
    assert_eq!(sa_buf[0], 0x55aa_55aa_55aa_55aa);
    assert_eq!(sa_buf[1], 0);
    assert_eq!(sa_buf[2], 0);
    assert_eq!(sa_buf[3], 0x55aa_55aa_55aa_55aa);
}

#[test]
fn darwin_pthread_once_and_64bit_key_create() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    static OUTER_COUNT: AtomicUsize = AtomicUsize::new(0);
    static INNER_COUNT: AtomicUsize = AtomicUsize::new(0);
    // Darwin PTHREAD_ONCE_INIT signature = 0x30B1BCBA
    static mut OUTER_ONCE: i64 = 0x30b1_bcba;
    static mut INNER_ONCE: i64 = 0x30b1_bcba;

    extern "C" fn inner_init() {
        INNER_COUNT.fetch_add(1, Ordering::SeqCst);
    }

    extern "C" fn outer_init() {
        OUTER_COUNT.fetch_add(1, Ordering::SeqCst);
        let rc = darwin_pthread_once(&raw mut INNER_ONCE, Some(inner_init));
        assert_eq!(rc, 0);
    }

    assert_eq!(darwin_pthread_once(&raw mut OUTER_ONCE, Some(outer_init)), 0);
    assert_eq!(darwin_pthread_once(&raw mut OUTER_ONCE, Some(outer_init)), 0);
    assert_eq!(OUTER_COUNT.load(Ordering::SeqCst), 1);
    assert_eq!(INNER_COUNT.load(Ordering::SeqCst), 1);

    let mut key: usize = 0xdead_beef_dead_beef;
    assert_eq!(darwin_pthread_key_create(&raw mut key, core::ptr::null()), 0);
    assert_eq!(key >> 32, 0);
    assert_eq!(darwin_pthread_setspecific(key, 0x1234usize as *const c_void), 0);
    assert_eq!(darwin_pthread_getspecific(key) as usize, 0x1234);
    assert_eq!(darwin_pthread_key_delete(key), 0);
}

#[test]
fn darwin_rune_locale_layout_and_maskrune() {
    assert_eq!(core::mem::offset_of!(DarwinRuneLocale, runetype), 0x3c);
    assert_eq!(core::mem::offset_of!(DarwinRuneLocale, maplower), 0x43c);
    assert_eq!(core::mem::offset_of!(DarwinRuneLocale, mapupper), 0x83c);
    assert_ne!(darwin_maskrune(b' ' as c_int, DARWIN_CTYPE_S as u64), 0);
    assert_ne!(darwin_maskrune(b'\n' as c_int, DARWIN_CTYPE_S as u64), 0);
    assert_eq!(darwin_maskrune(b'<' as c_int, DARWIN_CTYPE_S as u64), 0);
    assert_ne!(darwin_maskrune(b'7' as c_int, DARWIN_CTYPE_D as u64), 0);
    assert_ne!(darwin_maskrune(b'Z' as c_int, DARWIN_CTYPE_A as u64), 0);
    assert_eq!(darwin_tolower(b'Q' as c_int), b'q' as c_int);
    assert_eq!(darwin_toupper(b'q' as c_int), b'Q' as c_int);
    assert_eq!(darwin_maskrune(-1, DARWIN_CTYPE_S as u64), 0);
}

#[cfg(target_arch = "x86_64")]
#[test]
fn darwin_setjmp_longjmp_stays_within_darwin_jmpbuf() {
    // Darwin x86_64 jmp_buf is 148 bytes (37 ints); fill sentinel tail to verify no overflow.
    let mut env = [0xdead_beef_cafe_babe_u64; 25];
    let v = unsafe { darwin_setjmp(env.as_mut_ptr()) };
    if v == 0 {
        // Bytes beyond offset 64 (indices 8..25) must remain untouched.
        assert!(env[8..].iter().all(|&x| x == 0xdead_beef_cafe_babe));
        unsafe { darwin_longjmp(env.as_ptr(), 42) };
    }
    assert_eq!(v, 42);
}

#[test]
fn darwin_sincos_stret_and_mach_semaphore() {
    let sc = darwin_sincos_stret(0.5);
    assert!((sc.sinval - 0.5_f64.sin()).abs() < 1e-12);
    assert!((sc.cosval - 0.5_f64.cos()).abs() < 1e-12);

    let scf = darwin_sincosf_stret(0.5_f32);
    assert!((scf.sinval - 0.5_f32.sin()).abs() < 1e-6);
    assert!((scf.cosval - 0.5_f32.cos()).abs() < 1e-6);

    let mut sem: u32 = 0;
    assert_eq!(darwin_semaphore_create(0, &raw mut sem, 0, 0), 0);
    assert_ne!(sem, 0);
    // Immediate timeout (0s, 1ms) should return KERN_OPERATION_TIMED_OUT (49)
    let wait_1ms: u64 = 1_000_000u64 << 32;
    assert_eq!(darwin_semaphore_timedwait(sem, wait_1ms), 49);
    assert_eq!(darwin_semaphore_signal(sem), 0);
    assert_eq!(darwin_semaphore_wait(sem), 0);
    assert_eq!(darwin_semaphore_destroy(0, sem), 0);
}

#[test]
fn darwin_clonefile_and_fcopyfile_copy_files_with_darwin_semantics() {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::io::AsRawFd;

    let dir = std::env::temp_dir().join(format!("macrun_clonefile_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let src_p = dir.join("src.bin");
    let dst_p = dir.join("dst.bin");
    let copy_p = dir.join("fcopy.bin");
    let payload = b"hello macOS clonefile & fcopyfile\0\x01\x02";
    std::fs::write(&src_p, payload).unwrap();
    std::fs::set_permissions(&src_p, std::fs::Permissions::from_mode(0o750)).unwrap();

    let src_c = CString::new(src_p.to_string_lossy().as_bytes()).unwrap();
    let dst_c = CString::new(dst_p.to_string_lossy().as_bytes()).unwrap();

    assert_eq!(darwin_clonefile(src_c.as_ptr(), dst_c.as_ptr(), 0), 0);
    assert_eq!(std::fs::read(&dst_p).unwrap(), payload);
    assert_eq!(std::fs::metadata(&dst_p).unwrap().permissions().mode() & 0o777, 0o750);

    // Existing destination must fail with -1 and Darwin EEXIST (17)
    set_darwin_errno(0);
    assert_eq!(darwin_clonefile(src_c.as_ptr(), dst_c.as_ptr(), 0), -1);
    assert_eq!(DARWIN_ERRNO.with(|e| e.get()), 17);

    let f_in = std::fs::File::open(&src_p).unwrap();
    let f_out = std::fs::File::create(&copy_p).unwrap();
    let st = darwin_copyfile_state_alloc();
    assert!(!st.is_null());
    assert_eq!(darwin_fcopyfile(f_in.as_raw_fd(), f_out.as_raw_fd(), st, 1 << 3), 0);
    assert_eq!(darwin_copyfile_state_free(st), 0);
    drop(f_out);
    drop(f_in);
    assert_eq!(std::fs::read(&copy_p).unwrap(), payload);

    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn readonly_mount_blocks_writes_with_erofs_and_allows_reads() {
    use darwin_sys::mounts::{MacFilesystemSettings, MountEntry, UserDirsMode};

    let dir = std::env::temp_dir().join(format!("macrun_ro_mount_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let existing = dir.join("readonly.txt");
    std::fs::write(&existing, b"safe-read").unwrap();

    let mut cfg = MacFilesystemSettings {
        user_dirs: UserDirsMode::Isolated,
        host_home: None,
        user_dir_overrides: Vec::new(),
        mounts: Vec::new(),
    };
    cfg.upsert_mount(MountEntry {
        name: "ReadOnlyBox".to_string(),
        host_path: dir.to_string_lossy().into_owned(),
        read_only: true,
    })
    .unwrap();
    vfs::set_filesystem_settings(&cfg);

    let ro_virt = CString::new("/Volumes/ReadOnlyBox/readonly.txt").unwrap();
    let ro_new = CString::new("/Volumes/ReadOnlyBox/new.txt").unwrap();
    let ro_dir = CString::new("/Volumes/ReadOnlyBox/subdir").unwrap();

    // Reading succeeds
    let rfd = darwin_open(ro_virt.as_ptr(), 0, 0);
    assert!(rfd >= 0);
    unsafe { close(rfd) };
    let fp = darwin_fopen(ro_virt.as_ptr(), c"r".as_ptr());
    assert!(!fp.is_null());
    unsafe { fclose(fp) };

    // All mutating calls return -1/null with DARWIN_EROFS (30)
    set_darwin_errno(0);
    assert_eq!(darwin_open(ro_virt.as_ptr(), 1, 0), -1); // O_WRONLY
    assert_eq!(DARWIN_ERRNO.with(|e| e.get()), 30);

    set_darwin_errno(0);
    assert_eq!(darwin_open(ro_new.as_ptr(), 0x0201, 0o644), -1); // O_WRONLY | O_CREAT
    assert_eq!(DARWIN_ERRNO.with(|e| e.get()), 30);

    set_darwin_errno(0);
    assert!(darwin_fopen(ro_new.as_ptr(), c"w".as_ptr()).is_null());
    assert_eq!(DARWIN_ERRNO.with(|e| e.get()), 30);

    set_darwin_errno(0);
    assert_eq!(darwin_unlink(ro_virt.as_ptr()), -1);
    assert_eq!(DARWIN_ERRNO.with(|e| e.get()), 30);

    set_darwin_errno(0);
    assert_eq!(darwin_mkdir(ro_dir.as_ptr(), 0o755), -1);
    assert_eq!(DARWIN_ERRNO.with(|e| e.get()), 30);

    set_darwin_errno(0);
    assert_eq!(darwin_access(ro_virt.as_ptr(), 2), -1); // W_OK
    assert_eq!(DARWIN_ERRNO.with(|e| e.get()), 30);

    set_darwin_errno(0);
    assert_eq!(darwin_clonefile(ro_virt.as_ptr(), ro_new.as_ptr(), 0), -1);
    assert_eq!(DARWIN_ERRNO.with(|e| e.get()), 30);

    assert!(existing.exists());
    assert!(!dir.join("new.txt").exists());

    vfs::set_filesystem_settings(&MacFilesystemSettings::default());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn darwin_ioctl_translates_fionread_and_fionbio() {
    let mut fds = [-1i32; 2];
    assert_eq!(unsafe { pipe(fds.as_mut_ptr()) }, 0);
    let msg = b"hello";
    assert_eq!(
        unsafe { write(fds[1], msg.as_ptr() as *const c_void, msg.len()) },
        msg.len() as isize
    );

    let mut avail: c_int = 0;
    let rc = darwin_ioctl(
        fds[0],
        0x4004_667f, // Darwin FIONREAD
        (&raw mut avail) as usize,
    );
    assert_eq!(rc, 0);
    assert_eq!(avail, 5);

    // Drain pipe, enable non-blocking via Darwin FIONBIO, verify EAGAIN
    let mut sink = [0u8; 8];
    assert_eq!(
        unsafe { read(fds[0], sink.as_mut_ptr() as *mut c_void, sink.len()) },
        5
    );
    let mut one: c_int = 1;
    assert_eq!(
        darwin_ioctl(
            fds[0],
            0x8004_667e, // Darwin FIONBIO
            (&raw mut one) as usize,
        ),
        0
    );
    let r = unsafe { read(fds[0], sink.as_mut_ptr() as *mut c_void, sink.len()) };
    assert_eq!(r, -1);
    assert_eq!(unsafe { *__errno_location() }, 11); // Linux EAGAIN

    unsafe {
        close(fds[0]);
        close(fds[1]);
    }
}

#[test]
fn darwin_ioctl_translates_network_interface_queries() {
    unsafe extern "C" {
        fn socket(domain: c_int, ty: c_int, protocol: c_int) -> c_int;
    }
    let fd = unsafe { socket(2 /* AF_INET */, 2 /* SOCK_DGRAM */, 0) };
    assert!(fd >= 0);

    // Packed 12-byte Darwin struct ifconf (0xc00c_6924)
    #[repr(C, packed(4))]
    struct DarwinIfConfPacked {
        ifc_len: i32,
        ifc_buf: *mut u8,
    }
    let mut query = DarwinIfConfPacked {
        ifc_len: 0,
        ifc_buf: core::ptr::null_mut(),
    };
    assert_eq!(darwin_ioctl(fd, 0xc00c_6924, (&raw mut query) as usize), 0);
    let needed = unsafe { core::ptr::read_unaligned(&raw const query.ifc_len) };
    assert!(needed >= 32, "expected at least one interface, got needed={needed}");

    let mut buf = vec![0u8; 4096];
    let mut ifc = DarwinIfConfPacked {
        ifc_len: buf.len() as i32,
        ifc_buf: buf.as_mut_ptr(),
    };
    assert_eq!(darwin_ioctl(fd, 0xc00c_6924, (&raw mut ifc) as usize), 0);
    let written = unsafe { core::ptr::read_unaligned(&raw const ifc.ifc_len) } as usize;
    assert!(written >= 32 && written % 32 == 0);

    // First entry should have sa_len == 16 and AF_INET (2)
    assert_eq!(buf[16], 16);
    assert_eq!(buf[17], 2);

    // Verify SIOCGIFCONF maps Linux "lo" to Darwin "lo0"
    let found_lo0 = (0..written)
        .step_by(32)
        .any(|off| &buf[off..off + 4] == b"lo0\0");
    assert!(found_lo0, "expected SIOCGIFCONF to report loopback interface as lo0");

    // SIOCGIFFLAGS with "lo0" fallback -> "lo"
    let mut ifr = [0u8; 32];
    ifr[0..4].copy_from_slice(b"lo0\0");
    assert_eq!(darwin_ioctl(fd, 0xc020_6911, ifr.as_mut_ptr() as usize), 0);
    let flags = u16::from_ne_bytes([ifr[16], ifr[17]]);
    assert!(flags & 0x1 != 0, "expected IFF_UP on lo");
    assert!(flags & 0x8 != 0, "expected IFF_LOOPBACK on lo");

    // SIOCGIFADDR on "lo0" -> 127.0.0.1
    let mut addr_ifr = [0u8; 32];
    addr_ifr[0..4].copy_from_slice(b"lo0\0");
    assert_eq!(darwin_ioctl(fd, 0xc020_6921, addr_ifr.as_mut_ptr() as usize), 0);
    assert_eq!(addr_ifr[16], 16);
    assert_eq!(addr_ifr[17], 2);
    assert_eq!(&addr_ifr[20..24], &[127, 0, 0, 1]);

    unsafe {
        close(fd);
    }
}

#[test]
fn darwin_proc_pidpath_returns_exe_path_and_errors() {
    let prev_path = get_executable_path();
    let prev_header = MAIN_IMAGE_HEADER.load(Ordering::Relaxed);
    let sample = "/Applications/Test.app/Contents/MacOS/Test";
    set_process_metadata(sample, 0);

    let pid = unsafe { getpid() };
    let mut buf = [0u8; 256];
    let len = darwin_proc_pidpath(pid, buf.as_mut_ptr() as *mut c_void, buf.len() as u32);
    assert_eq!(len, sample.len() as c_int);
    assert_eq!(&buf[..sample.len()], sample.as_bytes());
    assert_eq!(buf[sample.len()], 0);

    set_darwin_errno(0);
    assert_eq!(darwin_proc_pidpath(pid, core::ptr::null_mut(), 256), 0);
    assert_eq!(
        DARWIN_ERRNO.with(|e| e.get()),
        darwin_abi::errno::DARWIN_EFAULT
    );

    set_darwin_errno(0);
    assert_eq!(
        darwin_proc_pidpath(pid, buf.as_mut_ptr() as *mut c_void, 0),
        0
    );
    assert_eq!(
        DARWIN_ERRNO.with(|e| e.get()),
        darwin_abi::errno::DARWIN_ENOMEM
    );

    set_darwin_errno(0);
    assert_eq!(
        darwin_proc_pidpath(pid, buf.as_mut_ptr() as *mut c_void, 4),
        0
    );
    assert_eq!(
        DARWIN_ERRNO.with(|e| e.get()),
        darwin_abi::errno::DARWIN_ENOMEM
    );

    set_darwin_errno(0);
    assert_eq!(
        darwin_proc_pidpath(0, buf.as_mut_ptr() as *mut c_void, buf.len() as u32),
        0
    );
    assert_eq!(
        DARWIN_ERRNO.with(|e| e.get()),
        darwin_abi::errno::DARWIN_ESRCH
    );

    set_darwin_errno(0);
    assert_eq!(
        darwin_proc_pidpath(-1, buf.as_mut_ptr() as *mut c_void, buf.len() as u32),
        0
    );
    assert_eq!(
        DARWIN_ERRNO.with(|e| e.get()),
        darwin_abi::errno::DARWIN_ESRCH
    );

    set_darwin_errno(0);
    assert_eq!(
        darwin_proc_pidpath(i32::MAX, buf.as_mut_ptr() as *mut c_void, buf.len() as u32),
        0
    );
    assert_eq!(
        DARWIN_ERRNO.with(|e| e.get()),
        darwin_abi::errno::DARWIN_ESRCH
    );

    assert!(LibSystemResolver::new().resolve(None, "_proc_pidpath").is_some());

    set_process_metadata(&prev_path, prev_header);
}

#[cfg(target_arch = "x86_64")]
#[test]
fn darwin_pthread_tsd_gs_sync_and_destructor() {
    use std::sync::atomic::AtomicU64;

    let mut key: usize = 0;
    assert_eq!(darwin_pthread_key_create(&raw mut key, core::ptr::null()), 0);
    assert!(
        (DARWIN_TSD_USER_BASE..512).contains(&key),
        "expected dynamic key in 256..512, got {key}"
    );

    let sentinel: usize = 0x1122_3344_5566_7788;
    assert_eq!(
        darwin_pthread_setspecific(key, sentinel as *const c_void),
        0
    );
    assert_eq!(darwin_pthread_getspecific(key) as usize, sentinel);

    let gs_slot: u64;
    let gs_self: u64;
    unsafe {
        core::arch::asm!(
            "mov {slot}, gs:[{k}*8]",
            "mov {self_slot}, gs:[0]",
            slot = out(reg) gs_slot,
            self_slot = out(reg) gs_self,
            k = in(reg) key,
        );
    }
    assert_eq!(gs_slot as usize, sentinel);
    assert_eq!(gs_self, unsafe { pthread_self() } as u64);
    assert_eq!(darwin_pthread_key_delete(key), 0);

    struct DtorCheck {
        key: usize,
        called: AtomicBool,
        received: AtomicUsize,
        gs_during_dtor: AtomicU64,
    }

    extern "C" fn tsd_dtor(raw: *mut c_void) {
        let chk = unsafe { Arc::from_raw(raw as *const DtorCheck) };
        chk.received.store(raw as usize, Ordering::SeqCst);
        let slot_now: u64;
        unsafe {
            core::arch::asm!(
                "mov {slot}, gs:[{k}*8]",
                slot = out(reg) slot_now,
                k = in(reg) chk.key,
            );
        }
        chk.gs_during_dtor.store(slot_now, Ordering::SeqCst);
        chk.called.store(true, Ordering::SeqCst);
    }

    let mut dtor_key: usize = 0;
    assert_eq!(
        darwin_pthread_key_create(&raw mut dtor_key, tsd_dtor as *const c_void),
        0
    );
    let check = Arc::new(DtorCheck {
        key: dtor_key,
        called: AtomicBool::new(false),
        received: AtomicUsize::new(0),
        gs_during_dtor: AtomicU64::new(u64::MAX),
    });
    let raw_ptr = Arc::into_raw(Arc::clone(&check)) as usize;

    let handle = std::thread::spawn(move || {
        assert_eq!(
            darwin_pthread_setspecific(dtor_key, raw_ptr as *const c_void),
            0
        );
        assert_eq!(darwin_pthread_getspecific(dtor_key) as usize, raw_ptr);
    });
    handle.join().unwrap();

    assert!(check.called.load(Ordering::SeqCst));
    assert_eq!(check.received.load(Ordering::SeqCst), raw_ptr);
    assert_eq!(check.gs_during_dtor.load(Ordering::SeqCst), 0);
    assert_eq!(darwin_pthread_key_delete(dtor_key), 0);
}

#[test]
fn darwin_qos_stack_malloc_zone_and_sha256() {
    assert_eq!(darwin_pthread_set_qos_class_self_np(0x21, -2), 0);
    let mut qos: c_uint = 0;
    let mut relprio: c_int = 0;
    assert_eq!(
        darwin_pthread_get_qos_class_np(0, &raw mut qos, &raw mut relprio),
        0
    );
    assert_eq!(qos, 0x21);
    assert_eq!(relprio, -2);

    let self_tid = unsafe { pthread_self() };
    let stack_top = darwin_pthread_get_stackaddr_np(self_tid);
    let stack_sz = darwin_pthread_get_stacksize_np(self_tid);
    assert!(!stack_top.is_null());
    assert!(stack_sz >= 64 * 1024);

    let zone = darwin_malloc_default_zone();
    assert!(!zone.is_null());
    let ptr = darwin_malloc_zone_malloc(zone, 128);
    assert!(!ptr.is_null());
    assert!(darwin_malloc_size(ptr) >= 128);
    darwin_malloc_zone_free(zone, ptr);

    let mut digest = [0u8; 32];
    let ret = darwin_cc_sha256(b"abc".as_ptr(), 3, digest.as_mut_ptr());
    assert_eq!(ret, digest.as_mut_ptr());
    let expected: [u8; 32] = [
        0xba, 0x78, 0x16, 0xbf, 0x8f, 0x01, 0xcf, 0xea, 0x41, 0x41, 0x40, 0xde, 0x5d, 0xae,
        0x22, 0x23, 0xb0, 0x03, 0x61, 0xa3, 0x96, 0x17, 0x7a, 0x9c, 0xb4, 0x10, 0xff, 0x61,
        0xf2, 0x00, 0x15, 0xad,
    ];
    assert_eq!(digest, expected);

    let resolver = LibSystemResolver::new();
    assert!(
        resolver
            .resolve(
                Some("/System/Library/Frameworks/CoreServices.framework/Versions/A/CoreServices"),
                "_exp2"
            )
            .is_some()
    );
    assert!(
        resolver
            .resolve(
                Some("/System/Library/Frameworks/CoreServices.framework/Versions/A/CoreServices"),
                "_log2"
            )
            .is_some()
    );

    let sb_params = darwin_sandbox_create_params();
    assert!(!sb_params.is_null());
    let mut sb_err: *mut c_char = 1usize as *mut c_char;
    let sb_prof = darwin_sandbox_compile_string(c"(version 1)".as_ptr(), sb_params, &raw mut sb_err);
    assert!(sb_err.is_null());
    assert!(!sb_prof.is_null());
    unsafe {
        let prof = &*(sb_prof as *const DarwinSandboxProfile);
        assert!(!prof.data.is_null());
        assert_eq!(prof.size, 14);
    }
    assert_eq!(darwin_sandbox_apply(sb_prof), 0);
    darwin_sandbox_free_profile(sb_prof);
    darwin_sandbox_free_params(sb_params);
}

#[test]
fn darwin_posix_spawn_structs_fit_8_bytes_and_spawn_child() {
    #[link(name = "c")]
    unsafe extern "C" {
        fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
    }

    // Surround 8-byte Darwin posix_spawnattr_t and posix_spawn_file_actions_t slots
    // with stack sentinels to guarantee zero stack overflow.
    let mut attr_slots = [0xdead_beef_cafe_babe_u64; 3];
    let mut fa_slots = [0xdead_beef_cafe_babe_u64; 3];
    let attr_ptr = (&raw mut attr_slots[1]) as *mut *mut c_void;
    let fa_ptr = (&raw mut fa_slots[1]) as *mut *mut c_void;

    assert_eq!(darwin_posix_spawnattr_init(attr_ptr), 0);
    assert_eq!(attr_slots[0], 0xdead_beef_cafe_babe);
    assert_eq!(attr_slots[2], 0xdead_beef_cafe_babe);
    assert_eq!(darwin_posix_spawnattr_setflags(attr_ptr, 0x0040), 0);
    let mut got_flags: i16 = 0;
    assert_eq!(darwin_posix_spawnattr_getflags(attr_ptr, &raw mut got_flags), 0);
    assert_eq!(got_flags, 0x0040);

    assert_eq!(darwin_posix_spawn_file_actions_init(fa_ptr), 0);
    assert_eq!(fa_slots[0], 0xdead_beef_cafe_babe);
    assert_eq!(fa_slots[2], 0xdead_beef_cafe_babe);
    assert_eq!(darwin_posix_spawn_file_actions_adddup2(fa_ptr, 1, 1), 0);
    assert_eq!(
        darwin_posix_spawn_file_actions_addopen(fa_ptr, 2, c"/dev/null".as_ptr(), 2, 0),
        0
    );

    let mut pid: c_int = 0;
    let argv = [c"/bin/true".as_ptr(), core::ptr::null()];
    let envp = [core::ptr::null()];
    let rc = darwin_posix_spawn(
        &raw mut pid,
        c"/bin/true".as_ptr(),
        fa_ptr,
        attr_ptr,
        argv.as_ptr(),
        envp.as_ptr(),
    );
    assert_eq!(rc, 0);
    assert!(pid > 0);

    let mut status: c_int = -1;
    assert_eq!(unsafe { waitpid(pid, &raw mut status, 0) }, pid);
    assert_eq!(status, 0);

    assert_eq!(darwin_posix_spawn_file_actions_destroy(fa_ptr), 0);
    assert_eq!(darwin_posix_spawnattr_destroy(attr_ptr), 0);
    assert_eq!(attr_slots, [0xdead_beef_cafe_babe, 0, 0xdead_beef_cafe_babe]);
    assert_eq!(fa_slots, [0xdead_beef_cafe_babe, 0, 0xdead_beef_cafe_babe]);
}

#[test]
fn darwin_rewinddir_gss_and_atem_symbols_resolve() {
    let dir = darwin_opendir(c"/tmp".as_ptr());
    assert!(!dir.is_null());
    let first = darwin_readdir(dir);
    assert!(!first.is_null());
    darwin_rewinddir(dir);
    let after_rewind = darwin_readdir(dir);
    assert!(!after_rewind.is_null());
    assert_eq!(darwin_closedir(dir), 0);

    let mut minor = 1u32;
    let mut msg_ctx = 1u32;
    let mut buf = net::GssBufferDesc {
        length: 0,
        value: core::ptr::null_mut(),
    };
    assert_eq!(
        net::darwin_gss_display_status(
            &raw mut minor,
            0,
            1,
            core::ptr::null(),
            &raw mut msg_ctx,
            &raw mut buf,
        ),
        net::GSS_S_COMPLETE
    );
    assert_eq!(minor, 0);
    assert_eq!(msg_ctx, 0);
    assert!(buf.length > 0 && !buf.value.is_null());
    assert_eq!(
        net::darwin_gss_release_buffer(&raw mut minor, &raw mut buf),
        net::GSS_S_COMPLETE
    );
    assert_eq!(buf.length, 0);
    assert!(buf.value.is_null());

    let resolver = LibSystemResolver::new();
    for sym in [
        "_rewinddir$INODE64",
        "_rewinddir",
        "__res",
        "_NSFontWeightRegular",
        "_NSAppearanceNameAqua",
        "_OBJC_CLASS_$_NSData",
        "_OBJC_CLASS_$_MTLCaptureManager",
        "_IOPMAssertionDeclareUserActivity",
        "_MIDIPacketListInit",
        "_kMIDIPropertyName",
        "_gss_init_sec_context",
        "___gss_c_nt_hostbased_service_oid_desc",
    ] {
        let addr = resolver.resolve(None, sym).unwrap_or_else(|| panic!("missing {sym}"));
        assert_ne!(addr, 0);
    }

    let oid_ptr = resolver
        .resolve(None, "___gss_c_nt_hostbased_service_oid_desc")
        .unwrap() as *const net::GssOidDesc;
    unsafe {
        assert_eq!((*oid_ptr).length, 10);
        assert!(!(*oid_ptr).elements.is_null());
    }
}

#[test]
fn darwin_atomic_uuid_fgetln_and_getsectiondata() {
    let src: u64 = 0x1122_3344_5566_7788;
    let mut dst: u64 = 0;
    darwin_atomic_load(8, (&raw const src) as *const u8, (&raw mut dst) as *mut u8, 5);
    assert_eq!(dst, src);
    let new_val: u64 = 0x8877_6655_4433_2211;
    darwin_atomic_store(8, (&raw mut dst) as *mut u8, (&raw const new_val) as *const u8, 5);
    assert_eq!(dst, new_val);

    let mut u = [0u8; 16];
    darwin_uuid_generate(u.as_mut_ptr());
    assert_eq!(u[6] & 0xf0, 0x40);
    assert_eq!(u[8] & 0xc0, 0x80);

    assert_eq!(darwin_fsctl(core::ptr::null(), 0, core::ptr::null_mut(), 0), -1);
    assert_ne!(unsafe { CStr::from_ptr(darwin_devname(0, 0)) }.to_bytes().len(), 0);

    // fgetln over a real temp file
    let tmp_path = format!("/tmp/macrun_fgetln_test_{}.txt", std::process::id());
    std::fs::write(&tmp_path, b"alpha\nbeta").unwrap();
    let c_path = CString::new(tmp_path.as_str()).unwrap();
    let fp = darwin_fopen(c_path.as_ptr(), c"r".as_ptr());
    assert!(!fp.is_null());
    let mut line_len = 0usize;
    let l1 = darwin_fgetln(fp, &raw mut line_len);
    assert!(!l1.is_null());
    assert_eq!(unsafe { core::slice::from_raw_parts(l1 as *const u8, line_len) }, b"alpha\n");
    let l2 = darwin_fgetln(fp, &raw mut line_len);
    assert!(!l2.is_null());
    assert_eq!(unsafe { core::slice::from_raw_parts(l2 as *const u8, line_len) }, b"beta");
    assert!(darwin_fgetln(fp, &raw mut line_len).is_null());
    assert_eq!(line_len, 0);
    unsafe { fclose(fp) };
    let _ = std::fs::remove_file(&tmp_path);

    // Mach-O 64 section lookup & slide resolution
    #[repr(C)]
    struct SyntheticMachO {
        hdr: MachHeader64,
        seg: MachSegmentCommand64,
        sect: MachSection64,
        payload: [u8; 4],
    }
    let mut img = SyntheticMachO {
        hdr: MachHeader64 {
            magic: 0xfeed_facf,
            cputype: 0x0100_0007,
            cpusubtype: 3,
            filetype: 6,
            ncmds: 1,
            sizeofcmds: (core::mem::size_of::<MachSegmentCommand64>()
                + core::mem::size_of::<MachSection64>()) as u32,
            flags: 0,
            reserved: 0,
        },
        seg: MachSegmentCommand64 {
            cmd: 0x19,
            cmdsize: (core::mem::size_of::<MachSegmentCommand64>()
                + core::mem::size_of::<MachSection64>()) as u32,
            segname: *b"__TEXT\0\0\0\0\0\0\0\0\0\0",
            vmaddr: 0x1000,
            vmsize: 0x1000,
            fileoff: 0,
            filesize: core::mem::size_of::<SyntheticMachO>() as u64,
            maxprot: 5,
            initprot: 5,
            nsects: 1,
            flags: 0,
        },
        sect: MachSection64 {
            sectname: *b"__custom\0\0\0\0\0\0\0\0",
            segname: *b"__TEXT\0\0\0\0\0\0\0\0\0\0",
            addr: 0x1000 + core::mem::offset_of!(SyntheticMachO, payload) as u64,
            size: 4,
            offset: core::mem::offset_of!(SyntheticMachO, payload) as u32,
            align: 0,
            reloff: 0,
            nreloc: 0,
            flags: 0,
            reserved1: 0,
            reserved2: 0,
            reserved3: 0,
        },
        payload: [0xde, 0xad, 0xbe, 0xef],
    };
    let sref = darwin_getsectbynamefromheader_64(
        &raw const img.hdr,
        c"__TEXT".as_ptr(),
        c"__custom".as_ptr(),
    );
    assert_eq!(sref as usize, (&raw const img.sect) as usize);
    let mut sec_sz = 0usize;
    let data = darwin_getsectiondata(
        &raw const img.hdr,
        c"__TEXT".as_ptr(),
        c"__custom".as_ptr(),
        &raw mut sec_sz,
    );
    assert_eq!(sec_sz, 4);
    assert_eq!(unsafe { core::slice::from_raw_parts(data, 4) }, &[0xde, 0xad, 0xbe, 0xef]);
    let _ = &mut img;
}

#[test]
fn iokit_service_matching_returns_provider_class_dict() {
    let resolver = LibSystemResolver::new();
    let addr = resolver
        .resolve(None, "_IOServiceMatching")
        .expect("_IOServiceMatching must be registered");
    let f: extern "C" fn(*const std::ffi::c_char) -> *mut c_void =
        unsafe { core::mem::transmute(addr) };
    let dict = f(c"IOUSBDevice".as_ptr());
    assert!(!dict.is_null(), "IOServiceMatching must return non-null CFDictionary");
    let key = crate::cf::create_cf_string_from_str("IOProviderClass");
    let val = crate::cf::cf_dictionary_get_value(dict, key);
    assert!(!val.is_null(), "IOServiceMatching dict must contain IOProviderClass");
    assert_eq!(crate::cf::read_cf_string(val).as_deref(), Some("IOUSBDevice"));
    assert!(f(core::ptr::null()).is_null(), "NULL name must return NULL");
}

#[test]
fn virtual_usr_bin_open_stat_and_access() {
    let mut st = darwin_abi::stat::DarwinStat64::default();
    assert_eq!(darwin_stat64(c"/usr/bin/open".as_ptr(), &raw mut st), 0);
    assert_eq!(st.st_mode, 0o100755);
    assert_eq!(st.st_nlink, 1);

    let mut lst = darwin_abi::stat::DarwinStat64::default();
    assert_eq!(darwin_lstat64(c"/usr/bin/open".as_ptr(), &raw mut lst), 0);
    assert_eq!(lst.st_mode, 0o100755);

    assert_eq!(darwin_access(c"/usr/bin/open".as_ptr(), 0 /* F_OK */), 0);
    assert_eq!(darwin_access(c"/usr/bin/open".as_ptr(), 4 /* R_OK */), 0);
    assert_eq!(darwin_access(c"/usr/bin/open".as_ptr(), 1 /* X_OK */), 0);
    assert_eq!(darwin_access(c"/usr/bin/open".as_ptr(), 2 /* W_OK */), -1);
}

#[test]
fn macos_open_arg_parsing_and_app_resolution() {
    let plain = parse_macos_open_args(&["/Applications/Foo.app".to_string()]);
    assert_eq!(plain.app, None);
    assert_eq!(plain.targets, vec!["/Applications/Foo.app"]);
    assert!(plain.forwarded_args.is_empty());

    let with_a = parse_macos_open_args(&[
        "-a".to_string(),
        "MyApp".to_string(),
        "--args".to_string(),
        "--foo".to_string(),
        "bar".to_string(),
    ]);
    assert_eq!(with_a.app.as_deref(), Some("MyApp"));
    assert!(with_a.targets.is_empty());
    assert_eq!(with_a.forwarded_args, vec!["--foo", "bar"]);

    let with_flags = parse_macos_open_args(&[
        "-n".to_string(),
        "-g".to_string(),
        "/path/to/App.app".to_string(),
    ]);
    assert_eq!(with_flags.targets, vec!["/path/to/App.app"]);

    let url_cmd = parse_macos_open_args(&["https://example.com".to_string()]);
    assert_eq!(url_cmd.targets, vec!["https://example.com"]);

    let resolved_url = resolve_macos_open_exec(
        &["https://example.com".to_string()],
        "/usr/local/bin/macrun",
        Some("/tmp/pfx"),
    )
    .expect("URL should resolve to xdg-open");
    assert_eq!(resolved_url.0, "xdg-open");
    assert_eq!(resolved_url.1, vec!["xdg-open", "https://example.com"]);
    assert!(resolved_url.2);

    // Build a temporary fake .app bundle and resolve a path containing `..`
    let base = std::env::temp_dir().join(format!("macrun_open_test_{}", std::process::id()));
    let app_macos = base.join("TestApp.app/Contents/MacOS");
    let other_macos = base.join("Other.app/Contents/MacOS");
    std::fs::create_dir_all(&app_macos).unwrap();
    std::fs::create_dir_all(&other_macos).unwrap();
    let rel_target = format!("{}/../../../TestApp.app", other_macos.display());
    let canonical_app = std::fs::canonicalize(base.join("TestApp.app"))
        .unwrap()
        .to_string_lossy()
        .into_owned();

    let resolved_app = resolve_macos_open_exec(
        &[rel_target],
        "/usr/local/bin/macrun",
        Some("/tmp/pfx"),
    )
    .expect(".app path should resolve to macrun run");
    assert_eq!(resolved_app.0, "/usr/local/bin/macrun");
    assert_eq!(
        resolved_app.1,
        vec![
            "/usr/local/bin/macrun",
            "run",
            "--prefix",
            "/tmp/pfx",
            "--",
            canonical_app.as_str(),
        ]
    );
    assert!(!resolved_app.2);

    let _ = std::fs::remove_dir_all(&base);
}
