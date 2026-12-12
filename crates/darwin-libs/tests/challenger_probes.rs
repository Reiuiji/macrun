use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::net::UdpSocket;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier, Mutex};
use std::time::{Duration, Instant};

use darwin_gui::coregraphics::CGRect;
use darwin_libs::cf::{
    CfRunLoopObserverContext, CfSocketContext, cf_release, cf_run_loop_add_observer,
    cf_run_loop_add_source, cf_run_loop_create_obj, cf_run_loop_get_current, cf_run_loop_get_main,
    cf_run_loop_observer_create, cf_run_loop_observer_invalidate, cf_run_loop_remove_observer,
    cf_run_loop_remove_source, cf_run_loop_run_in_mode_abi, cf_run_loop_source_invalidate,
    cf_run_loop_wake_up, cf_socket_create_run_loop_source, cf_socket_create_with_native,
    cf_socket_enable_callbacks, cf_socket_get_socket_flags, cf_socket_invalidate,
    cf_socket_set_socket_flags, pump_runloop_for, set_main_thread,
};
use darwin_libs::mdns::{
    dns_service_browse, dns_service_construct_full_name, dns_service_process_result,
    dns_service_query_record, dns_service_ref_deallocate, dns_service_ref_sockfd,
    dns_service_resolve,
};
use darwin_libs::net::{
    DarwinIfAddrs, DarwinSockaddrDl, darwin_freeifaddrs, darwin_gethostbyname, darwin_getifaddrs,
    darwin_if_indextoname, darwin_if_nametoindex, darwin_inet_addr,
};
use darwin_libs::objc::{objc_look_up_class, objc_msg_send_builtin, sel_register_name};

static MAIN_RL_LOCK: Mutex<()> = Mutex::new(());

unsafe extern "C" {
    fn socketpair(domain: c_int, ty: c_int, protocol: c_int, sv: *mut c_int) -> c_int;
    fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
    fn close(fd: c_int) -> c_int;
    #[link_name = "getifaddrs"]
    fn host_getifaddrs(ifap: *mut *mut LinuxIfAddrs) -> c_int;
    #[link_name = "freeifaddrs"]
    fn host_freeifaddrs(ifa: *mut LinuxIfAddrs);
}

#[repr(C)]
struct LinuxIfAddrs {
    ifa_next: *mut LinuxIfAddrs,
    ifa_name: *mut c_char,
    ifa_flags: u32,
    _pad0: u32,
    ifa_addr: *mut u8,
    ifa_netmask: *mut u8,
    ifa_ifu: *mut u8,
    ifa_data: *mut c_void,
}

#[test]
fn probe_m1_multi_socket_batch_invalidation_and_release() {
    struct Shared {
        rl: usize,
        sock_b: usize,
        src_b: usize,
        non_ready_fd: c_int,
        hits_a: AtomicUsize,
        hits_b: AtomicUsize,
        hits_c: AtomicUsize,
        sock_c: AtomicUsize,
    }

    extern "C" fn on_c(
        _s: *mut c_void,
        _cb_type: usize,
        _addr: *const c_void,
        _data: *const c_void,
        info: *mut c_void,
    ) {
        let st = unsafe { &*(info as *const Shared) };
        st.hits_c.fetch_add(1, Ordering::AcqRel);
    }

    extern "C" fn on_b(
        _s: *mut c_void,
        _cb_type: usize,
        _addr: *const c_void,
        _data: *const c_void,
        info: *mut c_void,
    ) {
        let st = unsafe { &*(info as *const Shared) };
        st.hits_b.fetch_add(1, Ordering::AcqRel);
    }

    extern "C" fn on_a(
        _s: *mut c_void,
        _cb_type: usize,
        _addr: *const c_void,
        _data: *const c_void,
        info: *mut c_void,
    ) {
        let st = unsafe { &*(info as *const Shared) };
        st.hits_a.fetch_add(1, Ordering::AcqRel);

        // Invalidate and release sock_b while sock_b is pending in the SAME poll() batch!
        cf_run_loop_remove_source(st.rl as *mut c_void, st.src_b as *mut c_void, core::ptr::null());
        cf_run_loop_source_invalidate(st.src_b as *mut c_void);
        cf_release(st.src_b as *mut c_void);
        cf_socket_invalidate(st.sock_b as *mut c_void);
        cf_release(st.sock_b as *mut c_void);

        // Immediately allocate a new CFSocket wrapping a NON-READY fd in the same size class.
        let ctx_c = CfSocketContext {
            version: 0,
            info,
            retain: core::ptr::null(),
            release: core::ptr::null(),
            copy_description: core::ptr::null(),
        };
        let sc = cf_socket_create_with_native(
            core::ptr::null(),
            st.non_ready_fd,
            1,
            on_c as *const c_void,
            &raw const ctx_c,
        );
        st.sock_c.store(sc as usize, Ordering::Release);
    }

    let mut fds_a = [-1i32; 2];
    let mut fds_b = [-1i32; 2];
    let mut fds_c = [-1i32; 2];
    assert_eq!(unsafe { socketpair(1, 1, 0, fds_a.as_mut_ptr()) }, 0);
    assert_eq!(unsafe { socketpair(1, 1, 0, fds_b.as_mut_ptr()) }, 0);
    assert_eq!(unsafe { socketpair(1, 1, 0, fds_c.as_mut_ptr()) }, 0);

    // Make A and B readable; leave C unreadable!
    let byte = 0x2Au8;
    assert_eq!(unsafe { write(fds_a[1], (&raw const byte) as *const c_void, 1) }, 1);
    assert_eq!(unsafe { write(fds_b[1], (&raw const byte) as *const c_void, 1) }, 1);

    let rl = cf_run_loop_create_obj();
    let st = Box::into_raw(Box::new(Shared {
        rl: rl as usize,
        sock_b: 0,
        src_b: 0,
        non_ready_fd: fds_c[0],
        hits_a: AtomicUsize::new(0),
        hits_b: AtomicUsize::new(0),
        hits_c: AtomicUsize::new(0),
        sock_c: AtomicUsize::new(0),
    }));

    let ctx = CfSocketContext {
        version: 0,
        info: st as *mut c_void,
        retain: core::ptr::null(),
        release: core::ptr::null(),
        copy_description: core::ptr::null(),
    };
    let sock_a = cf_socket_create_with_native(
        core::ptr::null(),
        fds_a[0],
        1,
        on_a as *const c_void,
        &raw const ctx,
    );
    let sock_b = cf_socket_create_with_native(
        core::ptr::null(),
        fds_b[0],
        1,
        on_b as *const c_void,
        &raw const ctx,
    );
    let src_a = cf_socket_create_run_loop_source(core::ptr::null(), sock_a, 0);
    let src_b = cf_socket_create_run_loop_source(core::ptr::null(), sock_b, 0);
    unsafe {
        (*st).sock_b = sock_b as usize;
        (*st).src_b = src_b as usize;
    }
    cf_run_loop_add_source(rl, src_a, core::ptr::null());
    cf_run_loop_add_source(rl, src_b, core::ptr::null());

    let _fired = pump_runloop_for(rl as usize);

    let (ha, hb, hc, sc) = unsafe {
        (
            (*st).hits_a.load(Ordering::Acquire),
            (*st).hits_b.load(Ordering::Acquire),
            (*st).hits_c.load(Ordering::Acquire),
            (*st).sock_c.load(Ordering::Acquire),
        )
    };

    if sc != 0 {
        cf_socket_invalidate(sc as *mut c_void);
        cf_release(sc as *mut c_void);
    }
    cf_run_loop_remove_source(rl, src_a, core::ptr::null());
    cf_run_loop_source_invalidate(src_a);
    cf_release(src_a);
    cf_socket_invalidate(sock_a);
    cf_release(sock_a);
    cf_release(rl);
    unsafe {
        for fd in [fds_a[0], fds_a[1], fds_b[0], fds_b[1], fds_c[0], fds_c[1]] {
            close(fd);
        }
        drop(Box::from_raw(st));
    }

    assert_eq!(ha, 1, "sock_a should fire once");
    assert_eq!(hb, 0, "invalidated & released sock_b must not fire");
    assert_eq!(
        hc, 0,
        "newly allocated non-ready sock_c (reusing sock_b address 0x{sc:x}) must NOT fire from sock_b's stale poll revents!"
    );
}

#[test]
fn probe_m1_concurrent_enable_wakeup_with_next_event_matching_mask() {
    let _guard = MAIN_RL_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_main_thread();

    let main_rl = cf_run_loop_get_main();
    let hits = Box::into_raw(Box::new(AtomicUsize::new(0)));

    extern "C" fn on_sock(
        _s: *mut c_void,
        _cb_type: usize,
        _addr: *const c_void,
        _data: *const c_void,
        info: *mut c_void,
    ) {
        let h = unsafe { &*(info as *const AtomicUsize) };
        h.fetch_add(1, Ordering::AcqRel);
    }

    let mut fds = [-1i32; 2];
    assert_eq!(unsafe { socketpair(1, 1, 0, fds.as_mut_ptr()) }, 0);
    let sock_ctx = CfSocketContext {
        version: 0,
        info: hits as *mut c_void,
        retain: core::ptr::null(),
        release: core::ptr::null(),
        copy_description: core::ptr::null(),
    };
    let sock = cf_socket_create_with_native(
        core::ptr::null(),
        fds[0],
        0,
        on_sock as *const c_void,
        &raw const sock_ctx,
    );
    let old_flags = cf_socket_get_socket_flags(sock);
    cf_socket_set_socket_flags(sock, old_flags & !0x89);
    let src = cf_socket_create_run_loop_source(core::ptr::null(), sock, 0);
    cf_run_loop_add_source(main_rl, src, core::ptr::null());

    // Make fds[0] writable by default (socketpair is writable)
    let nsapp_cls = objc_look_up_class(c"NSApplication".as_ptr()) as *mut c_void;
    let app = objc_msg_send_builtin(
        nsapp_cls,
        sel_register_name(c"sharedApplication".as_ptr()),
        core::ptr::null_mut(),
        0,
        0,
        0,
        0.0,
        0.0,
        0.0,
        0.0,
        CGRect::default(),
    );
    let nsdate_cls = objc_look_up_class(c"NSDate".as_ptr()) as *mut c_void;
    let distant_future = objc_msg_send_builtin(
        nsdate_cls,
        sel_register_name(c"distantFuture".as_ptr()),
        core::ptr::null_mut(),
        0,
        0,
        0,
        0.0,
        0.0,
        0.0,
        0.0,
        CGRect::default(),
    ) as usize;
    let next_sel = sel_register_name(c"nextEventMatchingMask:untilDate:inMode:dequeue:".as_ptr());

    let stop = Arc::new(AtomicBool::new(false));
    let stop_bg = Arc::clone(&stop);
    let sock_addr = sock as usize;
    let rl_addr = main_rl as usize;

    let bg = std::thread::spawn(move || {
        for i in 0..40 {
            if stop_bg.load(Ordering::Acquire) {
                break;
            }
            if i % 2 == 0 {
                cf_socket_enable_callbacks(sock_addr as *mut c_void, 8);
            } else {
                cf_run_loop_wake_up(rl_addr as *mut c_void);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    });

    let t0 = Instant::now();
    for _ in 0..30 {
        let _ = objc_msg_send_builtin(
            app,
            next_sel,
            usize::MAX as *mut c_void,
            distant_future,
            0,
            1,
            0.0,
            0.0,
            0.0,
            0.0,
            CGRect::default(),
        );
    }
    let elapsed = t0.elapsed();
    stop.store(true, Ordering::Release);
    bg.join().unwrap();

    let total_hits = unsafe { (*hits).load(Ordering::Acquire) };
    cf_run_loop_remove_source(main_rl, src, core::ptr::null());
    cf_run_loop_source_invalidate(src);
    cf_release(src);
    cf_socket_invalidate(sock);
    cf_release(sock);
    unsafe {
        close(fds[0]);
        close(fds[1]);
        drop(Box::from_raw(hits));
    }

    assert!(total_hits >= 1, "expected at least 1 write callback hit, got 0");
    assert!(
        elapsed < Duration::from_secs(2),
        "nextEventMatchingMask loop took too long ({elapsed:?})"
    );
}

#[test]
fn probe_m1_run_in_mode_abi_observers_and_socket_zero_vs_finite_timeout() {
    struct ObsStats {
        entry: AtomicUsize,
        before_timers: AtomicUsize,
        before_sources: AtomicUsize,
        before_waiting: AtomicUsize,
        after_waiting: AtomicUsize,
        exit: AtomicUsize,
        sock_hits: AtomicUsize,
        sock_ptr: AtomicUsize,
        enable_on_before_sources: AtomicBool,
    }

    extern "C" fn on_obs(_obs: *mut c_void, act: usize, info: *mut c_void) {
        let st = unsafe { &*(info as *const ObsStats) };
        match act {
            1 => {
                st.entry.fetch_add(1, Ordering::AcqRel);
            }
            2 => {
                st.before_timers.fetch_add(1, Ordering::AcqRel);
            }
            4 => {
                st.before_sources.fetch_add(1, Ordering::AcqRel);
                if st.enable_on_before_sources.load(Ordering::Acquire) {
                    let s = st.sock_ptr.load(Ordering::Acquire);
                    if s != 0 {
                        cf_socket_enable_callbacks(s as *mut c_void, 8);
                    }
                }
            }
            32 => {
                st.before_waiting.fetch_add(1, Ordering::AcqRel);
            }
            64 => {
                st.after_waiting.fetch_add(1, Ordering::AcqRel);
            }
            128 => {
                st.exit.fetch_add(1, Ordering::AcqRel);
            }
            _ => {}
        }
    }

    extern "C" fn on_sock(
        _s: *mut c_void,
        _cb_type: usize,
        _addr: *const c_void,
        _data: *const c_void,
        info: *mut c_void,
    ) {
        let st = unsafe { &*(info as *const ObsStats) };
        st.sock_hits.fetch_add(1, Ordering::AcqRel);
    }

    std::thread::spawn(|| {
        let mut fds = [-1i32; 2];
        assert_eq!(unsafe { socketpair(1, 1, 0, fds.as_mut_ptr()) }, 0);

        let st = Box::into_raw(Box::new(ObsStats {
            entry: AtomicUsize::new(0),
            before_timers: AtomicUsize::new(0),
            before_sources: AtomicUsize::new(0),
            before_waiting: AtomicUsize::new(0),
            after_waiting: AtomicUsize::new(0),
            exit: AtomicUsize::new(0),
            sock_hits: AtomicUsize::new(0),
            sock_ptr: AtomicUsize::new(0),
            enable_on_before_sources: AtomicBool::new(false),
        }));

        let cur_rl = cf_run_loop_get_current();
        let obs_ctx = CfRunLoopObserverContext {
            version: 0,
            info: st as *mut c_void,
            retain: core::ptr::null(),
            release: core::ptr::null(),
            copy_description: core::ptr::null(),
        };
        let obs = cf_run_loop_observer_create(
            core::ptr::null(),
            1 | 2 | 4 | 32 | 64 | 128,
            1,
            0,
            on_obs as *const () as usize,
            &raw const obs_ctx,
        );
        cf_run_loop_add_observer(cur_rl, obs, core::ptr::null());

        let sock_ctx = CfSocketContext {
            version: 0,
            info: st as *mut c_void,
            retain: core::ptr::null(),
            release: core::ptr::null(),
            copy_description: core::ptr::null(),
        };
        let sock = cf_socket_create_with_native(
            core::ptr::null(),
            fds[0],
            0,
            on_sock as *const c_void,
            &raw const sock_ctx,
        );
        let old_flags = cf_socket_get_socket_flags(sock);
        cf_socket_set_socket_flags(sock, old_flags & !0x89);
        unsafe { (*st).sock_ptr.store(sock as usize, Ordering::Release) };
        let src = cf_socket_create_run_loop_source(core::ptr::null(), sock, 0);
        cf_run_loop_add_source(cur_rl, src, core::ptr::null());

        // Case 1: seconds <= 0.0 (-1.0) with nothing ready -> single pass, TimedOut (3), no Waiting observers.
        let rc0 = cf_run_loop_run_in_mode_abi(core::ptr::null(), -1.0, 0);
        assert_eq!(rc0, 3);
        unsafe {
            assert_eq!((*st).entry.load(Ordering::Acquire), 1);
            assert_eq!((*st).before_timers.load(Ordering::Acquire), 1);
            assert_eq!((*st).before_sources.load(Ordering::Acquire), 1);
            assert_eq!((*st).before_waiting.load(Ordering::Acquire), 0);
            assert_eq!((*st).after_waiting.load(Ordering::Acquire), 0);
            assert_eq!((*st).exit.load(Ordering::Acquire), 1);
            assert_eq!((*st).sock_hits.load(Ordering::Acquire), 0);
        }

        // Case 2: seconds == 0.0 with BeforeSources enabling ready socket + returnAfterSourceHandled = 1 -> HandledSource (4).
        unsafe { (*st).enable_on_before_sources.store(true, Ordering::Release) };
        let rc1 = cf_run_loop_run_in_mode_abi(core::ptr::null(), 0.0, 1);
        assert_eq!(rc1, 4);
        unsafe {
            assert_eq!((*st).sock_hits.load(Ordering::Acquire), 1);
            assert_eq!((*st).before_sources.load(Ordering::Acquire), 2);
            assert_eq!((*st).exit.load(Ordering::Acquire), 2);
        }

        // Case 3: finite timeout (0.3s), background thread enables socket after 30ms -> HandledSource (4), waited!
        unsafe { (*st).enable_on_before_sources.store(false, Ordering::Release) };
        let sock_addr = sock as usize;
        let bg = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(30));
            cf_socket_enable_callbacks(sock_addr as *mut c_void, 8);
        });
        let t0 = Instant::now();
        let rc2 = cf_run_loop_run_in_mode_abi(core::ptr::null(), 0.30, 1);
        let elapsed = t0.elapsed();
        bg.join().unwrap();

        assert_eq!(rc2, 4);
        assert!(elapsed < Duration::from_millis(250), "took {elapsed:?}");
        unsafe {
            assert_eq!((*st).sock_hits.load(Ordering::Acquire), 2);
            assert!((*st).before_waiting.load(Ordering::Acquire) >= 1);
            assert!((*st).after_waiting.load(Ordering::Acquire) >= 1);
            assert_eq!((*st).exit.load(Ordering::Acquire), 3);
        }

        cf_run_loop_remove_source(cur_rl, src, core::ptr::null());
        cf_run_loop_source_invalidate(src);
        cf_release(src);
        cf_socket_invalidate(sock);
        cf_release(sock);
        cf_run_loop_remove_observer(cur_rl, obs, core::ptr::null());
        cf_run_loop_observer_invalidate(obs);
        cf_release(obs);
        unsafe {
            close(fds[0]);
            close(fds[1]);
            drop(Box::from_raw(st));
        }
    })
    .join()
    .unwrap();
}

#[test]
fn probe_m2_getifaddrs_edge_cases_and_stress() {
    // 1. Null and unknown pointer edge cases
    assert_eq!(darwin_getifaddrs(core::ptr::null_mut()), -1);
    darwin_freeifaddrs(core::ptr::null_mut());
    darwin_freeifaddrs(0xDEAD_BEEF_usize as *mut DarwinIfAddrs);

    let mut head: *mut DarwinIfAddrs = core::ptr::null_mut();
    assert_eq!(darwin_getifaddrs(&raw mut head), 0);
    assert!(!head.is_null());
    darwin_freeifaddrs(head);
    // Double free on exact same pointer must be safe no-op
    darwin_freeifaddrs(head);

    // 2. Compare Darwin getifaddrs entries against Linux host getifaddrs
    let mut host_head: *mut LinuxIfAddrs = core::ptr::null_mut();
    assert_eq!(unsafe { host_getifaddrs(&raw mut host_head) }, 0);
    let mut host_v4_addrs = Vec::new();
    let mut host_v6_addrs = Vec::new();
    let mut hcur = host_head;
    while !hcur.is_null() {
        let hn = unsafe { &*hcur };
        hcur = hn.ifa_next;
        if hn.ifa_name.is_null() || hn.ifa_addr.is_null() {
            continue;
        }
        let name = unsafe { CStr::from_ptr(hn.ifa_name) }
            .to_string_lossy()
            .into_owned();
        let fam = unsafe { u16::from_ne_bytes([*hn.ifa_addr, *hn.ifa_addr.add(1)]) };
        if fam == 2 {
            let bytes = unsafe { core::slice::from_raw_parts(hn.ifa_addr.add(4), 4) };
            host_v4_addrs.push((name, bytes.to_vec()));
        } else if fam == 10 {
            let bytes = unsafe { core::slice::from_raw_parts(hn.ifa_addr.add(8), 16) };
            host_v6_addrs.push((name, bytes.to_vec()));
        }
    }
    unsafe { host_freeifaddrs(host_head) };

    let mut dhead: *mut DarwinIfAddrs = core::ptr::null_mut();
    assert_eq!(darwin_getifaddrs(&raw mut dhead), 0);
    let mut darwin_v4_addrs = Vec::new();
    let mut darwin_v6_addrs = Vec::new();
    let mut cur = dhead;
    let mut count = 0usize;
    while !cur.is_null() {
        count += 1;
        let dn = unsafe { &*cur };
        let name = unsafe { CStr::from_ptr(dn.ifa_name) }
            .to_string_lossy()
            .into_owned();
        let fam = unsafe { *dn.ifa_addr.add(1) };
        match fam {
            18 => {
                let sdl = unsafe { &*(dn.ifa_addr as *const DarwinSockaddrDl) };
                assert_eq!(sdl.sdl_family, 18);
                assert!(sdl.sdl_len >= 8 + sdl.sdl_nlen + sdl.sdl_alen);
                assert!(dn.ifa_netmask.is_null());
                assert!(dn.ifa_dstaddr.is_null());
            }
            2 => {
                let len = unsafe { *dn.ifa_addr };
                assert_eq!(len, 16);
                let bytes = unsafe { core::slice::from_raw_parts(dn.ifa_addr.add(4), 4) };
                darwin_v4_addrs.push((name, bytes.to_vec()));
                if !dn.ifa_netmask.is_null() {
                    assert_eq!(unsafe { *dn.ifa_netmask }, 16);
                    assert_eq!(unsafe { *dn.ifa_netmask.add(1) }, 2);
                }
                if !dn.ifa_dstaddr.is_null() {
                    assert_eq!(unsafe { *dn.ifa_dstaddr }, 16);
                    assert_eq!(unsafe { *dn.ifa_dstaddr.add(1) }, 2);
                }
            }
            30 => {
                let len = unsafe { *dn.ifa_addr };
                assert_eq!(len, 28);
                let bytes = unsafe { core::slice::from_raw_parts(dn.ifa_addr.add(8), 16) };
                darwin_v6_addrs.push((name, bytes.to_vec()));
                if !dn.ifa_netmask.is_null() {
                    assert_eq!(unsafe { *dn.ifa_netmask }, 28);
                    assert_eq!(unsafe { *dn.ifa_netmask.add(1) }, 30);
                }
            }
            other => panic!("unexpected Darwin family {other}"),
        }
        cur = dn.ifa_next;
    }
    darwin_freeifaddrs(dhead);
    assert_eq!(darwin_v4_addrs, host_v4_addrs);
    assert_eq!(darwin_v6_addrs, host_v6_addrs);

    // 3. 1000x repeated allocation/free loop
    for _ in 0..1000 {
        let mut p: *mut DarwinIfAddrs = core::ptr::null_mut();
        assert_eq!(darwin_getifaddrs(&raw mut p), 0);
        let mut n = 0usize;
        let mut c = p;
        while !c.is_null() {
            n += 1;
            c = unsafe { (*c).ifa_next };
        }
        assert_eq!(n, count);
        darwin_freeifaddrs(p);
    }
}

#[test]
fn probe_m2_gethostbyname_multithreaded_and_net_edge_cases() {
    assert!(darwin_gethostbyname(core::ptr::null()).is_null());
    assert!(darwin_gethostbyname(c"nonexistent.invalid.local.example".as_ptr()).is_null());
    assert_eq!(darwin_if_nametoindex(core::ptr::null()), 0);
    assert_eq!(darwin_if_nametoindex(c"nonexistent_if_xyz99".as_ptr()), 0);
    assert!(darwin_if_indextoname(0, core::ptr::null_mut()).is_null());
    let mut buf = [0 as c_char; 64];
    assert!(darwin_if_indextoname(0, buf.as_mut_ptr()).is_null());
    assert_eq!(darwin_inet_addr(core::ptr::null()), u32::MAX);
    assert_eq!(darwin_inet_addr(c"999.999.999.999".as_ptr()), u32::MAX);
    assert_eq!(darwin_inet_addr(c"not_an_ip".as_ptr()), u32::MAX);
    assert_eq!(darwin_inet_addr(c"255.255.255.255".as_ptr()), u32::MAX);
    assert_eq!(darwin_inet_addr(c"0.0.0.0".as_ptr()), 0);

    // Multi-threaded gethostbyname stress test with distinct inputs per thread
    let nthreads = 8usize;
    let barrier = Arc::new(Barrier::new(nthreads));
    let mut joins = Vec::with_capacity(nthreads);
    for t in 0..nthreads {
        let b = Arc::clone(&barrier);
        joins.push(std::thread::spawn(move || {
            let ip_str = format!("127.0.0.{}", t + 1);
            let c_ip = CString::new(ip_str.clone()).unwrap();
            let expected = [127u8, 0, 0, (t + 1) as u8];
            b.wait();
            for iter in 0..500 {
                let he = darwin_gethostbyname(c_ip.as_ptr());
                assert!(!he.is_null(), "thread {t} iter {iter}: null hostent");
                unsafe {
                    assert_eq!((*he).h_addrtype, 2, "thread {t} iter {iter}: bad h_addrtype");
                    assert_eq!((*he).h_length, 4, "thread {t} iter {iter}: bad h_length");
                    let name = CStr::from_ptr((*he).h_name).to_str().unwrap();
                    assert_eq!(name, ip_str, "thread {t} iter {iter}: cross-thread h_name corruption!");
                    let first = *(*he).h_addr_list;
                    assert!(!first.is_null());
                    let got = core::slice::from_raw_parts(first as *const u8, 4);
                    assert_eq!(got, expected, "thread {t} iter {iter}: cross-thread addr corruption!");
                }
            }
        }));
    }
    for j in joins {
        j.join().unwrap();
    }
}

#[test]
fn probe_m3_mdns_public_api_boundaries_and_concurrency() {
    // Null / invalid boundaries
    assert_ne!(
        dns_service_browse(
            core::ptr::null_mut(),
            0,
            0,
            c"_http._tcp".as_ptr(),
            core::ptr::null(),
            core::ptr::null(),
            core::ptr::null_mut(),
        ),
        0
    );
    let mut tmp_ref: *mut c_void = core::ptr::null_mut();
    assert_ne!(
        dns_service_browse(
            &raw mut tmp_ref,
            0,
            0,
            core::ptr::null(),
            core::ptr::null(),
            core::ptr::null(),
            core::ptr::null_mut(),
        ),
        0
    );
    assert_ne!(
        dns_service_resolve(
            &raw mut tmp_ref,
            0,
            0,
            core::ptr::null(),
            c"_http._tcp".as_ptr(),
            c"local.".as_ptr(),
            core::ptr::null(),
            core::ptr::null_mut(),
        ),
        0
    );
    assert_ne!(
        dns_service_query_record(
            &raw mut tmp_ref,
            0,
            0,
            core::ptr::null(),
            1,
            1,
            core::ptr::null(),
            core::ptr::null_mut(),
        ),
        0
    );
    assert_eq!(dns_service_ref_sockfd(core::ptr::null_mut()), -1);
    assert_ne!(dns_service_process_result(core::ptr::null_mut()), 0);
    dns_service_ref_deallocate(core::ptr::null_mut());

    // Oversized construct_full_name (>1009 bytes) must return error cleanly
    let mut big_buf = [0 as c_char; 1024];
    let long_svc = CString::new("A".repeat(1020)).unwrap();
    assert_ne!(
        dns_service_construct_full_name(
            big_buf.as_mut_ptr(),
            long_svc.as_ptr(),
            c"_http._tcp".as_ptr(),
            c"local.".as_ptr(),
        ),
        0
    );

    // Concurrent browse/resolve/query/deallocate across 8 threads (concurrent send_mdns_query)
    let nthreads = 8usize;
    let barrier = Arc::new(Barrier::new(nthreads));
    let mut joins = Vec::with_capacity(nthreads);
    for t in 0..nthreads {
        let b = Arc::clone(&barrier);
        joins.push(std::thread::spawn(move || {
            b.wait();
            for i in 0..15 {
                let mut sd: *mut c_void = core::ptr::null_mut();
                let rc = if i % 3 == 0 {
                    dns_service_browse(
                        &raw mut sd,
                        0,
                        0,
                        c"_bmd_blockcfg._tcp".as_ptr(),
                        c"local.".as_ptr(),
                        core::ptr::null(),
                        core::ptr::null_mut(),
                    )
                } else if i % 3 == 1 {
                    let svc = CString::new(format!("ProbeDevice-{t}-{i}")).unwrap();
                    dns_service_resolve(
                        &raw mut sd,
                        0,
                        0,
                        svc.as_ptr(),
                        c"_http._tcp".as_ptr(),
                        c"local.".as_ptr(),
                        core::ptr::null(),
                        core::ptr::null_mut(),
                    )
                } else {
                    let host = CString::new(format!("probe-{t}-{i}.local.")).unwrap();
                    dns_service_query_record(
                        &raw mut sd,
                        0,
                        0,
                        host.as_ptr(),
                        1,
                        1,
                        core::ptr::null(),
                        core::ptr::null_mut(),
                    )
                };
                assert_eq!(rc, 0);
                assert!(!sd.is_null());
                assert!(dns_service_ref_sockfd(sd) >= 0);
                assert_eq!(dns_service_process_result(sd), 0);
                dns_service_ref_deallocate(sd);
            }
        }));
    }
    for j in joins {
        j.join().unwrap();
    }

    // Smoke-check sending a truncated mDNS response on loopback:5353 doesn't crash anything
    if let Ok(sock) = UdpSocket::bind("127.0.0.1:0") {
        let truncated = [0x00u8, 0x00, 0x84, 0x00, 0, 0, 0, 1, 0, 0, 0, 0, 3, b'a'];
        let _ = sock.send_to(&truncated, "127.0.0.1:5353");
    }
}
