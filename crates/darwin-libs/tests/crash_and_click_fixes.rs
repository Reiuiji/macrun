use std::collections::HashMap;
use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use darwin_dyld::SymbolResolver;
use darwin_gui::coregraphics::{CGPoint, CGRect, CGSize};
use darwin_libs::LibSystemResolver;

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "darwin_libs_m1_m3_test_{label}_{}_{}",
        std::process::id(),
        id
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NsRange {
    location: usize,
    length: usize,
}

#[repr(C)]
struct GssOidDesc {
    length: u32,
    elements: *mut c_void,
}

#[repr(C)]
struct GssOidSetDesc {
    count: usize,
    elements: *mut GssOidDesc,
}

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

unsafe fn resolve_fn<T: Copy>(res: &LibSystemResolver, sym: &str) -> T {
    let addr = res
        .resolve(None, sym)
        .unwrap_or_else(|| panic!("expected symbol {sym} to resolve"));
    assert_ne!(addr, 0, "symbol {sym} resolved to 0");
    unsafe { core::mem::transmute_copy(&addr) }
}

unsafe fn read_cf_string_via_resolver(res: &LibSystemResolver, cf_str: *const c_void) -> Option<String> {
    if cf_str.is_null() {
        return None;
    }
    let get_cstr: extern "C" fn(*const c_void, *mut c_char, isize, u32) -> u8 =
        unsafe { resolve_fn(res, "_CFStringGetCString") };
    let mut buf = [0u8; 512];
    if get_cstr(
        cf_str,
        buf.as_mut_ptr() as *mut c_char,
        buf.len() as isize,
        K_CF_STRING_ENCODING_UTF8,
    ) != 0
    {
        let s = unsafe { CStr::from_ptr(buf.as_ptr() as *const c_char) }
            .to_string_lossy()
            .into_owned();
        Some(s)
    } else {
        None
    }
}

fn make_cf_string(res: &LibSystemResolver, s: &str) -> *mut c_void {
    let create: extern "C" fn(*const c_void, *const c_char, u32) -> *mut c_void =
        unsafe { resolve_fn(res, "_CFStringCreateWithCString") };
    let cs = CString::new(s).unwrap();
    let ptr = create(core::ptr::null(), cs.as_ptr(), K_CF_STRING_ENCODING_UTF8);
    assert!(!ptr.is_null());
    ptr
}

// ============================================================================
// M1: posix_spawn env propagation + <flat> RTTI + fdopendir$INODE64 + nothrow delete
// ============================================================================

#[test]
fn posix_spawn_propagates_crash_and_monitor_env_vars() {
    unsafe extern "C" {
        fn waitpid(pid: c_int, status: *mut c_int, options: c_int) -> c_int;
    }

    match std::env::var("MACRUN_TEST_POSIX_SPAWN_STAGE").as_deref() {
        Ok("grandchild") => {
            let out_path = std::env::var("MACRUN_TEST_OUT_PATH").unwrap();
            let payload = format!(
                "CRASH_DIR={}\nCRASH_STDOUT={}\nMONITOR={}\n",
                std::env::var("MACRUN_CRASH_DIR").unwrap_or_default(),
                std::env::var("MACRUN_CRASH_STDOUT").unwrap_or_default(),
                std::env::var("MACRUN_MONITOR").unwrap_or_default(),
            );
            fs::write(out_path, payload).unwrap();
            return;
        }
        Ok("parent") => {
            let res = LibSystemResolver::new();
            let posix_spawn: extern "C" fn(
                *mut c_int,
                *const c_char,
                *const *mut c_void,
                *const *mut c_void,
                *const *const c_char,
                *const *const c_char,
            ) -> c_int = unsafe { resolve_fn(&res, "_posix_spawn") };

            let exe = std::env::current_exe().unwrap();
            let exe_c = CString::new(exe.to_string_lossy().as_bytes()).unwrap();
            let out_env = CString::new(format!(
                "MACRUN_TEST_OUT_PATH={}",
                std::env::var("MACRUN_TEST_OUT_PATH").unwrap()
            ))
            .unwrap();
            let stage_env = CString::new("MACRUN_TEST_POSIX_SPAWN_STAGE=grandchild").unwrap();

            let argv = [
                exe_c.as_ptr(),
                c"--exact".as_ptr(),
                c"posix_spawn_propagates_crash_and_monitor_env_vars".as_ptr(),
                core::ptr::null(),
            ];
            // Custom envp intentionally omits MACRUN_CRASH_DIR / MACRUN_CRASH_STDOUT / MACRUN_MONITOR.
            let envp = [stage_env.as_ptr(), out_env.as_ptr(), core::ptr::null()];

            let mut pid: c_int = 0;
            let rc = posix_spawn(
                &raw mut pid,
                exe_c.as_ptr(),
                core::ptr::null(),
                core::ptr::null(),
                argv.as_ptr(),
                envp.as_ptr(),
            );
            assert_eq!(rc, 0, "darwin posix_spawn failed: {rc}");
            assert!(pid > 0);
            let mut status: c_int = 0;
            let waited = unsafe { waitpid(pid, &raw mut status, 0) };
            assert_eq!(waited, pid);
            assert_eq!(status, 0);
            return;
        }
        _ => {}
    }

    let dir = temp_dir("posix_spawn_env");
    let out_file = dir.join("captured_env.txt");
    let crash_dir = dir.join("crashes");
    fs::create_dir_all(&crash_dir).unwrap();

    let exe = std::env::current_exe().unwrap();
    let st = std::process::Command::new(&exe)
        .args(["--exact", "posix_spawn_propagates_crash_and_monitor_env_vars"])
        .env("MACRUN_TEST_POSIX_SPAWN_STAGE", "parent")
        .env("MACRUN_TEST_OUT_PATH", &out_file)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .env("MACRUN_CRASH_STDOUT", "1")
        .env("MACRUN_MONITOR", "1")
        .status()
        .expect("spawn parent test stage");
    assert!(st.success());

    let captured = fs::read_to_string(&out_file).unwrap();
    assert!(
        captured.contains(&format!("CRASH_DIR={}", crash_dir.display())),
        "missing MACRUN_CRASH_DIR in:\n{captured}"
    );
    assert!(
        captured.contains("CRASH_STDOUT=1"),
        "missing MACRUN_CRASH_STDOUT in:\n{captured}"
    );
    assert!(
        captured.contains("MONITOR=1"),
        "missing MACRUN_MONITOR in:\n{captured}"
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn flat_rtti_nothrow_delete_and_fdopendir_inode64_resolve_and_work() {
    #[repr(C)]
    struct DarwinDirent64 {
        d_ino: u64,
        d_seekoff: u64,
        d_reclen: u16,
        d_namlen: u16,
        d_type: u8,
        d_name: [u8; 1024],
    }

    let res = LibSystemResolver::new();

    // 1. `<flat>` RTTI resolution when host libc++ / libc++abi is available
    if res.has_host_libcxx() {
        assert!(
            res.resolve(Some("<flat>"), "__ZTISt12length_error").is_some(),
            "__ZTISt12length_error must resolve under <flat>"
        );
        assert!(
            res.resolve(Some("<flat>"), "__ZTISt12out_of_range").is_some(),
            "__ZTISt12out_of_range must resolve under <flat>"
        );
    }

    // 2. `__ZdlPvRKSt9nothrow_t`
    let nothrow_del: extern "C" fn(*mut c_void, *const c_void) =
        unsafe { resolve_fn(&res, "__ZdlPvRKSt9nothrow_t") };
    let cpp_new: extern "C" fn(usize) -> *mut c_void = unsafe { resolve_fn(&res, "__Znwm") };
    let mem = cpp_new(64);
    assert!(!mem.is_null());
    nothrow_del(mem, core::ptr::null());
    nothrow_del(core::ptr::null_mut(), core::ptr::null());

    // 3. `fdopendir$INODE64` wraps host DIR* into DarwinDir so `readdir$INODE64` / `closedir` work cleanly
    let dir = temp_dir("fdopendir");
    fs::write(dir.join("probe_entry.txt"), b"ok").unwrap();

    let darwin_open: extern "C" fn(*const c_char, c_int, c_int) -> c_int =
        unsafe { resolve_fn(&res, "_open") };
    let darwin_fdopendir: extern "C" fn(c_int) -> *mut c_void =
        unsafe { resolve_fn(&res, "_fdopendir$INODE64") };
    let darwin_readdir: extern "C" fn(*mut c_void) -> *const DarwinDirent64 =
        unsafe { resolve_fn(&res, "_readdir$INODE64") };
    let darwin_closedir: extern "C" fn(*mut c_void) -> c_int =
        unsafe { resolve_fn(&res, "_closedir") };

    let dir_c = CString::new(dir.to_string_lossy().as_bytes()).unwrap();
    let fd = darwin_open(dir_c.as_ptr(), 0, 0); // O_RDONLY
    assert!(fd >= 0, "darwin open dir failed");

    let dp = darwin_fdopendir(fd);
    assert!(!dp.is_null(), "fdopendir$INODE64 returned null");

    let mut found = false;
    loop {
        let ent = darwin_readdir(dp);
        if ent.is_null() {
            break;
        }
        let ent_ref = unsafe { &*ent };
        let namlen = ent_ref.d_namlen as usize;
        let name = core::str::from_utf8(&ent_ref.d_name[..namlen]).unwrap();
        if name == "probe_entry.txt" {
            found = true;
        }
    }
    assert!(found, "expected probe_entry.txt via fdopendir$INODE64 + readdir$INODE64");
    assert_eq!(darwin_closedir(dp), 0);

    // Invalid fd returns null cleanly
    assert!(darwin_fdopendir(-1).is_null());

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// M3: IconRef + PasteboardGetItemFlavorFlags
// ============================================================================

#[test]
fn icon_ref_lifecycle_plot_and_pasteboard_flavor_flags() {
    let res = LibSystemResolver::new();

    let get_icon_ref: extern "C" fn(i16, u32, u32, *mut *mut c_void) -> c_int =
        unsafe { resolve_fn(&res, "_GetIconRef") };
    let acquire_icon_ref: extern "C" fn(*mut c_void) -> c_int =
        unsafe { resolve_fn(&res, "_AcquireIconRef") };
    let release_icon_ref: extern "C" fn(*mut c_void) -> c_int =
        unsafe { resolve_fn(&res, "_ReleaseIconRef") };
    let plot_icon_ref: extern "C" fn(
        *mut c_void,
        *const CGRect,
        i16,
        i16,
        *const c_void,
        u32,
        *const c_void,
    ) -> c_int = unsafe { resolve_fn(&res, "_PlotIconRefInContext") };

    let bmp_create: extern "C" fn(
        *mut c_void,
        usize,
        usize,
        usize,
        usize,
        *const c_void,
        u32,
    ) -> *mut c_void = unsafe { resolve_fn(&res, "_CGBitmapContextCreate") };
    let bmp_data: extern "C" fn(*mut c_void) -> *const u8 =
        unsafe { resolve_fn(&res, "_CGBitmapContextGetData") };
    let ctx_release: extern "C" fn(*mut c_void) =
        unsafe { resolve_fn(&res, "_CGContextRelease") };

    let mut icon_ref: *mut c_void = core::ptr::null_mut();
    assert_eq!(get_icon_ref(0, 0x6d61_6373, 0x6765_6e72, &raw mut icon_ref), 0);
    assert!(!icon_ref.is_null());
    assert_eq!(acquire_icon_ref(icon_ref), 0);

    let ctx = bmp_create(core::ptr::null_mut(), 32, 32, 8, 0, core::ptr::null(), 0);
    assert!(!ctx.is_null());
    let rect = CGRect {
        origin: CGPoint { x: 2.0, y: 2.0 },
        size: CGSize {
            width: 28.0,
            height: 28.0,
        },
    };
    assert_eq!(
        plot_icon_ref(ctx, &raw const rect, 0, 0, core::ptr::null(), 0, icon_ref),
        0
    );
    let data = bmp_data(ctx);
    let pixels = unsafe { core::slice::from_raw_parts(data, 32 * 32 * 4) };
    assert!(
        pixels.iter().any(|&b| b != 0),
        "expected PlotIconRefInContext to draw pixels into CGBitmapContext"
    );
    ctx_release(ctx);

    // Release twice (initial + acquire), then a third release must report invalidIconRefErr (-2580).
    assert_eq!(release_icon_ref(icon_ref), 0);
    assert_eq!(release_icon_ref(icon_ref), 0);
    assert_eq!(release_icon_ref(icon_ref), -2580);

    // PasteboardCreate + PasteboardGetItemFlavorFlags
    let pb_create: extern "C" fn(*const c_void, *mut *mut c_void) -> c_int =
        unsafe { resolve_fn(&res, "_PasteboardCreate") };
    let pb_flavor_flags: extern "C" fn(*mut c_void, *const c_void, *const c_void, *mut u32) -> c_int =
        unsafe { resolve_fn(&res, "_PasteboardGetItemFlavorFlags") };

    let mut pb: *mut c_void = core::ptr::null_mut();
    assert_eq!(pb_create(core::ptr::null(), &raw mut pb), 0);
    assert!(!pb.is_null());

    let mut flags: u32 = 0xdead_beef;
    assert_eq!(
        pb_flavor_flags(pb, 1usize as *const c_void, core::ptr::null(), &raw mut flags),
        -25130
    );
    assert_eq!(flags, 0);
    assert_eq!(
        pb_flavor_flags(
            core::ptr::null_mut(),
            1usize as *const c_void,
            core::ptr::null(),
            &raw mut flags
        ),
        -50
    );
}

// ============================================================================
// M3: CFShow + CFAttributedString + CTLine cross-crate bridge
// ============================================================================

#[test]
fn cf_attributed_string_cf_show_and_ct_line_end_to_end() {
    let res = LibSystemResolver::new();

    let cf_show: extern "C" fn(*const c_void) = unsafe { resolve_fn(&res, "_CFShow") };
    let cf_dict_create: extern "C" fn(
        *const c_void,
        *const *const c_void,
        *const *const c_void,
        isize,
        *const c_void,
        *const c_void,
    ) -> *mut c_void = unsafe { resolve_fn(&res, "_CFDictionaryCreate") };
    let cf_attr_create: extern "C" fn(*const c_void, *const c_void, *const c_void) -> *mut c_void =
        unsafe { resolve_fn(&res, "_CFAttributedStringCreate") };
    let cf_attr_get_str: extern "C" fn(*const c_void) -> *const c_void =
        unsafe { resolve_fn(&res, "_CFAttributedStringGetString") };
    let cf_attr_get_len: extern "C" fn(*const c_void) -> isize =
        unsafe { resolve_fn(&res, "_CFAttributedStringGetLength") };
    let cf_release: extern "C" fn(*const c_void) = unsafe { resolve_fn(&res, "_CFRelease") };

    let ct_font_create: extern "C" fn(*const c_void, f64, *const c_void) -> *mut c_void =
        unsafe { resolve_fn(&res, "_CTFontCreateWithName") };
    let cg_color_rgb: extern "C" fn(f64, f64, f64, f64) -> *mut c_void =
        unsafe { resolve_fn(&res, "_CGColorCreateGenericRGB") };
    let ct_line_create: extern "C" fn(*const c_void) -> *mut c_void =
        unsafe { resolve_fn(&res, "_CTLineCreateWithAttributedString") };
    let ct_line_draw: extern "C" fn(*const c_void, *mut c_void) =
        unsafe { resolve_fn(&res, "_CTLineDraw") };
    let ct_line_bounds: extern "C" fn(*const c_void, *mut f64, *mut f64, *mut f64) -> f64 =
        unsafe { resolve_fn(&res, "_CTLineGetTypographicBounds") };
    let ct_line_bounds_opts: extern "C" fn(*const c_void, usize) -> CGRect =
        unsafe { resolve_fn(&res, "_CTLineGetBoundsWithOptions") };

    let bmp_create: extern "C" fn(
        *mut c_void,
        usize,
        usize,
        usize,
        usize,
        *const c_void,
        u32,
    ) -> *mut c_void = unsafe { resolve_fn(&res, "_CGBitmapContextCreate") };
    let bmp_data: extern "C" fn(*mut c_void) -> *const u8 =
        unsafe { resolve_fn(&res, "_CGBitmapContextGetData") };
    let set_text_pos: extern "C" fn(*mut c_void, f64, f64) =
        unsafe { resolve_fn(&res, "_CGContextSetTextPosition") };
    let ctx_release: extern "C" fn(*mut c_void) =
        unsafe { resolve_fn(&res, "_CGContextRelease") };

    let txt = make_cf_string(&res, "WebPresenter");
    let k_font = make_cf_string(&res, "NSFont");
    let v_font = ct_font_create(core::ptr::null(), 16.0, core::ptr::null());
    assert!(!v_font.is_null());
    let k_col = make_cf_string(&res, "CTForegroundColor");
    let v_col = cg_color_rgb(1.0, 1.0, 1.0, 1.0);
    assert!(!v_col.is_null());

    let keys = [k_font as *const c_void, k_col as *const c_void];
    let vals = [v_font as *const c_void, v_col as *const c_void];
    let attrs = cf_dict_create(
        core::ptr::null(),
        keys.as_ptr(),
        vals.as_ptr(),
        2,
        core::ptr::null(),
        core::ptr::null(),
    );
    assert!(!attrs.is_null());

    let attr_str = cf_attr_create(core::ptr::null(), txt, attrs);
    assert!(!attr_str.is_null());
    assert_eq!(cf_attr_get_len(attr_str), "WebPresenter".len() as isize);
    let inner = cf_attr_get_str(attr_str);
    assert_eq!(
        unsafe { read_cf_string_via_resolver(&res, inner) }.as_deref(),
        Some("WebPresenter")
    );

    cf_show(attr_str);
    cf_show(core::ptr::null());

    let line = ct_line_create(attr_str);
    assert!(!line.is_null());
    let mut asc = 0.0f64;
    let mut desc = 0.0f64;
    let mut lead = 0.0f64;
    let width = ct_line_bounds(line, &raw mut asc, &raw mut desc, &raw mut lead);
    assert!(width > 10.0, "expected positive width, got {width}");
    assert!(asc > 5.0, "expected positive ascent, got {asc}");

    let rect = ct_line_bounds_opts(line, 0);
    assert!((rect.size.width - width).abs() < 1e-6);
    assert!(rect.size.height > 5.0);

    let ctx = bmp_create(core::ptr::null_mut(), 160, 40, 8, 0, core::ptr::null(), 0);
    assert!(!ctx.is_null());
    set_text_pos(ctx, 4.0, 14.0);
    ct_line_draw(line, ctx);
    let data = bmp_data(ctx);
    let pixels = unsafe { core::slice::from_raw_parts(data, 160 * 40 * 4) };
    assert!(
        pixels.iter().any(|&b| b != 0),
        "CTLineDraw produced empty bitmap"
    );

    ctx_release(ctx);
    cf_release(line);
    cf_release(attr_str);
    cf_release(attrs);
    cf_release(k_font);
    cf_release(k_col);
    cf_release(txt);
}

// ============================================================================
// M3: AppKit Classes/Metaclasses, Runtime Subclassing, NSFont, NSImage
// ============================================================================

extern "C" fn custom_subbox_ping(_self_obj: *mut c_void, _sel: *const c_char) -> usize {
    0xB0C5_0042
}

#[test]
fn appkit_classes_metaclasses_subclassing_nsfont_and_nsimage_work() {
    let res = LibSystemResolver::new();

    for sym in [
        "_OBJC_CLASS_$_NSBox",
        "_OBJC_METACLASS_$_NSBox",
        "_OBJC_CLASS_$_NSControl",
        "_OBJC_METACLASS_$_NSControl",
        "_OBJC_CLASS_$_NSComboBox",
        "_OBJC_METACLASS_$_NSComboBox",
        "_OBJC_CLASS_$_NSProgressIndicator",
        "_OBJC_METACLASS_$_NSProgressIndicator",
        "_OBJC_CLASS_$_NSSlider",
        "_OBJC_METACLASS_$_NSSlider",
        "_OBJC_CLASS_$_NSSplitView",
        "_OBJC_METACLASS_$_NSSplitView",
        "_OBJC_CLASS_$_NSButtonCell",
        "_OBJC_METACLASS_$_NSButtonCell",
        "_OBJC_CLASS_$_NSStepperCell",
        "_OBJC_METACLASS_$_NSStepperCell",
    ] {
        assert!(res.resolve(None, sym).is_some(), "missing symbol {sym}");
    }

    let ns_class_from_str: extern "C" fn(*const c_void) -> *mut c_void =
        unsafe { resolve_fn(&res, "_NSClassFromString") };
    let objc_lookup: extern "C" fn(*const c_char) -> *mut c_void =
        unsafe { resolve_fn(&res, "_objc_lookUpClass") };
    let class_get_super: extern "C" fn(*const c_void) -> *const c_void =
        unsafe { resolve_fn(&res, "_class_getSuperclass") };
    let alloc_class_pair: extern "C" fn(*const c_void, *const c_char, usize) -> *mut c_void =
        unsafe { resolve_fn(&res, "_objc_allocateClassPair") };
    let reg_class_pair: extern "C" fn(*mut c_void) =
        unsafe { resolve_fn(&res, "_objc_registerClassPair") };
    let class_add_method: extern "C" fn(
        *mut c_void,
        *const c_char,
        *const c_void,
        *const c_char,
    ) -> u8 = unsafe { resolve_fn(&res, "_class_addMethod") };
    let sel_reg: extern "C" fn(*const c_char) -> *const c_char =
        unsafe { resolve_fn(&res, "_sel_registerName") };
    let is_kind_of: extern "C" fn(*const c_void, *const c_void) -> u8 =
        unsafe { resolve_fn(&res, "_objc_opt_isKindOfClass") };
    let cf_release: extern "C" fn(*const c_void) = unsafe { resolve_fn(&res, "_CFRelease") };

    let msg_id_0: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
        unsafe { resolve_fn(&res, "_objc_msgSend") };
    let msg_usize_0: extern "C" fn(*mut c_void, *const c_char) -> usize =
        unsafe { resolve_fn(&res, "_objc_msgSend") };
    let msg_u8_1: extern "C" fn(*mut c_void, *const c_char, *const c_void) -> u8 =
        unsafe { resolve_fn(&res, "_objc_msgSend") };
    let msg_set_hidden: extern "C" fn(*mut c_void, *const c_char, u8) =
        unsafe { resolve_fn(&res, "_objc_msgSend") };
    let msg_is_hidden: extern "C" fn(*mut c_void, *const c_char) -> u8 =
        unsafe { resolve_fn(&res, "_objc_msgSend") };

    // NSClassFromString resolves all AppKit classes
    for name in [
        "NSBox",
        "NSControl",
        "NSComboBox",
        "NSProgressIndicator",
        "NSSlider",
        "NSSplitView",
        "NSButtonCell",
        "NSStepperCell",
    ] {
        let cf_name = make_cf_string(&res, name);
        let cls = ns_class_from_str(cf_name);
        cf_release(cf_name);
        assert!(!cls.is_null(), "NSClassFromString({name}) returned null");
    }

    // Superclass hierarchy checks
    let cls_view = objc_lookup(c"NSView".as_ptr());
    let cls_ctrl = objc_lookup(c"NSControl".as_ptr());
    let cls_box = objc_lookup(c"NSBox".as_ptr());
    let cls_slider = objc_lookup(c"NSSlider".as_ptr());
    let cls_combo = objc_lookup(c"NSComboBox".as_ptr());
    let cls_prog = objc_lookup(c"NSProgressIndicator".as_ptr());
    let cls_split = objc_lookup(c"NSSplitView".as_ptr());

    assert_eq!(class_get_super(cls_ctrl), cls_view);
    assert_eq!(class_get_super(cls_box), cls_view);
    assert_eq!(class_get_super(cls_prog), cls_view);
    assert_eq!(class_get_super(cls_split), cls_view);
    assert_eq!(class_get_super(cls_slider), cls_ctrl);
    assert_eq!(class_get_super(cls_combo), cls_ctrl);

    // Runtime subclassing of NSBox via objc_allocateClassPair + objc_registerClassPair
    let sub_name = c"MacrunTestDarkBox";
    let sub_cls = alloc_class_pair(cls_box, sub_name.as_ptr(), 0);
    assert!(!sub_cls.is_null());

    let sel_ping = sel_reg(c"darkBoxPing".as_ptr());
    assert_eq!(
        class_add_method(
            sub_cls,
            sel_ping,
            custom_subbox_ping as *const c_void,
            c"Q@:".as_ptr(),
        ),
        1
    );
    reg_class_pair(sub_cls);

    let cf_sub = make_cf_string(&res, "MacrunTestDarkBox");
    assert_eq!(ns_class_from_str(cf_sub), sub_cls);
    cf_release(cf_sub);

    let alloc_sel = sel_reg(c"alloc".as_ptr());
    let init_sel = sel_reg(c"init".as_ptr());
    let inst = msg_id_0(msg_id_0(sub_cls, alloc_sel), init_sel);
    assert!(!inst.is_null());
    assert_eq!(is_kind_of(inst, sub_cls), 1);
    assert_eq!(is_kind_of(inst, cls_box), 1);
    assert_eq!(is_kind_of(inst, cls_view), 1);
    assert_eq!(msg_usize_0(inst, sel_ping), 0xB0C5_0042);

    // Inherited NSView selector dispatch across runtime subclass
    let set_hidden_sel = sel_reg(c"setHidden:".as_ptr());
    let is_hidden_sel = sel_reg(c"isHidden".as_ptr());
    msg_set_hidden(inst, set_hidden_sel, 1);
    assert_eq!(msg_is_hidden(inst, is_hidden_sel), 1);
    assert_eq!(msg_u8_1(inst, sel_reg(c"isKindOfClass:".as_ptr()), cls_view), 1);

    // [NSFont systemFontOfSize:weight:]
    let cls_font = objc_lookup(c"NSFont".as_ptr());
    let msg_font_weight: extern "C" fn(*mut c_void, *const c_char, f64, f64) -> *mut c_void =
        unsafe { resolve_fn(&res, "_objc_msgSend") };
    let msg_f64_0: extern "C" fn(*mut c_void, *const c_char) -> f64 =
        unsafe { resolve_fn(&res, "_objc_msgSend") };
    let font = msg_font_weight(cls_font, sel_reg(c"systemFontOfSize:weight:".as_ptr()), 15.0, 0.4);
    assert!(!font.is_null());
    let pt_size = msg_f64_0(font, sel_reg(c"pointSize".as_ptr()));
    assert!((pt_size - 15.0).abs() < 0.01, "pointSize={pt_size}");

    // [NSImage initWithIconRef:]
    let get_icon_ref: extern "C" fn(i16, u32, u32, *mut *mut c_void) -> c_int =
        unsafe { resolve_fn(&res, "_GetIconRef") };
    let release_icon_ref: extern "C" fn(*mut c_void) -> c_int =
        unsafe { resolve_fn(&res, "_ReleaseIconRef") };
    let mut icon_ref: *mut c_void = core::ptr::null_mut();
    assert_eq!(get_icon_ref(0, 0x6d61_6373, 0x6170_706c, &raw mut icon_ref), 0);

    let cls_image = objc_lookup(c"NSImage".as_ptr());
    let msg_init_icon: extern "C" fn(*mut c_void, *const c_char, *const c_void) -> *mut c_void =
        unsafe { resolve_fn(&res, "_objc_msgSend") };
    let msg_size_0: extern "C" fn(*mut c_void, *const c_char) -> CGSize =
        unsafe { resolve_fn(&res, "_objc_msgSend") };
    let raw_img = msg_id_0(cls_image, alloc_sel);
    let img = msg_init_icon(raw_img, sel_reg(c"initWithIconRef:".as_ptr()), icon_ref);
    assert!(!img.is_null());
    let img_sz = msg_size_0(img, sel_reg(c"size".as_ptr()));
    assert!(img_sz.width > 0.0 && img_sz.height > 0.0);
    assert_eq!(release_icon_ref(icon_ref), 0);
}

// ============================================================================
// M3: Accessibility, Foundation & GSSAPI
// ============================================================================

#[test]
fn accessibility_foundation_and_gssapi_symbols_resolve_and_execute() {
    let res = LibSystemResolver::new();

    // Accessibility + AppKit CFString constants
    let expected_constants = [
        ("_NSAccessibilityApplicationRole", "AXApplication"),
        ("_NSAccessibilityButtonRole", "AXButton"),
        ("_NSAccessibilityCheckBoxRole", "AXCheckBox"),
        ("_NSAccessibilityComboBoxRole", "AXComboBox"),
        ("_NSAccessibilityProgressIndicatorRole", "AXProgressIndicator"),
        ("_NSAccessibilitySliderRole", "AXSlider"),
        ("_NSAccessibilityStaticTextRole", "AXStaticText"),
        ("_NSAccessibilityTextFieldRole", "AXTextField"),
        ("_NSAccessibilityWindowRole", "AXWindow"),
        ("_NSAccessibilityValueAttribute", "AXValue"),
        ("_NSAccessibilityChildrenAttribute", "AXChildren"),
        ("_NSAccessibilityFocusedAttribute", "AXFocused"),
        ("_NSAccessibilityPressAction", "AXPress"),
        ("_NSAccessibilityFocusedUIElementChangedNotification", "AXFocusedUIElementChanged"),
        ("_NSAccessibilityValueChangedNotification", "AXValueChanged"),
        ("_NSImageNameApplicationIcon", "NSApplicationIcon"),
        ("_NSPasteboardTypeTIFF", "public.tiff"),
        ("_NSObliquenessAttributeName", "NSObliqueness"),
        ("_NSModalPanelRunLoopMode", "NSModalPanelRunLoopMode"),
    ];
    for (sym, expected) in expected_constants {
        let cell_addr = res
            .resolve(None, sym)
            .unwrap_or_else(|| panic!("missing CFString constant {sym}"));
        let cf_ptr = unsafe { *(cell_addr as *const *const c_void) };
        assert!(!cf_ptr.is_null(), "{sym} cell pointed to null");
        assert_eq!(
            unsafe { read_cf_string_via_resolver(&res, cf_ptr) }.as_deref(),
            Some(expected),
            "constant mismatch for {sym}"
        );
    }

    // Accessibility functions
    let post_notif: extern "C" fn(*const c_void, *const c_void) =
        unsafe { resolve_fn(&res, "_NSAccessibilityPostNotification") };
    let role_desc: extern "C" fn(*const c_void, *const c_void) -> *const c_void =
        unsafe { resolve_fn(&res, "_NSAccessibilityRoleDescription") };
    let unignored_anc: extern "C" fn(*const c_void) -> *const c_void =
        unsafe { resolve_fn(&res, "_NSAccessibilityUnignoredAncestor") };
    let unignored_children: extern "C" fn(*const c_void) -> *const c_void =
        unsafe { resolve_fn(&res, "_NSAccessibilityUnignoredChildren") };
    let unignored_only: extern "C" fn(*const c_void) -> *const c_void =
        unsafe { resolve_fn(&res, "_NSAccessibilityUnignoredChildrenForOnlyChild") };
    let hfs_type: extern "C" fn(u32) -> *const c_void =
        unsafe { resolve_fn(&res, "_NSFileTypeForHFSTypeCode") };
    let intersect_range: extern "C" fn(NsRange, NsRange) -> NsRange =
        unsafe { resolve_fn(&res, "_NSIntersectionRange") };
    let cf_arr_count: extern "C" fn(*const c_void) -> isize =
        unsafe { resolve_fn(&res, "_CFArrayGetCount") };
    let cf_release: extern "C" fn(*const c_void) = unsafe { resolve_fn(&res, "_CFRelease") };

    let btn_role = make_cf_string(&res, "AXButton");
    post_notif(core::ptr::null(), btn_role);
    let desc = role_desc(btn_role, core::ptr::null());
    assert_eq!(
        unsafe { read_cf_string_via_resolver(&res, desc) }.as_deref(),
        Some("button")
    );
    assert_eq!(unignored_anc(btn_role), btn_role);
    let only_arr = unignored_only(btn_role);
    assert_eq!(cf_arr_count(only_arr), 1);
    let empty_arr = unignored_children(core::ptr::null());
    assert_eq!(cf_arr_count(empty_arr), 0);
    cf_release(btn_role);

    let hfs_str = hfs_type(0x5445_5854); // 'TEXT'
    assert_eq!(
        unsafe { read_cf_string_via_resolver(&res, hfs_str) }.as_deref(),
        Some("'TEXT'")
    );

    assert_eq!(
        intersect_range(
            NsRange { location: 10, length: 8 },
            NsRange { location: 14, length: 10 },
        ),
        NsRange { location: 14, length: 4 }
    );
    assert_eq!(
        intersect_range(
            NsRange { location: 0, length: 3 },
            NsRange { location: 5, length: 3 },
        ),
        NsRange { location: 0, length: 0 }
    );

    // GSSAPI
    let gss_empty: extern "C" fn(*mut u32, *mut *mut c_void) -> u32 =
        unsafe { resolve_fn(&res, "_gss_create_empty_oid_set") };
    let gss_add: extern "C" fn(*mut u32, *const GssOidDesc, *mut *mut c_void) -> u32 =
        unsafe { resolve_fn(&res, "_gss_add_oid_set_member") };
    let gss_release: extern "C" fn(*mut u32, *mut *mut c_void) -> u32 =
        unsafe { resolve_fn(&res, "_gss_release_oid_set") };
    let gss_inquire: extern "C" fn(
        *mut u32,
        *const c_void,
        *mut *mut c_void,
        *mut u32,
        *mut u32,
        *mut *mut c_void,
    ) -> u32 = unsafe { resolve_fn(&res, "_gss_inquire_cred") };
    let gss_display: extern "C" fn(*mut u32, *const c_void, *mut c_void, *mut *mut c_void) -> u32 =
        unsafe { resolve_fn(&res, "_gss_display_name") };

    let mut minor: u32 = 42;
    let mut set: *mut c_void = core::ptr::null_mut();
    assert_eq!(gss_empty(&raw mut minor, &raw mut set), 0);
    assert_eq!(minor, 0);
    assert!(!set.is_null());

    let mut oid_bytes = [0x2au8, 0x86, 0x48, 0x86];
    let oid = GssOidDesc {
        length: oid_bytes.len() as u32,
        elements: oid_bytes.as_mut_ptr() as *mut c_void,
    };
    assert_eq!(gss_add(&raw mut minor, &raw const oid, &raw mut set), 0);
    unsafe {
        let desc = &*(set as *const GssOidSetDesc);
        assert_eq!(desc.count, 1);
    }
    assert_eq!(gss_release(&raw mut minor, &raw mut set), 0);
    assert!(set.is_null());

    assert_ne!(
        gss_inquire(
            &raw mut minor,
            core::ptr::null(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        ),
        0
    );
    assert_ne!(
        gss_display(
            &raw mut minor,
            core::ptr::null(),
            core::ptr::null_mut(),
            core::ptr::null_mut(),
        ),
        0
    );

    let _unused: HashMap<String, usize> = HashMap::new();
}
