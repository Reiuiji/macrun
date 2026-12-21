use super::*;

#[test]
fn runloop_sources_only_fire_on_owning_thread() {
    let _main_rl_guard = MAIN_RL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_main_thread();
    let fired_tid: &'static Mutex<Option<ThreadId>> =
        Box::leak(Box::new(Mutex::new(None)));

    extern "C" fn on_perform(info: *mut c_void) {
        let slot = unsafe { &*(info as *const Mutex<Option<ThreadId>>) };
        *slot.lock().unwrap() = Some(std::thread::current().id());
    }

    let ctx = CfRunLoopSourceContext {
        version: 0,
        info: (fired_tid as *const Mutex<Option<ThreadId>>) as *mut c_void,
        retain: core::ptr::null(),
        release: core::ptr::null(),
        copy_description: core::ptr::null(),
        equal: core::ptr::null(),
        hash: core::ptr::null(),
        schedule: core::ptr::null(),
        cancel: core::ptr::null(),
        perform: Some(on_perform),
    };

    let main_rl = cf_run_loop_get_main();
    let src = cf_run_loop_source_create(core::ptr::null(), 0, &raw const ctx);
    cf_run_loop_add_source(main_rl, src, core::ptr::null());
    cf_run_loop_source_signal(src);

    // Worker thread calling CFRunLoopRunInMode must NOT steal the main runloop source.
    std::thread::spawn(|| {
        cf_run_loop_run_in_mode();
    })
    .join()
    .unwrap();
    assert!(fired_tid.lock().unwrap().is_none());

    // Main thread pumping the main runloop MUST fire the source.
    let count = pump_main_runloop();
    assert!(count >= 1);
    assert_eq!(*fired_tid.lock().unwrap(), Some(std::thread::current().id()));
}

#[test]
fn cfsocket_pipe_read_callback_fires_on_owning_runloop() {
    unsafe extern "C" {
        fn pipe(fds: *mut c_int) -> c_int;
        fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
        fn read(fd: c_int, buf: *mut c_void, count: usize) -> isize;
        fn close(fd: c_int) -> c_int;
    }
    let mut fds = [-1i32; 2];
    assert_eq!(unsafe { pipe(fds.as_mut_ptr()) }, 0);

    let cb_hits: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(0)));
    extern "C" fn on_sock(
        _s: *mut c_void,
        cb_type: usize,
        _addr: *const c_void,
        _data: *const c_void,
        info: *mut c_void,
    ) {
        assert_eq!(cb_type, 1);
        let hits = unsafe { &*(info as *const AtomicUsize) };
        hits.fetch_add(1, Ordering::AcqRel);
    }

    let ctx = CfSocketContext {
        version: 0,
        info: (cb_hits as *const AtomicUsize) as *mut c_void,
        retain: core::ptr::null(),
        release: core::ptr::null(),
        copy_description: core::ptr::null(),
    };
    let sock = cf_socket_create_with_native(
        core::ptr::null(),
        fds[0],
        1, // kCFSocketReadCallBack
        on_sock as *const c_void,
        &raw const ctx,
    );
    assert!(!sock.is_null());
    assert_eq!(cf_socket_get_native(sock), fds[0]);
    assert_eq!(cf_socket_is_valid(sock), 1);

    let src = cf_socket_create_run_loop_source(core::ptr::null(), sock, 0);
    let test_rl = cf_run_loop_create_obj();
    cf_run_loop_add_source(test_rl, src, core::ptr::null());

    // Not readable yet -> callback must not fire
    let _ = pump_runloop_for(test_rl as usize);
    assert_eq!(cb_hits.load(Ordering::Acquire), 0);

    // Write 1 byte -> callback MUST fire
    let byte = 0x42u8;
    assert_eq!(unsafe { write(fds[1], (&raw const byte) as *const c_void, 1) }, 1);
    let fired = pump_runloop_for(test_rl as usize);
    assert!(fired >= 1);
    assert_eq!(cb_hits.load(Ordering::Acquire), 1);

    let mut sink = 0u8;
    unsafe {
        read(fds[0], (&raw mut sink) as *mut c_void, 1);
    }
    cf_socket_invalidate(sock);
    assert_eq!(cf_socket_is_valid(sock), 0);
    unsafe {
        close(fds[0]);
        close(fds[1]);
    }
}

#[test]
fn preferences_set_copy_remove_and_plist_roundtrip() {
    let domain = create_cf_string_from_str("dev.macrun.test.prefs");
    let k_ip = create_cf_string_from_str("SwitcherIP");
    let v_ip = create_cf_string_from_str("10.165.13.244");
    let k_bool = create_cf_string_from_str("Remember");
    let k_int = create_cf_string_from_str("Port");
    let n_val = 9910i64;
    let v_int = cf_number_create(core::ptr::null(), 4, (&raw const n_val) as *const c_void);
    let k_real = create_cf_string_from_str("Scale");
    let r_val = 1.5f64;
    let v_real = cf_number_create(core::ptr::null(), 6, (&raw const r_val) as *const c_void);
    let k_arr = create_cf_string_from_str("Recent");
    let v_arr = cf_array_create(
        core::ptr::null(),
        [v_ip as *const c_void].as_ptr(),
        1,
        core::ptr::null(),
    );
    let k_dict = create_cf_string_from_str("Nested");
    let dict_k = create_cf_string_from_str("inner");
    let dict_v = create_cf_string_from_str("ATEM Mini Pro");
    let v_dict = cf_dictionary_create(
        core::ptr::null(),
        [dict_k as *const c_void].as_ptr(),
        [dict_v as *const c_void].as_ptr(),
        1,
        core::ptr::null(),
        core::ptr::null(),
    );
    let k_tmp = create_cf_string_from_str("TempRemove");
    let v_tmp = create_cf_string_from_str("bye");

    cf_preferences_set_value(k_ip, v_ip, domain, core::ptr::null(), core::ptr::null());
    let multi = cf_dictionary_create(
        core::ptr::null(),
        [
            k_bool as *const c_void,
            k_int as *const c_void,
            k_real as *const c_void,
            k_arr as *const c_void,
            k_dict as *const c_void,
            k_tmp as *const c_void,
        ]
        .as_ptr(),
        [
            K_CF_BOOLEAN_TRUE.0,
            v_int as *const c_void,
            v_real as *const c_void,
            v_arr as *const c_void,
            v_dict as *const c_void,
            v_tmp as *const c_void,
        ]
        .as_ptr(),
        6,
        core::ptr::null(),
        core::ptr::null(),
    );
    cf_preferences_set_multiple(multi, core::ptr::null(), domain, core::ptr::null(), core::ptr::null());

    let got_ip = cf_preferences_copy_app_value(k_ip, domain);
    assert_eq!(read_cf_string(got_ip).as_deref(), Some("10.165.13.244"));

    // Removal via null value + SetMultiple remove list
    cf_preferences_set_value(k_tmp, core::ptr::null(), domain, core::ptr::null(), core::ptr::null());
    assert!(cf_preferences_copy_value(k_tmp, domain, core::ptr::null(), core::ptr::null()).is_null());

    let key_list = cf_preferences_copy_key_list(domain, core::ptr::null(), core::ptr::null());
    assert_eq!(cf_array_get_count(key_list), 6);

    assert_eq!(cf_preferences_synchronize(domain, core::ptr::null(), core::ptr::null()), 1);

    // Clear in-memory cache for this test domain and reload directly from serialized .plist
    let dom_norm = normalize_pref_app_id(domain);
    let plist_file = pref_plist_path(&dom_norm);
    assert!(plist_file.exists());
    {
        let mut g = CF_PREFS.lock();
        { let m = &mut *g;
            m.remove(&dom_norm);
        }
        let mut l = CF_PREFS_LOADED.lock();
        { let s = &mut *l;
            s.remove(&dom_norm);
        }
    }

    assert_eq!(
        read_cf_string(cf_preferences_copy_value(k_ip, domain, core::ptr::null(), core::ptr::null())).as_deref(),
        Some("10.165.13.244")
    );
    assert_eq!(
        cf_boolean_get_value(cf_preferences_copy_value(k_bool, domain, core::ptr::null(), core::ptr::null())),
        1
    );
    let mut out_int: i64 = 0;
    assert_ne!(
        cf_number_get_value(
            cf_preferences_copy_value(k_int, domain, core::ptr::null(), core::ptr::null()),
            4,
            (&raw mut out_int) as *mut c_void
        ),
        0
    );
    assert_eq!(out_int, 9910);
    let mut out_real: f64 = 0.0;
    assert_ne!(
        cf_number_get_value(
            cf_preferences_copy_value(k_real, domain, core::ptr::null(), core::ptr::null()),
            6,
            (&raw mut out_real) as *mut c_void
        ),
        0
    );
    assert!((out_real - 1.5).abs() < 1e-9);
    let reloaded_arr = cf_preferences_copy_value(k_arr, domain, core::ptr::null(), core::ptr::null());
    assert_eq!(cf_array_get_count(reloaded_arr), 1);
    assert_eq!(
        read_cf_string(cf_array_get_value_at_index(reloaded_arr, 0)).as_deref(),
        Some("10.165.13.244")
    );
    let reloaded_dict = cf_preferences_copy_value(k_dict, domain, core::ptr::null(), core::ptr::null());
    assert_eq!(
        read_cf_string(cf_dictionary_get_value(reloaded_dict, dict_k)).as_deref(),
        Some("ATEM Mini Pro")
    );

    let _ = std::fs::remove_file(plist_file);
}

static KEYCHAIN_TEST_LOCK: Mutex<()> = Mutex::new(());

#[test]
fn security_framework_shims_work() {
    let _kc_guard = KEYCHAIN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    use darwin_sys::security::{
        CodeSigningMode, KeychainMode, MacSecuritySettings, TrustCertsMode,
        set_active_security_settings,
    };

    // 1. TrustCertsMode::None disables trust settings
    set_active_security_settings(MacSecuritySettings {
        trust_certs: TrustCertsMode::None,
        ca_bundle: None,
        code_signing: CodeSigningMode::Allow,
        keychain: KeychainMode::Memory,
    });
    let sentinel = 0x1234usize as *mut c_void;
    let mut cert_array = sentinel;
    assert_eq!(sec_trust_settings_copy_certificates(2, &raw mut cert_array), -25263);
    assert!(cert_array.is_null());

    let mut trust_settings = sentinel;
    assert_eq!(
        sec_trust_settings_copy_trust_settings(sentinel, 2, &raw mut trust_settings),
        -25263
    );
    assert!(trust_settings.is_null());

    // 2. TrustCertsMode::Prefix with temp PEM CA bundle
    let pem_path = std::env::temp_dir().join(format!("macrun_test_ca_{}.pem", std::process::id()));
    // Base64("DER-CERT") = "REVSLUNFUlQ="
    std::fs::write(
        &pem_path,
        "-----BEGIN CERTIFICATE-----\nREVSLUNFUlQ=\n-----END CERTIFICATE-----\n",
    )
    .unwrap();
    set_active_security_settings(MacSecuritySettings {
        trust_certs: TrustCertsMode::Prefix,
        ca_bundle: Some(pem_path.to_string_lossy().into_owned()),
        code_signing: CodeSigningMode::Strict,
        keychain: KeychainMode::Memory,
    });

    // Strict code signing rejects unsigned binaries; Allow permits them
    assert_eq!(
        crate::darwin_sec_check_validity(core::ptr::null(), 0, core::ptr::null(), core::ptr::null_mut()),
        -67062
    );
    set_active_security_settings(MacSecuritySettings {
        trust_certs: TrustCertsMode::Prefix,
        ca_bundle: Some(pem_path.to_string_lossy().into_owned()),
        code_signing: CodeSigningMode::Allow,
        keychain: KeychainMode::Memory,
    });
    assert_eq!(
        crate::darwin_sec_check_validity(core::ptr::null(), 0, core::ptr::null(), core::ptr::null_mut()),
        0
    );

    let mut loaded_certs = core::ptr::null_mut();
    assert_eq!(sec_trust_settings_copy_certificates(2, &raw mut loaded_certs), 0);
    assert_eq!(cf_array_get_count(loaded_certs), 1);
    let first_cert = cf_array_get_value_at_index(loaded_certs, 0);
    let copied_der = sec_certificate_copy_data(first_cert);
    assert_eq!(read_cf_data_bytes(copied_der).as_deref(), Some(&b"DER-CERT"[..]));

    let mut out_trust = core::ptr::null_mut();
    assert_eq!(sec_trust_settings_copy_trust_settings(first_cert, 2, &raw mut out_trust), 0);
    assert_eq!(cf_array_get_count(out_trust), 0);
    cf_release(out_trust);
    cf_release(copied_der);
    cf_release(loaded_certs);
    let _ = std::fs::remove_file(&pem_path);

    // 3. KeychainMode::Memory add / copy_matching / delete + KeychainMode::Disabled
    let k_class = create_cf_string_from_str("class");
    let v_class = create_cf_string_from_str("inet");
    let k_srv = create_cf_string_from_str("srvr");
    let v_srv = create_cf_string_from_str("10.165.13.244");
    let k_acct = create_cf_string_from_str("acct");
    let v_acct = create_cf_string_from_str("atem");
    let k_val = create_cf_string_from_str("v_Data");
    let v_secret = cf_data_create(core::ptr::null(), b"s3cr3t".as_ptr(), 6);
    let k_ret_data = create_cf_string_from_str("r_Data");

    let add_q = cf_dictionary_create(
        core::ptr::null(),
        [k_class as *const c_void, k_srv as *const c_void, k_acct as *const c_void, k_val as *const c_void].as_ptr(),
        [v_class as *const c_void, v_srv as *const c_void, v_acct as *const c_void, v_secret as *const c_void].as_ptr(),
        4,
        core::ptr::null(),
        core::ptr::null(),
    );
    assert_eq!(sec_item_add(add_q, core::ptr::null_mut()), 0);
    assert_eq!(sec_item_add(add_q, core::ptr::null_mut()), -25299);

    let find_q = cf_dictionary_create(
        core::ptr::null(),
        [k_class as *const c_void, k_srv as *const c_void, k_acct as *const c_void, k_ret_data as *const c_void].as_ptr(),
        [v_class as *const c_void, v_srv as *const c_void, v_acct as *const c_void, K_CF_BOOLEAN_TRUE.0].as_ptr(),
        4,
        core::ptr::null(),
        core::ptr::null(),
    );
    let mut found = core::ptr::null_mut();
    assert_eq!(sec_item_copy_matching(find_q, &raw mut found), 0);
    assert_eq!(read_cf_data_bytes(found).as_deref(), Some(&b"s3cr3t"[..]));
    cf_release(found);

    assert_eq!(sec_item_delete(find_q), 0);
    let mut missing = sentinel;
    assert_eq!(sec_item_copy_matching(find_q, &raw mut missing), -25300);
    assert!(missing.is_null());

    set_active_security_settings(MacSecuritySettings {
        trust_certs: TrustCertsMode::None,
        ca_bundle: None,
        code_signing: CodeSigningMode::Allow,
        keychain: KeychainMode::Disabled,
    });
    assert_eq!(sec_item_add(add_q, core::ptr::null_mut()), -25308);
    assert_eq!(sec_item_copy_matching(find_q, &raw mut missing), -25300);

    // 4. Certificate / Policy helpers & restore defaults
    let raw = b"DER-CERT";
    let data = cf_data_create(core::ptr::null(), raw.as_ptr(), raw.len() as isize);
    let cert = sec_certificate_create_with_data(core::ptr::null(), data);
    assert!(!cert.is_null());
    let copied = sec_certificate_copy_data(cert);
    assert!(!copied.is_null());
    assert_eq!(read_cf_data_bytes(copied).as_deref(), Some(&raw[..]));
    cf_release(copied);
    cf_release(cert);
    cf_release(data);

    let props = sec_policy_copy_properties(core::ptr::null());
    assert!(!props.is_null());
    assert_eq!(cf_dictionary_get_count(props), 0);
    cf_release(props);

    set_active_security_settings(MacSecuritySettings::default());
}

#[test]
fn locale_get_value_returns_decimal_and_grouping_separators() {
    let locale = cf_locale_copy_current();
    let cases = [
        ("kCFLocaleDecimalSeparatorKey", "."),
        ("kCFLocaleDecimalSeparator", "."),
        ("kCFLocaleGroupingSeparatorKey", ","),
        ("kCFLocaleLanguageCodeKey", "en"),
        ("kCFLocaleCountryCodeKey", "US"),
        ("kCFLocaleCurrencySymbolKey", "$"),
        ("kCFLocaleCurrencyCodeKey", "USD"),
    ];
    for (key_name, expected) in cases {
        let key = create_cf_string_from_str(key_name);
        let val = cf_locale_get_value(locale, key as *const c_void);
        assert!(!val.is_null(), "expected value for {key_name}");
        assert_eq!(read_cf_string(val).as_deref(), Some(expected));
        cf_release(key);
    }
    let script_key = create_cf_string_from_str("kCFLocaleScriptCodeKey");
    assert!(cf_locale_get_value(locale, script_key as *const c_void).is_null());
    cf_release(script_key);
    cf_release(locale);
}

#[test]
fn pump_main_runloop_fires_before_sources_observer_and_einprogress_cfsocket() {
    let _main_rl_guard = MAIN_RL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    #[repr(C)]
    struct SockaddrIn {
        sin_family: u16,
        sin_port: u16,
        sin_addr: u32,
        sin_zero: [u8; 8],
    }
    unsafe extern "C" {
        fn socket(domain: c_int, ty: c_int, protocol: c_int) -> c_int;
        fn fcntl(fd: c_int, cmd: c_int, ...) -> c_int;
        fn connect(fd: c_int, addr: *const u8, addrlen: u32) -> c_int;
        fn close(fd: c_int) -> c_int;
        fn __errno_location() -> *mut c_int;
    }
    const AF_INET: c_int = 2;
    const SOCK_STREAM: c_int = 1;
    const F_GETFL: c_int = 3;
    const F_SETFL: c_int = 4;
    const O_NONBLOCK: c_int = 0x800;
    const EINPROGRESS: c_int = 115;

    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();

    let fd = unsafe { socket(AF_INET, SOCK_STREAM, 0) };
    assert!(fd >= 0);
    let fl = unsafe { fcntl(fd, F_GETFL) };
    assert!(fl >= 0);
    assert_eq!(unsafe { fcntl(fd, F_SETFL, fl | O_NONBLOCK) }, 0);

    let sa = SockaddrIn {
        sin_family: AF_INET as u16,
        sin_port: port.to_be(),
        sin_addr: u32::from_ne_bytes([127, 0, 0, 1]),
        sin_zero: [0; 8],
    };
    let rc = unsafe {
        connect(
            fd,
            (&raw const sa) as *const u8,
            core::mem::size_of::<SockaddrIn>() as u32,
        )
    };
    if rc != 0 {
        let err = unsafe { *__errno_location() };
        assert_eq!(err, EINPROGRESS, "unexpected connect errno {err}");
    }

    struct ObserverState {
        sock: usize,
        rl: usize,
        src: AtomicUsize,
        before_sources_hits: AtomicUsize,
        write_cb_hits: AtomicUsize,
    }
    let state = Box::into_raw(Box::new(ObserverState {
        sock: 0,
        rl: cf_run_loop_get_main() as usize,
        src: AtomicUsize::new(0),
        before_sources_hits: AtomicUsize::new(0),
        write_cb_hits: AtomicUsize::new(0),
    }));

    extern "C" fn on_sock(
        _s: *mut c_void,
        cb_type: usize,
        _addr: *const c_void,
        _data: *const c_void,
        info: *mut c_void,
    ) {
        let st = unsafe { &*(info as *const ObserverState) };
        if cb_type == 8 {
            st.write_cb_hits.fetch_add(1, Ordering::AcqRel);
        }
    }

    extern "C" fn on_before_sources(
        _obs: *mut c_void,
        activity: usize,
        info: *mut c_void,
    ) {
        assert_eq!(activity, K_CF_RUN_LOOP_BEFORE_SOURCES);
        let st = unsafe { &*(info as *const ObserverState) };
        st.before_sources_hits.fetch_add(1, Ordering::AcqRel);
        if st.src.load(Ordering::Acquire) == 0 {
            let src = cf_socket_create_run_loop_source(
                core::ptr::null(),
                st.sock as *const c_void,
                0,
            );
            assert!(!src.is_null());
            st.src.store(src as usize, Ordering::Release);
            cf_run_loop_add_source(st.rl as *mut c_void, src, core::ptr::null());
            cf_socket_enable_callbacks(st.sock as *mut c_void, 8);
        }
    }

    let sock_ctx = CfSocketContext {
        version: 0,
        info: state as *mut c_void,
        retain: core::ptr::null(),
        release: core::ptr::null(),
        copy_description: core::ptr::null(),
    };
    let sock = cf_socket_create_with_native(
        core::ptr::null(),
        fd,
        1 | 4 | 8,
        on_sock as *const c_void,
        &raw const sock_ctx,
    );
    assert!(!sock.is_null());
    unsafe { (*state).sock = sock as usize };
    let old_flags = cf_socket_get_socket_flags(sock);
    cf_socket_set_socket_flags(sock, old_flags & !0x89);

    let obs_ctx = CfRunLoopObserverContext {
        version: 0,
        info: state as *mut c_void,
        retain: core::ptr::null(),
        release: core::ptr::null(),
        copy_description: core::ptr::null(),
    };
    let obs = cf_run_loop_observer_create(
        core::ptr::null(),
        K_CF_RUN_LOOP_BEFORE_SOURCES,
        1,
        0,
        on_before_sources as *const () as usize,
        &raw const obs_ctx,
    );
    cf_run_loop_add_observer(cf_run_loop_get_main(), obs, core::ptr::null());

    for _ in 0..50 {
        let _ = pump_main_runloop();
        if unsafe { (*state).write_cb_hits.load(Ordering::Acquire) } > 0 {
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }

    let st_ref = unsafe { &*state };
    assert!(st_ref.before_sources_hits.load(Ordering::Acquire) >= 1);
    assert!(st_ref.write_cb_hits.load(Ordering::Acquire) >= 1);
    assert!(listener.accept().is_ok());

    let src_ptr = st_ref.src.load(Ordering::Acquire) as *mut c_void;
    if !src_ptr.is_null() {
        cf_run_loop_remove_source(cf_run_loop_get_main(), src_ptr, core::ptr::null());
        cf_run_loop_source_invalidate(src_ptr);
        cf_release(src_ptr);
    }
    cf_run_loop_remove_observer(cf_run_loop_get_main(), obs, core::ptr::null());
    cf_run_loop_observer_invalidate(obs);
    cf_release(obs);
    cf_socket_invalidate(sock);
    cf_release(sock);
    unsafe {
        close(fd);
        drop(Box::from_raw(state));
    }
}

#[test]
fn cfsocket_self_invalidation_inside_callback_does_not_uaf_or_fire_second_callback() {
    unsafe extern "C" {
        fn socketpair(domain: c_int, ty: c_int, protocol: c_int, sv: *mut c_int) -> c_int;
        fn write(fd: c_int, buf: *const c_void, count: usize) -> isize;
        fn close(fd: c_int) -> c_int;
    }
    const AF_UNIX: c_int = 1;
    const SOCK_STREAM: c_int = 1;

    let mut fds = [-1i32; 2];
    assert_eq!(unsafe { socketpair(AF_UNIX, SOCK_STREAM, 0, fds.as_mut_ptr()) }, 0);
    let byte = 0x55u8;
    assert_eq!(unsafe { write(fds[1], (&raw const byte) as *const c_void, 1) }, 1);

    struct CallbackCtx {
        rl: usize,
        src: usize,
        hits: AtomicUsize,
        last_cb_type: AtomicUsize,
    }
    let ctx_box = Box::into_raw(Box::new(CallbackCtx {
        rl: 0,
        src: 0,
        hits: AtomicUsize::new(0),
        last_cb_type: AtomicUsize::new(0),
    }));

    extern "C" fn on_sock_self_invalidate(
        s: *mut c_void,
        cb_type: usize,
        _addr: *const c_void,
        _data: *const c_void,
        info: *mut c_void,
    ) {
        let ctx = unsafe { &*(info as *const CallbackCtx) };
        ctx.hits.fetch_add(1, Ordering::AcqRel);
        ctx.last_cb_type.store(cb_type, Ordering::Release);
        cf_run_loop_remove_source(ctx.rl as *mut c_void, ctx.src as *mut c_void, core::ptr::null());
        cf_run_loop_source_invalidate(ctx.src as *mut c_void);
        cf_release(ctx.src as *mut c_void);
        cf_socket_invalidate(s);
        cf_release(s);
    }

    let sock_ctx = CfSocketContext {
        version: 0,
        info: ctx_box as *mut c_void,
        retain: core::ptr::null(),
        release: core::ptr::null(),
        copy_description: core::ptr::null(),
    };
    let sock = cf_socket_create_with_native(
        core::ptr::null(),
        fds[0],
        1 | 8,
        on_sock_self_invalidate as *const c_void,
        &raw const sock_ctx,
    );
    assert!(!sock.is_null());
    let old_flags = cf_socket_get_socket_flags(sock);
    cf_socket_set_socket_flags(sock, old_flags & !0x89);

    let src = cf_socket_create_run_loop_source(core::ptr::null(), sock, 0);
    let test_rl = cf_run_loop_create_obj();
    unsafe {
        (*ctx_box).rl = test_rl as usize;
        (*ctx_box).src = src as usize;
    }
    cf_run_loop_add_source(test_rl, src, core::ptr::null());

    let fired = pump_runloop_for(test_rl as usize);
    assert_eq!(fired, 1);
    unsafe {
        assert_eq!((*ctx_box).hits.load(Ordering::Acquire), 1);
        assert_eq!((*ctx_box).last_cb_type.load(Ordering::Acquire), 1);
    }
    assert!(
        !RUNLOOP_SOCKETS
            .lock()
            .unwrap()
            .contains(&(sock as usize))
    );

    // Also verify cf_release removes CFSocket from RUNLOOP_SOCKETS even without cf_socket_invalidate.
    let sock2 = cf_socket_create_with_native(
        core::ptr::null(),
        fds[1],
        1,
        on_sock_self_invalidate as *const c_void,
        core::ptr::null(),
    );
    assert!(
        RUNLOOP_SOCKETS
            .lock()
            .unwrap()
            .contains(&(sock2 as usize))
    );
    cf_release(sock2);
    assert!(
        !RUNLOOP_SOCKETS
            .lock()
            .unwrap()
            .contains(&(sock2 as usize))
    );

    cf_release(test_rl);
    unsafe {
        close(fds[0]);
        close(fds[1]);
        drop(Box::from_raw(ctx_box));
    }
}

#[test]
fn run_in_mode_abi_does_not_double_fire_observers_and_enable_wakes_runloop() {
    let _main_rl_guard = MAIN_RL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    set_main_thread();
    let obs_hits = Box::leak(Box::new(AtomicUsize::new(0)));
    extern "C" fn on_obs(_obs: *mut c_void, _act: usize, info: *mut c_void) {
        let hits = unsafe { &*(info as *const AtomicUsize) };
        hits.fetch_add(1, Ordering::AcqRel);
    }
    extern "C" fn on_src(_info: *mut c_void) {}

    let (res, hits) = std::thread::spawn(move || {
        let cur_rl = cf_run_loop_get_current();
        let obs_ctx = CfRunLoopObserverContext {
            version: 0,
            info: (obs_hits as *const AtomicUsize) as *mut c_void,
            retain: core::ptr::null(),
            release: core::ptr::null(),
            copy_description: core::ptr::null(),
        };
        let obs = cf_run_loop_observer_create(
            core::ptr::null(),
            K_CF_RUN_LOOP_BEFORE_SOURCES,
            1,
            0,
            on_obs as *const () as usize,
            &raw const obs_ctx,
        );
        cf_run_loop_add_observer(cur_rl, obs, core::ptr::null());

        let src_ctx = CfRunLoopSourceContext {
            version: 0,
            info: core::ptr::null_mut(),
            retain: core::ptr::null(),
            release: core::ptr::null(),
            copy_description: core::ptr::null(),
            equal: core::ptr::null(),
            hash: core::ptr::null(),
            schedule: core::ptr::null(),
            cancel: core::ptr::null(),
            perform: Some(on_src),
        };
        let src = cf_run_loop_source_create(core::ptr::null(), 0, &raw const src_ctx);
        cf_run_loop_add_source(cur_rl, src, core::ptr::null());
        cf_run_loop_source_signal(src);

        let res = cf_run_loop_run_in_mode_abi(core::ptr::null(), 0.5, 1);

        cf_run_loop_remove_source(cur_rl, src, core::ptr::null());
        cf_run_loop_source_invalidate(src);
        cf_release(src);
        cf_run_loop_remove_observer(cur_rl, obs, core::ptr::null());
        cf_run_loop_observer_invalidate(obs);
        cf_release(obs);

        (res, obs_hits.load(Ordering::Acquire))
    })
    .join()
    .unwrap();

    assert_eq!(res, 4);
    assert_eq!(hits, 1);

    // Verify cf_socket_enable_callbacks wakes its owner_rl.
    let test_rl = cf_run_loop_create_obj();
    let state = get_runloop_state(test_rl as usize);
    let sock = cf_socket_create_with_native(
        core::ptr::null(),
        0,
        0,
        core::ptr::null(),
        core::ptr::null(),
    );
    let src = cf_socket_create_run_loop_source(core::ptr::null(), sock, 0);
    cf_run_loop_add_source(test_rl, src, core::ptr::null());
    {
        let mut g = state.wake_flag.lock().unwrap();
        *g = false;
    }
    cf_socket_enable_callbacks(sock, 8);
    assert!(*state.wake_flag.lock().unwrap());
    cf_run_loop_remove_source(test_rl, src, core::ptr::null());
    cf_release(src);
    cf_socket_invalidate(sock);
    cf_release(sock);
    cf_release(test_rl);
}

#[test]
fn cfsocket_batch_invalidation_of_peer_socket_does_not_uaf_or_fire_stale_revents() {
    unsafe extern "C" {
        fn socketpair(domain: c_int, ty: c_int, protocol: c_int, sv: *mut c_int) -> c_int;
        fn close(fd: c_int) -> c_int;
    }
    const AF_UNIX: c_int = 1;
    const SOCK_STREAM: c_int = 1;

    let mut fds_a = [-1i32; 2];
    let mut fds_b = [-1i32; 2];
    assert_eq!(unsafe { socketpair(AF_UNIX, SOCK_STREAM, 0, fds_a.as_mut_ptr()) }, 0);
    assert_eq!(unsafe { socketpair(AF_UNIX, SOCK_STREAM, 0, fds_b.as_mut_ptr()) }, 0);

    struct BatchCtx {
        rl: usize,
        target_sock: usize,
        target_src: usize,
        hits_a: AtomicUsize,
        hits_b: AtomicUsize,
    }
    let ctx_ptr = Box::into_raw(Box::new(BatchCtx {
        rl: 0,
        target_sock: 0,
        target_src: 0,
        hits_a: AtomicUsize::new(0),
        hits_b: AtomicUsize::new(0),
    }));

    extern "C" fn on_sock_a(
        _s: *mut c_void,
        cb_type: usize,
        _addr: *const c_void,
        _data: *const c_void,
        info: *mut c_void,
    ) {
        assert_eq!(cb_type, 8);
        let ctx = unsafe { &*(info as *const BatchCtx) };
        ctx.hits_a.fetch_add(1, Ordering::AcqRel);
        cf_run_loop_remove_source(
            ctx.rl as *mut c_void,
            ctx.target_src as *mut c_void,
            core::ptr::null(),
        );
        cf_run_loop_source_invalidate(ctx.target_src as *mut c_void);
        cf_release(ctx.target_src as *mut c_void);
        cf_socket_invalidate(ctx.target_sock as *mut c_void);
        cf_release(ctx.target_sock as *mut c_void);
    }

    extern "C" fn on_sock_b(
        _s: *mut c_void,
        _cb_type: usize,
        _addr: *const c_void,
        _data: *const c_void,
        info: *mut c_void,
    ) {
        let ctx = unsafe { &*(info as *const BatchCtx) };
        ctx.hits_b.fetch_add(1, Ordering::AcqRel);
    }

    let sock_ctx_a = CfSocketContext {
        version: 0,
        info: ctx_ptr as *mut c_void,
        retain: core::ptr::null(),
        release: core::ptr::null(),
        copy_description: core::ptr::null(),
    };
    let sock_a = cf_socket_create_with_native(
        core::ptr::null(),
        fds_a[0],
        8,
        on_sock_a as *const c_void,
        &raw const sock_ctx_a,
    );
    let sock_b = cf_socket_create_with_native(
        core::ptr::null(),
        fds_b[0],
        8,
        on_sock_b as *const c_void,
        &raw const sock_ctx_a,
    );
    let src_a = cf_socket_create_run_loop_source(core::ptr::null(), sock_a, 0);
    let src_b = cf_socket_create_run_loop_source(core::ptr::null(), sock_b, 0);
    let test_rl = cf_run_loop_create_obj();
    unsafe {
        (*ctx_ptr).rl = test_rl as usize;
        (*ctx_ptr).target_sock = sock_b as usize;
        (*ctx_ptr).target_src = src_b as usize;
    }
    cf_run_loop_add_source(test_rl, src_a, core::ptr::null());
    cf_run_loop_add_source(test_rl, src_b, core::ptr::null());

    let fired = pump_runloop_for(test_rl as usize);
    assert_eq!(fired, 1);
    unsafe {
        assert_eq!((*ctx_ptr).hits_a.load(Ordering::Acquire), 1);
        assert_eq!((*ctx_ptr).hits_b.load(Ordering::Acquire), 0);
    }
    assert!(!RUNLOOP_SOCKETS.lock().unwrap().contains(&(sock_b as usize)));

    cf_run_loop_remove_source(test_rl, src_a, core::ptr::null());
    cf_run_loop_source_invalidate(src_a);
    cf_release(src_a);
    cf_socket_invalidate(sock_a);
    cf_release(sock_a);
    cf_release(test_rl);
    unsafe {
        close(fds_a[0]);
        close(fds_a[1]);
        close(fds_b[0]);
        close(fds_b[1]);
        drop(Box::from_raw(ctx_ptr));
    }
}

#[test]
fn cf_attributed_string_and_cf_show_work() {
    let txt = create_cf_string_from_str("Hello");
    let k_font = create_cf_string_from_str("NSFont");
    let v_font = darwin_gui::coretext::ct_font_create_with_name(
        core::ptr::null(),
        16.0,
        core::ptr::null(),
    );
    let k_col = create_cf_string_from_str("CTForegroundColor");
    let v_col = darwin_gui::coregraphics::cg_color_create_generic_rgb(1.0, 0.5, 0.25, 1.0);
    let attrs = cf_dictionary_create(
        core::ptr::null(),
        [k_font as *const c_void, k_col as *const c_void].as_ptr(),
        [v_font as *const c_void, v_col as *const c_void].as_ptr(),
        2,
        core::ptr::null(),
        core::ptr::null(),
    );
    let attr_str = cf_attributed_string_create(core::ptr::null(), txt, attrs);
    assert!(!attr_str.is_null());
    assert_eq!(cf_attributed_string_get_length(attr_str), 5);
    let inner = cf_attributed_string_get_string(attr_str);
    assert_eq!(read_cf_string(inner).as_deref(), Some("Hello"));

    let bridged = read_cf_attributed_string_for_coretext(attr_str).unwrap();
    assert_eq!(bridged.0.as_deref(), Some("Hello"));
    assert_eq!(bridged.1, Some(v_font as *const c_void));
    assert_eq!(bridged.2, Some([1.0, 0.5, 0.25, 1.0]));

    cf_show(attr_str);
    cf_show(core::ptr::null());

    cf_release(attr_str);
    cf_release(attrs);
    cf_release(k_font);
    cf_release(k_col);
    cf_release(txt);
}

#[test]
fn cf_bundle_reads_info_plist_name_and_identifier() {
    let tmp = std::env::temp_dir().join(format!(
        "macrun_cf_bundle_test_{}.vst",
        std::process::id()
    ));
    let contents = tmp.join("Contents");
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&contents).unwrap();
    let plist = r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleName</key>
    <string>Resolume EQ</string>
    <key>CFBundleIdentifier</key>
    <string>com.resolume.eq3</string>
    <key>CFBundleVersion</key>
    <string>7.29.0</string>
</dict>
</plist>
"#;
    std::fs::write(contents.join("Info.plist"), plist).unwrap();

    let url_str = create_cf_string_from_str(tmp.to_str().unwrap());
    let url = cf_url_create_with_file_system_path(core::ptr::null(), url_str, 0, 1);
    let bundle = cf_bundle_create(core::ptr::null(), url);
    assert!(!bundle.is_null());

    let id = cf_bundle_get_identifier(bundle);
    assert_eq!(read_cf_string(id).as_deref(), Some("com.resolume.eq3"));

    let k_name = create_cf_string_from_str("CFBundleName");
    let name_val = cf_bundle_get_value_for_info_key(bundle, k_name);
    assert_eq!(read_cf_string(name_val).as_deref(), Some("Resolume EQ"));

    let k_ver = create_cf_string_from_str("CFBundleVersion");
    let ver_val = cf_bundle_get_value_for_info_key(bundle, k_ver);
    assert_eq!(read_cf_string(ver_val).as_deref(), Some("7.29.0"));

    let info_dict = cf_bundle_get_info_dictionary(bundle);
    assert!(!info_dict.is_null());
    assert_eq!(
        read_cf_string(cf_dictionary_get_value(info_dict, k_name)).as_deref(),
        Some("Resolume EQ")
    );

    cf_release(id);
    cf_release(k_name);
    cf_release(k_ver);
    cf_release(bundle);
    cf_release(url);
    cf_release(url_str);
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn cf_retain_and_release_bridge_cg_context_and_cg_image() {
    let mut buf = vec![0u8; 4 * 4 * 4];
    let ctx = darwin_gui::coregraphics::cg_bitmap_context_create(
        buf.as_mut_ptr() as *mut c_void,
        4,
        4,
        8,
        16,
        core::ptr::null(),
        0x2002,
    );
    assert!(!ctx.is_null());
    assert_eq!(cf_retain(ctx), ctx);
    cf_release(ctx);
    assert_eq!(darwin_gui::coregraphics::cg_bitmap_context_get_width(ctx), 4);
    cf_release(ctx);

    let img = darwin_gui::coregraphics::cg_image_create(
        2,
        2,
        8,
        32,
        8,
        core::ptr::null(),
        0x2002,
        core::ptr::null(),
        core::ptr::null(),
        false,
        0,
    );
    assert!(!img.is_null());
    assert_eq!(cf_retain(img), img);
    cf_release(img);
    assert_eq!(darwin_gui::coregraphics::cg_image_get_width(img), 2);
    cf_release(img);
}

#[test]
fn sec_keychain_domain_default_and_generic_password_roundtrip() {
    let _kc_guard = KEYCHAIN_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    use darwin_sys::security::{
        CodeSigningMode, KeychainMode, MacSecuritySettings, TrustCertsMode,
        active_security_settings, set_active_security_settings,
    };

    let prev = active_security_settings();
    set_active_security_settings(MacSecuritySettings {
        trust_certs: TrustCertsMode::None,
        ca_bundle: None,
        code_signing: CodeSigningMode::Allow,
        keychain: KeychainMode::Memory,
    });

    let mut kc = core::ptr::null_mut();
    assert_eq!(sec_keychain_copy_domain_default(0, &raw mut kc), 0);
    assert!(!kc.is_null());
    cf_release(kc);

    let mut kc2 = core::ptr::null_mut();
    assert_eq!(sec_keychain_copy_default(&raw mut kc2), 0);
    assert!(!kc2.is_null());
    cf_release(kc2);

    assert_eq!(sec_keychain_get_type_id(), 44);
    assert_eq!(sec_keychain_item_get_type_id(), 45);

    let svc = b"com.example.macrun.keychain-test";
    let acct = b"session-token";
    let pw1 = b"initial-secret";
    let pw2 = b"updated-secret-value";

    let mut pw_len = 99u32;
    let mut pw_ptr = 0x1234usize as *mut c_void;
    let mut item_ref = 0x1234usize as *mut c_void;
    assert_eq!(
        sec_keychain_find_generic_password(
            core::ptr::null(),
            svc.len() as u32,
            svc.as_ptr() as *const c_char,
            acct.len() as u32,
            acct.as_ptr() as *const c_char,
            &raw mut pw_len,
            &raw mut pw_ptr,
            &raw mut item_ref,
        ),
        -25300
    );
    assert_eq!(pw_len, 0);
    assert!(pw_ptr.is_null());
    assert!(item_ref.is_null());

    // Add + duplicate rejection
    let mut added_ref = core::ptr::null_mut();
    assert_eq!(
        sec_keychain_add_generic_password(
            core::ptr::null(),
            svc.len() as u32,
            svc.as_ptr() as *const c_char,
            acct.len() as u32,
            acct.as_ptr() as *const c_char,
            pw1.len() as u32,
            pw1.as_ptr() as *const c_void,
            &raw mut added_ref,
        ),
        0
    );
    assert!(!added_ref.is_null());
    assert_eq!(
        sec_keychain_add_generic_password(
            core::ptr::null(),
            svc.len() as u32,
            svc.as_ptr() as *const c_char,
            acct.len() as u32,
            acct.as_ptr() as *const c_char,
            pw1.len() as u32,
            pw1.as_ptr() as *const c_void,
            core::ptr::null_mut(),
        ),
        -25299
    );

    // Find & verify bytes + free_content
    assert_eq!(
        sec_keychain_find_generic_password(
            core::ptr::null(),
            svc.len() as u32,
            svc.as_ptr() as *const c_char,
            acct.len() as u32,
            acct.as_ptr() as *const c_char,
            &raw mut pw_len,
            &raw mut pw_ptr,
            &raw mut item_ref,
        ),
        0
    );
    assert_eq!(pw_len as usize, pw1.len());
    assert!(!pw_ptr.is_null());
    assert!(!item_ref.is_null());
    let got = unsafe { core::slice::from_raw_parts(pw_ptr as *const u8, pw_len as usize) };
    assert_eq!(got, pw1);
    assert_eq!(sec_keychain_item_free_content(core::ptr::null_mut(), pw_ptr), 0);

    // Modify + verify updated bytes
    assert_eq!(
        sec_keychain_item_modify_attributes_and_data(
            item_ref,
            core::ptr::null(),
            pw2.len() as u32,
            pw2.as_ptr() as *const c_void,
        ),
        0
    );
    assert_eq!(
        sec_keychain_find_generic_password(
            core::ptr::null(),
            svc.len() as u32,
            svc.as_ptr() as *const c_char,
            acct.len() as u32,
            acct.as_ptr() as *const c_char,
            &raw mut pw_len,
            &raw mut pw_ptr,
            core::ptr::null_mut(),
        ),
        0
    );
    assert_eq!(pw_len as usize, pw2.len());
    let got2 = unsafe { core::slice::from_raw_parts(pw_ptr as *const u8, pw_len as usize) };
    assert_eq!(got2, pw2);
    assert_eq!(sec_keychain_item_free_content(core::ptr::null_mut(), pw_ptr), 0);

    // Delete + verify gone
    assert_eq!(sec_keychain_item_delete(item_ref), 0);
    assert_eq!(
        sec_keychain_find_generic_password(
            core::ptr::null(),
            svc.len() as u32,
            svc.as_ptr() as *const c_char,
            acct.len() as u32,
            acct.as_ptr() as *const c_char,
            &raw mut pw_len,
            &raw mut pw_ptr,
            core::ptr::null_mut(),
        ),
        -25300
    );

    cf_release(item_ref);
    cf_release(added_ref);
    set_active_security_settings(prev);
}

#[test]
fn pump_main_runloop_drains_cf_run_loop_perform_block() {
    let _main_rl_guard = MAIN_RL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    #[repr(C)]
    struct BlockDesc {
        reserved: usize,
        size: usize,
    }
    unsafe impl Sync for BlockDesc {}

    #[repr(C)]
    struct PerformBlock {
        isa: *const c_void,
        flags: i32,
        reserved: i32,
        invoke: extern "C" fn(*mut PerformBlock),
        descriptor: *const BlockDesc,
        count: *const std::sync::atomic::AtomicUsize,
    }

    static DESC: BlockDesc = BlockDesc {
        reserved: 0,
        size: core::mem::size_of::<PerformBlock>(),
    };

    extern "C" fn run_blk(blk: *mut PerformBlock) {
        unsafe {
            (*(*blk).count).fetch_add(1, Ordering::Relaxed);
        }
    }

    let count = std::sync::atomic::AtomicUsize::new(0);
    let mut blk = PerformBlock {
        isa: (&raw const crate::objc::NS_CONCRETE_STACK_BLOCK) as *const c_void,
        flags: 0,
        reserved: 0,
        invoke: run_blk,
        descriptor: &raw const DESC,
        count: &raw const count,
    };

    cf_run_loop_perform_block(
        cf_run_loop_get_main(),
        core::ptr::null(),
        (&raw mut blk) as *mut c_void,
    );
    let fired = pump_main_runloop();
    assert!(fired >= 1);
    assert_eq!(count.load(Ordering::Relaxed), 1);
}
