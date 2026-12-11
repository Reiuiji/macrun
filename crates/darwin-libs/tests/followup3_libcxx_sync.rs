use std::ffi::{CString, c_char, c_int, c_void};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use darwin_dyld::SymbolResolver;
use darwin_libs::LibSystemResolver;
use darwin_libs::libcxx_sync::{
    DarwinRecursiveTimedMutex, DarwinSharedMutexBase, DarwinTimedMutex,
    darwin_cpp_recursive_timed_mutex_destroy, darwin_cpp_recursive_timed_mutex_init,
    darwin_cpp_recursive_timed_mutex_lock, darwin_cpp_recursive_timed_mutex_try_lock,
    darwin_cpp_recursive_timed_mutex_unlock, darwin_cpp_shared_mutex_init,
    darwin_cpp_shared_mutex_lock, darwin_cpp_shared_mutex_lock_shared,
    darwin_cpp_shared_mutex_try_lock, darwin_cpp_shared_mutex_try_lock_shared,
    darwin_cpp_shared_mutex_unlock, darwin_cpp_shared_mutex_unlock_shared,
    darwin_cpp_timed_mutex_destroy, darwin_cpp_timed_mutex_init, darwin_cpp_timed_mutex_lock,
    darwin_cpp_timed_mutex_try_lock, darwin_cpp_timed_mutex_unlock,
};

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    fn dlclose(handle: *mut c_void) -> c_int;
}

unsafe fn resolve_libcxx<T: Copy>(res: &LibSystemResolver, sym: &str) -> T {
    let addr = res
        .resolve(Some("libc++.1.dylib"), sym)
        .unwrap_or_else(|| panic!("expected symbol {sym} in libc++.1.dylib"));
    assert_ne!(addr, 0, "symbol {sym} resolved to 0");
    unsafe { core::mem::transmute_copy(&addr) }
}

#[test]
fn darwin_libcxx_sync_struct_layouts_and_offsets() {
    assert_eq!(core::mem::size_of::<DarwinSharedMutexBase>(), 168);
    assert_eq!(core::mem::offset_of!(DarwinSharedMutexBase, mut_), 0x00);
    assert_eq!(core::mem::offset_of!(DarwinSharedMutexBase, gate1), 0x40);
    assert_eq!(core::mem::offset_of!(DarwinSharedMutexBase, gate2), 0x70);
    assert_eq!(core::mem::offset_of!(DarwinSharedMutexBase, state), 0xa0);

    assert_eq!(core::mem::size_of::<DarwinTimedMutex>(), 120);
    assert_eq!(core::mem::offset_of!(DarwinTimedMutex, mut_), 0x00);
    assert_eq!(core::mem::offset_of!(DarwinTimedMutex, cv_), 0x40);
    assert_eq!(core::mem::offset_of!(DarwinTimedMutex, locked_), 0x70);

    assert_eq!(core::mem::size_of::<DarwinRecursiveTimedMutex>(), 128);
    assert_eq!(core::mem::offset_of!(DarwinRecursiveTimedMutex, mut_), 0x00);
    assert_eq!(core::mem::offset_of!(DarwinRecursiveTimedMutex, cv_), 0x40);
    assert_eq!(core::mem::offset_of!(DarwinRecursiveTimedMutex, count_), 0x70);
    assert_eq!(core::mem::offset_of!(DarwinRecursiveTimedMutex, id_), 0x78);
}

#[test]
fn all_30_libcxx_sync_symbols_resolve_to_internal_thunks_not_host_libcxx() {
    let res = LibSystemResolver::new();
    let expected: [(&str, usize); 30] = [
        // __shared_mutex_base (8)
        ("__ZNSt3__119__shared_mutex_baseC1Ev", darwin_cpp_shared_mutex_init as *const () as usize),
        ("__ZNSt3__119__shared_mutex_baseC2Ev", darwin_cpp_shared_mutex_init as *const () as usize),
        ("__ZNSt3__119__shared_mutex_base4lockEv", darwin_cpp_shared_mutex_lock as *const () as usize),
        ("__ZNSt3__119__shared_mutex_base8try_lockEv", darwin_cpp_shared_mutex_try_lock as *const () as usize),
        ("__ZNSt3__119__shared_mutex_base6unlockEv", darwin_cpp_shared_mutex_unlock as *const () as usize),
        ("__ZNSt3__119__shared_mutex_base11lock_sharedEv", darwin_cpp_shared_mutex_lock_shared as *const () as usize),
        ("__ZNSt3__119__shared_mutex_base15try_lock_sharedEv", darwin_cpp_shared_mutex_try_lock_shared as *const () as usize),
        ("__ZNSt3__119__shared_mutex_base13unlock_sharedEv", darwin_cpp_shared_mutex_unlock_shared as *const () as usize),
        // shared_timed_mutex (8)
        ("__ZNSt3__118shared_timed_mutexC1Ev", darwin_cpp_shared_mutex_init as *const () as usize),
        ("__ZNSt3__118shared_timed_mutexC2Ev", darwin_cpp_shared_mutex_init as *const () as usize),
        ("__ZNSt3__118shared_timed_mutex4lockEv", darwin_cpp_shared_mutex_lock as *const () as usize),
        ("__ZNSt3__118shared_timed_mutex8try_lockEv", darwin_cpp_shared_mutex_try_lock as *const () as usize),
        ("__ZNSt3__118shared_timed_mutex6unlockEv", darwin_cpp_shared_mutex_unlock as *const () as usize),
        ("__ZNSt3__118shared_timed_mutex11lock_sharedEv", darwin_cpp_shared_mutex_lock_shared as *const () as usize),
        ("__ZNSt3__118shared_timed_mutex15try_lock_sharedEv", darwin_cpp_shared_mutex_try_lock_shared as *const () as usize),
        ("__ZNSt3__118shared_timed_mutex13unlock_sharedEv", darwin_cpp_shared_mutex_unlock_shared as *const () as usize),
        // timed_mutex (7)
        ("__ZNSt3__111timed_mutexC1Ev", darwin_cpp_timed_mutex_init as *const () as usize),
        ("__ZNSt3__111timed_mutexC2Ev", darwin_cpp_timed_mutex_init as *const () as usize),
        ("__ZNSt3__111timed_mutexD1Ev", darwin_cpp_timed_mutex_destroy as *const () as usize),
        ("__ZNSt3__111timed_mutexD2Ev", darwin_cpp_timed_mutex_destroy as *const () as usize),
        ("__ZNSt3__111timed_mutex4lockEv", darwin_cpp_timed_mutex_lock as *const () as usize),
        ("__ZNSt3__111timed_mutex8try_lockEv", darwin_cpp_timed_mutex_try_lock as *const () as usize),
        ("__ZNSt3__111timed_mutex6unlockEv", darwin_cpp_timed_mutex_unlock as *const () as usize),
        // recursive_timed_mutex (7)
        ("__ZNSt3__121recursive_timed_mutexC1Ev", darwin_cpp_recursive_timed_mutex_init as *const () as usize),
        ("__ZNSt3__121recursive_timed_mutexC2Ev", darwin_cpp_recursive_timed_mutex_init as *const () as usize),
        ("__ZNSt3__121recursive_timed_mutexD1Ev", darwin_cpp_recursive_timed_mutex_destroy as *const () as usize),
        ("__ZNSt3__121recursive_timed_mutexD2Ev", darwin_cpp_recursive_timed_mutex_destroy as *const () as usize),
        ("__ZNSt3__121recursive_timed_mutex4lockEv", darwin_cpp_recursive_timed_mutex_lock as *const () as usize),
        ("__ZNSt3__121recursive_timed_mutex8try_lockEv", darwin_cpp_recursive_timed_mutex_try_lock as *const () as usize),
        ("__ZNSt3__121recursive_timed_mutex6unlockEv", darwin_cpp_recursive_timed_mutex_unlock as *const () as usize),
    ];

    const RTLD_LAZY: c_int = 1;
    let host_libcxx = unsafe { dlopen(c"libc++.so.1".as_ptr(), RTLD_LAZY) };

    for (sym, expected_addr) in expected {
        let resolved_libcxx = res
            .resolve(Some("libc++.1.dylib"), sym)
            .unwrap_or_else(|| panic!("missing libc++.1.dylib symbol {sym}"));
        let resolved_none = res
            .resolve(None, sym)
            .unwrap_or_else(|| panic!("missing default symbol {sym}"));
        assert_eq!(resolved_libcxx, expected_addr, "wrong thunk for {sym}");
        assert_eq!(resolved_none, expected_addr, "mismatch for {sym}");

        // Must never point to host libc++.so.1 symbol (strip Darwin leading '_').
        let host_sym_name = CString::new(&sym[1..]).unwrap();
        let default_host = unsafe { dlsym(core::ptr::null_mut(), host_sym_name.as_ptr()) } as usize;
        if default_host != 0 {
            assert_ne!(
                resolved_libcxx, default_host,
                "{sym} must not route to RTLD_DEFAULT host symbol"
            );
        }
        if !host_libcxx.is_null() {
            let libcxx_host = unsafe { dlsym(host_libcxx, host_sym_name.as_ptr()) } as usize;
            if libcxx_host != 0 {
                assert_ne!(
                    resolved_libcxx, libcxx_host,
                    "{sym} must not route to host libc++.so.1"
                );
            }
        }
    }

    if !host_libcxx.is_null() {
        unsafe { dlclose(host_libcxx) };
    }
}

#[test]
fn uninitialized_heap_shared_mutex_base_inlined_darwin_destructor_does_not_hang() {
    let res = LibSystemResolver::new();
    let ctor: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, "__ZNSt3__119__shared_mutex_baseC1Ev") };
    let lock_shared: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, "__ZNSt3__119__shared_mutex_base11lock_sharedEv") };
    let unlock_shared: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, "__ZNSt3__119__shared_mutex_base13unlock_sharedEv") };
    let lock: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, "__ZNSt3__119__shared_mutex_base4lockEv") };
    let unlock: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, "__ZNSt3__119__shared_mutex_base6unlockEv") };
    let cv_destroy: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, "__ZNSt3__118condition_variableD1Ev") };
    let mutex_destroy: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, "__ZNSt3__15mutexD1Ev") };

    // Reproduces the exact libQt6WebEngineCore.6.dylib pattern across dirty 0xff and 0x55 buffers:
    // Darwin compiles ~__shared_mutex_base() inline as:
    //   cv::~condition_variable(this + 0x70); // gate2
    //   cv::~condition_variable(this + 0x40); // gate1
    //   mutex::~mutex(this + 0x00);           // mut_
    for fill in [0xffu8, 0x55u8] {
        let mut raw = vec![fill; 168];
        let base = raw.as_mut_ptr() as *mut c_void;
        let t0 = Instant::now();
        ctor(base);
        lock_shared(base);
        unlock_shared(base);
        lock(base);
        unlock(base);

        unsafe {
            cv_destroy(raw.as_mut_ptr().add(0x70) as *mut c_void);
            cv_destroy(raw.as_mut_ptr().add(0x40) as *mut c_void);
            mutex_destroy(raw.as_mut_ptr() as *mut c_void);
        }
        assert!(
            t0.elapsed() < Duration::from_secs(2),
            "inlined Darwin destructor stalled on dirty 0x{fill:02x} buffer"
        );
    }
}

fn run_shared_mutex_concurrency_suite(prefix: &str) {
    let res = LibSystemResolver::new();
    let ctor: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, &format!("__ZNSt3__1{prefix}C1Ev")) };
    let lock: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, &format!("__ZNSt3__1{prefix}4lockEv")) };
    let try_lock: extern "C" fn(*mut c_void) -> bool =
        unsafe { resolve_libcxx(&res, &format!("__ZNSt3__1{prefix}8try_lockEv")) };
    let unlock: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, &format!("__ZNSt3__1{prefix}6unlockEv")) };
    let lock_shared: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, &format!("__ZNSt3__1{prefix}11lock_sharedEv")) };
    let try_lock_shared: extern "C" fn(*mut c_void) -> bool =
        unsafe { resolve_libcxx(&res, &format!("__ZNSt3__1{prefix}15try_lock_sharedEv")) };
    let unlock_shared: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, &format!("__ZNSt3__1{prefix}13unlock_sharedEv")) };
    let cv_destroy: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, "__ZNSt3__118condition_variableD1Ev") };
    let mutex_destroy: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, "__ZNSt3__15mutexD1Ev") };

    let mut raw = Box::new([0xffu8; 168]);
    let base_addr = raw.as_mut_ptr() as usize;
    ctor(base_addr as *mut c_void);

    // 1. Multiple concurrent shared readers + writer waiting on gate2.
    let active_readers = Arc::new(AtomicUsize::new(0));
    let writer_entered = Arc::new(AtomicBool::new(false));
    let reader_barrier = Arc::new(Barrier::new(4));

    let mut readers = Vec::new();
    for _ in 0..3 {
        let ar = Arc::clone(&active_readers);
        let we = Arc::clone(&writer_entered);
        let rb = Arc::clone(&reader_barrier);
        readers.push(std::thread::spawn(move || {
            let p = base_addr as *mut c_void;
            lock_shared(p);
            ar.fetch_add(1, Ordering::SeqCst);
            assert!(!we.load(Ordering::SeqCst), "writer must wait for active readers");
            rb.wait();
            std::thread::sleep(Duration::from_millis(40));
            assert!(!we.load(Ordering::SeqCst), "writer entered before unlock_shared");
            ar.fetch_sub(1, Ordering::SeqCst);
            unlock_shared(p);
        }));
    }

    reader_barrier.wait();
    assert_eq!(active_readers.load(Ordering::SeqCst), 3);
    assert!(!try_lock(base_addr as *mut c_void));

    // Blocking exclusive lock must wait until all 3 readers unlock_shared and wake via gate2.
    lock(base_addr as *mut c_void);
    writer_entered.store(true, Ordering::SeqCst);
    assert_eq!(active_readers.load(Ordering::SeqCst), 0);

    for r in readers {
        r.join().unwrap();
    }

    // 2. While writer holds exclusive lock, readers wait on gate1 and wake on unlock().
    assert!(!try_lock_shared(base_addr as *mut c_void));
    let blocked_reader_entered = Arc::new(AtomicBool::new(false));
    let bre = Arc::clone(&blocked_reader_entered);
    let waiting_reader = std::thread::spawn(move || {
        let p = base_addr as *mut c_void;
        lock_shared(p);
        bre.store(true, Ordering::SeqCst);
        unlock_shared(p);
    });
    std::thread::sleep(Duration::from_millis(35));
    assert!(
        !blocked_reader_entered.load(Ordering::SeqCst),
        "reader must stay blocked on gate1 while writer holds exclusive lock"
    );

    writer_entered.store(false, Ordering::SeqCst);
    unlock(base_addr as *mut c_void);
    waiting_reader.join().unwrap();
    assert!(blocked_reader_entered.load(Ordering::SeqCst));

    unsafe {
        cv_destroy(raw.as_mut_ptr().add(0x70) as *mut c_void);
        cv_destroy(raw.as_mut_ptr().add(0x40) as *mut c_void);
        mutex_destroy(raw.as_mut_ptr() as *mut c_void);
    }
}

#[test]
fn shared_mutex_base_and_shared_timed_mutex_multithreaded_semantics() {
    run_shared_mutex_concurrency_suite("19__shared_mutex_base");
    run_shared_mutex_concurrency_suite("18shared_timed_mutex");
}

#[test]
fn timed_mutex_and_recursive_timed_mutex_concurrency_and_reentrancy() {
    let res = LibSystemResolver::new();

    // 1. timed_mutex
    let tm_ctor: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, "__ZNSt3__111timed_mutexC1Ev") };
    let tm_dtor: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, "__ZNSt3__111timed_mutexD1Ev") };
    let tm_lock: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, "__ZNSt3__111timed_mutex4lockEv") };
    let tm_try_lock: extern "C" fn(*mut c_void) -> bool =
        unsafe { resolve_libcxx(&res, "__ZNSt3__111timed_mutex8try_lockEv") };
    let tm_unlock: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, "__ZNSt3__111timed_mutex6unlockEv") };

    let mut tm_buf = Box::new([0x55u8; 120]);
    let tm_addr = tm_buf.as_mut_ptr() as usize;
    tm_ctor(tm_addr as *mut c_void);
    assert!(tm_try_lock(tm_addr as *mut c_void));
    assert!(!tm_try_lock(tm_addr as *mut c_void));

    let entered = Arc::new(AtomicBool::new(false));
    let ent2 = Arc::clone(&entered);
    let waiter = std::thread::spawn(move || {
        let p = tm_addr as *mut c_void;
        assert!(!tm_try_lock(p));
        tm_lock(p);
        ent2.store(true, Ordering::SeqCst);
        tm_unlock(p);
    });
    std::thread::sleep(Duration::from_millis(35));
    assert!(!entered.load(Ordering::SeqCst));
    tm_unlock(tm_addr as *mut c_void);
    waiter.join().unwrap();
    assert!(entered.load(Ordering::SeqCst));
    tm_dtor(tm_addr as *mut c_void);

    // 2. recursive_timed_mutex
    let rtm_ctor: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, "__ZNSt3__121recursive_timed_mutexC1Ev") };
    let rtm_dtor: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, "__ZNSt3__121recursive_timed_mutexD1Ev") };
    let rtm_lock: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, "__ZNSt3__121recursive_timed_mutex4lockEv") };
    let rtm_try_lock: extern "C" fn(*mut c_void) -> bool =
        unsafe { resolve_libcxx(&res, "__ZNSt3__121recursive_timed_mutex8try_lockEv") };
    let rtm_unlock: extern "C" fn(*mut c_void) =
        unsafe { resolve_libcxx(&res, "__ZNSt3__121recursive_timed_mutex6unlockEv") };

    let mut rtm_buf = Box::new([0xaau8; 128]);
    let rtm_addr = rtm_buf.as_mut_ptr() as usize;
    let rtm_typed = rtm_addr as *const DarwinRecursiveTimedMutex;
    rtm_ctor(rtm_addr as *mut c_void);

    // Reentrant locking on same thread increments count_ > 1.
    rtm_lock(rtm_addr as *mut c_void);
    assert!(rtm_try_lock(rtm_addr as *mut c_void));
    rtm_lock(rtm_addr as *mut c_void);
    assert_eq!(unsafe { (*rtm_typed).count_ }, 3);

    // Cross-thread try_lock fails and blocking lock waits until all 3 unlocks complete.
    let other_entered = Arc::new(AtomicBool::new(false));
    let oe2 = Arc::clone(&other_entered);
    let other = std::thread::spawn(move || {
        let p = rtm_addr as *mut c_void;
        assert!(!rtm_try_lock(p));
        rtm_lock(p);
        oe2.store(true, Ordering::SeqCst);
        rtm_unlock(p);
    });

    rtm_unlock(rtm_addr as *mut c_void);
    rtm_unlock(rtm_addr as *mut c_void);
    std::thread::sleep(Duration::from_millis(35));
    assert!(
        !other_entered.load(Ordering::SeqCst),
        "other thread must stay blocked while recursive count_ > 0"
    );
    rtm_unlock(rtm_addr as *mut c_void);
    other.join().unwrap();
    assert!(other_entered.load(Ordering::SeqCst));
    assert_eq!(unsafe { (*rtm_typed).count_ }, 0);
    rtm_dtor(rtm_addr as *mut c_void);
}
