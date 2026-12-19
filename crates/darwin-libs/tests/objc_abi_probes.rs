use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::sync::atomic::{AtomicUsize, Ordering};

use darwin_dyld::SymbolResolver;
use darwin_gui::coregraphics::{CGPoint, CGRect, CGSize};
use darwin_libs::LibSystemResolver;

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct NsRange {
    location: usize,
    length: usize,
}

#[repr(C)]
struct MachOObjcSuper {
    receiver: *mut c_void,
    current_class: *const c_void,
}

#[repr(C)]
struct CfConstantString {
    isa: *const c_void,
    flags: usize,
    data: *const c_char,
    len: usize,
}

unsafe fn resolve_fn<T: Copy>(res: &LibSystemResolver, sym: &str) -> T {
    let addr = res
        .resolve(None, sym)
        .unwrap_or_else(|| panic!("expected symbol {sym} to resolve"));
    assert_ne!(addr, 0, "symbol {sym} resolved to 0");
    unsafe { core::mem::transmute_copy(&addr) }
}

fn make_cf_string(res: &LibSystemResolver, s: &str) -> *mut c_void {
    let create: extern "C" fn(*const c_void, *const c_char, u32) -> *mut c_void =
        unsafe { resolve_fn(res, "_CFStringCreateWithCString") };
    let cs = CString::new(s).unwrap();
    let ptr = create(core::ptr::null(), cs.as_ptr(), K_CF_STRING_ENCODING_UTF8);
    assert!(!ptr.is_null());
    ptr
}

fn read_cf_str(res: &LibSystemResolver, ptr: *const c_void) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let get_cstr: extern "C" fn(*const c_void, *mut c_char, isize, u32) -> u8 =
        unsafe { resolve_fn(res, "_CFStringGetCString") };
    let mut buf = [0u8; 512];
    if get_cstr(
        ptr,
        buf.as_mut_ptr() as *mut c_char,
        buf.len() as isize,
        K_CF_STRING_ENCODING_UTF8,
    ) != 0
    {
        Some(
            unsafe { CStr::from_ptr(buf.as_ptr() as *const c_char) }
                .to_string_lossy()
                .into_owned(),
        )
    } else {
        None
    }
}

static SUPER_INIT_BOX_CLS: AtomicUsize = AtomicUsize::new(0);
static SUPER_MID_SUB_CLS: AtomicUsize = AtomicUsize::new(0);
static SUPER_LEAF_SUB_CLS: AtomicUsize = AtomicUsize::new(0);
static MSG_SEND_SUPER2_ADDR: AtomicUsize = AtomicUsize::new(0);
static SEL_INIT_WITH_FRAME: AtomicUsize = AtomicUsize::new(0);
static SEL_MID_VALUE: AtomicUsize = AtomicUsize::new(0);

extern "C" fn qdark_box_init_with_frame(
    self_obj: *mut c_void,
    _sel: *const c_char,
    frame: CGRect,
) -> *mut c_void {
    let sup = MachOObjcSuper {
        receiver: self_obj,
        current_class: SUPER_INIT_BOX_CLS.load(Ordering::Acquire) as *const c_void,
    };
    let send_super2: extern "C" fn(*const MachOObjcSuper, usize, CGRect) -> *mut c_void =
        unsafe { core::mem::transmute(MSG_SEND_SUPER2_ADDR.load(Ordering::Acquire)) };
    send_super2(
        &raw const sup,
        SEL_INIT_WITH_FRAME.load(Ordering::Acquire),
        frame,
    )
}

extern "C" fn sub1_compute(self_obj: *mut c_void, _sel: *const c_char, x: usize) -> usize {
    if self_obj.is_null() {
        0
    } else {
        x + 100
    }
}

extern "C" fn sub2_compute(self_obj: *mut c_void, _sel: *const c_char, x: usize) -> usize {
    let sup = MachOObjcSuper {
        receiver: self_obj,
        current_class: SUPER_LEAF_SUB_CLS.load(Ordering::Acquire) as *const c_void,
    };
    let send_super2: extern "C" fn(*const MachOObjcSuper, usize, usize) -> usize =
        unsafe { core::mem::transmute(MSG_SEND_SUPER2_ADDR.load(Ordering::Acquire)) };
    let base = send_super2(&raw const sup, SEL_MID_VALUE.load(Ordering::Acquire), x);
    base + 23
}

extern "C" fn prog_custom_flag(_self_obj: *mut c_void, _sel: *const c_char) -> usize {
    0x1357_2468
}

extern "C" fn split_is_vertical(_self_obj: *mut c_void, _sel: *const c_char) -> u8 {
    1
}

extern "C" fn box_class_badge(_cls_obj: *mut c_void, _sel: *const c_char) -> usize {
    0xCAFE_B055
}

#[test]
fn probe_objc_subclassing_qt_patterns_and_msgsendsuper2_abi() {
    let res = LibSystemResolver::new();

    let objc_lookup: extern "C" fn(*const c_char) -> *mut c_void =
        unsafe { resolve_fn(&res, "_objc_lookUpClass") };
    let ns_class_from_str: extern "C" fn(*const c_void) -> *mut c_void =
        unsafe { resolve_fn(&res, "_NSClassFromString") };
    let alloc_pair: extern "C" fn(*const c_void, *const c_char, usize) -> *mut c_void =
        unsafe { resolve_fn(&res, "_objc_allocateClassPair") };
    let reg_pair: extern "C" fn(*mut c_void) =
        unsafe { resolve_fn(&res, "_objc_registerClassPair") };
    let class_add_method: extern "C" fn(
        *mut c_void,
        *const c_char,
        *const c_void,
        *const c_char,
    ) -> u8 = unsafe { resolve_fn(&res, "_class_addMethod") };
    let object_get_class: extern "C" fn(*const c_void) -> *mut c_void =
        unsafe { resolve_fn(&res, "_object_getClass") };
    let class_get_super: extern "C" fn(*const c_void) -> *const c_void =
        unsafe { resolve_fn(&res, "_class_getSuperclass") };
    let sel_reg: extern "C" fn(*const c_char) -> *const c_char =
        unsafe { resolve_fn(&res, "_sel_registerName") };
    let is_kind_of: extern "C" fn(*const c_void, *const c_void) -> c_int =
        unsafe { resolve_fn(&res, "_objc_opt_isKindOfClass") };
    let cf_release: extern "C" fn(*const c_void) = unsafe { resolve_fn(&res, "_CFRelease") };

    let msg_send_addr = res.resolve(None, "_objc_msgSend").unwrap();
    let msg_send_super2_addr = res.resolve(None, "_objc_msgSendSuper2").unwrap();
    let msg_send_stret_addr = res.resolve(None, "_objc_msgSend_stret").unwrap();
    MSG_SEND_SUPER2_ADDR.store(msg_send_super2_addr, Ordering::Release);

    let msg_id_0: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
        unsafe { core::mem::transmute(msg_send_addr) };
    let msg_init_frame: extern "C" fn(*mut c_void, *const c_char, CGRect) -> *mut c_void =
        unsafe { core::mem::transmute(msg_send_addr) };
    let msg_usize_0: extern "C" fn(*mut c_void, *const c_char) -> usize =
        unsafe { core::mem::transmute(msg_send_addr) };
    let msg_usize_1: extern "C" fn(*mut c_void, *const c_char, usize) -> usize =
        unsafe { core::mem::transmute(msg_send_addr) };
    let msg_u8_0: extern "C" fn(*mut c_void, *const c_char) -> u8 =
        unsafe { core::mem::transmute(msg_send_addr) };
    let msg_u8_1: extern "C" fn(*mut c_void, *const c_char, *const c_void) -> u8 =
        unsafe { core::mem::transmute(msg_send_addr) };
    let msg_set_u8: extern "C" fn(*mut c_void, *const c_char, u8) =
        unsafe { core::mem::transmute(msg_send_addr) };
    let msg_stret_rect: extern "C" fn(*mut CGRect, *mut c_void, *const c_char) -> *mut CGRect =
        unsafe { core::mem::transmute(msg_send_stret_addr) };

    let cls_nsobject = objc_lookup(c"NSObject".as_ptr());
    let cls_nsview = objc_lookup(c"NSView".as_ptr());
    let cls_nscontrol = objc_lookup(c"NSControl".as_ptr());
    let cls_nsbox = objc_lookup(c"NSBox".as_ptr());
    let cls_nsprog = objc_lookup(c"NSProgressIndicator".as_ptr());
    let cls_nssplit = objc_lookup(c"NSSplitView".as_ptr());
    for c in [
        cls_nsobject,
        cls_nsview,
        cls_nscontrol,
        cls_nsbox,
        cls_nsprog,
        cls_nssplit,
    ] {
        assert!(!c.is_null());
    }

    let sel_alloc = sel_reg(c"alloc".as_ptr());
    let sel_init = sel_reg(c"init".as_ptr());
    let sel_init_frame = sel_reg(c"initWithFrame:".as_ptr());
    let sel_is_kind = sel_reg(c"isKindOfClass:".as_ptr());
    let sel_frame = sel_reg(c"frame".as_ptr());
    let sel_set_hidden = sel_reg(c"setHidden:".as_ptr());
    let sel_is_hidden = sel_reg(c"isHidden".as_ptr());
    SEL_INIT_WITH_FRAME.store(sel_init_frame as usize, Ordering::Release);

    // 1. QDarkNSBox pattern: subclass NSBox, override initWithFrame: calling objc_msgSendSuper2
    let dark_box_cls = alloc_pair(cls_nsbox, c"ProbeQDarkNSBox".as_ptr(), 0);
    assert!(!dark_box_cls.is_null());
    SUPER_INIT_BOX_CLS.store(dark_box_cls as usize, Ordering::Release);
    assert_eq!(
        class_add_method(
            dark_box_cls,
            sel_init_frame,
            qdark_box_init_with_frame as *const c_void,
            c"@64@0:8{CGRect={CGPoint=dd}{CGSize=dd}}16".as_ptr(),
        ),
        1
    );
    let dark_box_meta = object_get_class(dark_box_cls);
    let sel_badge = sel_reg(c"probeBoxBadge".as_ptr());
    assert_eq!(
        class_add_method(
            dark_box_meta,
            sel_badge,
            box_class_badge as *const c_void,
            c"Q@:".as_ptr(),
        ),
        1
    );
    reg_pair(dark_box_cls);

    let cf_dark = make_cf_string(&res, "ProbeQDarkNSBox");
    assert_eq!(ns_class_from_str(cf_dark), dark_box_cls);
    cf_release(cf_dark);
    assert_eq!(msg_usize_0(dark_box_cls, sel_badge), 0xCAFE_B055);

    let box_rect = CGRect {
        origin: CGPoint { x: 12.0, y: 24.0 },
        size: CGSize {
            width: 320.0,
            height: 180.0,
        },
    };
    let box_inst = msg_init_frame(msg_id_0(dark_box_cls, sel_alloc), sel_init_frame, box_rect);
    assert_eq!(box_inst, box_inst);
    assert!(!box_inst.is_null());

    // Verify objc_msgSendSuper2 passed the 32-byte stack CGRect intact to NSView/NSBox initWithFrame:
    let mut got_rect = CGRect::default();
    msg_stret_rect(&raw mut got_rect, box_inst, sel_frame);
    assert!(
        (got_rect.origin.x - 12.0).abs() < 1e-6
            && (got_rect.origin.y - 24.0).abs() < 1e-6
            && (got_rect.size.width - 320.0).abs() < 1e-6
            && (got_rect.size.height - 180.0).abs() < 1e-6,
        "initWithFrame: via objc_msgSendSuper2 did not preserve frame: {got_rect:?}"
    );

    // isKindOfClass: positive and negative hierarchy checks for ProbeQDarkNSBox
    assert_eq!(is_kind_of(box_inst, dark_box_cls), 1);
    assert_eq!(is_kind_of(box_inst, cls_nsbox), 1);
    assert_eq!(is_kind_of(box_inst, cls_nsview), 1);
    assert_eq!(is_kind_of(box_inst, cls_nsobject), 1);
    assert_eq!(is_kind_of(box_inst, cls_nscontrol), 0);
    assert_eq!(is_kind_of(box_inst, cls_nsprog), 0);
    assert_eq!(is_kind_of(box_inst, cls_nssplit), 0);
    assert_eq!(msg_u8_1(box_inst, sel_is_kind, cls_nsbox), 1);
    assert_eq!(msg_u8_1(box_inst, sel_is_kind, cls_nsview), 1);
    assert_eq!(msg_u8_1(box_inst, sel_is_kind, cls_nscontrol), 0);

    // 2. QIndeterminateProgressIndicator pattern
    let prog_cls = alloc_pair(
        cls_nsprog,
        c"ProbeQIndeterminateProgressIndicator".as_ptr(),
        0,
    );
    let sel_prog_flag = sel_reg(c"probeProgFlag".as_ptr());
    assert_eq!(
        class_add_method(
            prog_cls,
            sel_prog_flag,
            prog_custom_flag as *const c_void,
            c"Q@:".as_ptr(),
        ),
        1
    );
    reg_pair(prog_cls);
    let cf_prog = make_cf_string(&res, "ProbeQIndeterminateProgressIndicator");
    assert_eq!(ns_class_from_str(cf_prog), prog_cls);
    cf_release(cf_prog);

    let prog_inst = msg_id_0(msg_id_0(prog_cls, sel_alloc), sel_init);
    assert!(!prog_inst.is_null());
    assert_eq!(msg_usize_0(prog_inst, sel_prog_flag), 0x1357_2468);
    assert_eq!(is_kind_of(prog_inst, cls_nsprog), 1);
    assert_eq!(is_kind_of(prog_inst, cls_nsview), 1);
    assert_eq!(is_kind_of(prog_inst, cls_nsobject), 1);
    assert_eq!(is_kind_of(prog_inst, cls_nsbox), 0);
    assert_eq!(is_kind_of(prog_inst, cls_nscontrol), 0);
    msg_set_u8(prog_inst, sel_set_hidden, 1);
    assert_eq!(msg_u8_0(prog_inst, sel_is_hidden), 1);

    // 3. QVerticalSplitView pattern
    let split_cls = alloc_pair(cls_nssplit, c"ProbeQVerticalSplitView".as_ptr(), 0);
    let sel_is_vert = sel_reg(c"isVertical".as_ptr());
    assert_eq!(
        class_add_method(
            split_cls,
            sel_is_vert,
            split_is_vertical as *const c_void,
            c"c@:".as_ptr(),
        ),
        1
    );
    reg_pair(split_cls);
    let cf_split = make_cf_string(&res, "ProbeQVerticalSplitView");
    assert_eq!(ns_class_from_str(cf_split), split_cls);
    cf_release(cf_split);

    let split_inst = msg_id_0(msg_id_0(split_cls, sel_alloc), sel_init);
    assert!(!split_inst.is_null());
    assert_eq!(msg_u8_0(split_inst, sel_is_vert), 1);
    assert_eq!(is_kind_of(split_inst, cls_nssplit), 1);
    assert_eq!(is_kind_of(split_inst, cls_nsview), 1);
    assert_eq!(is_kind_of(split_inst, cls_nscontrol), 0);

    // 4. Two-level dynamic subclassing + objc_msgSendSuper2 to dynamic IMP + nil receiver safety
    let sub1 = alloc_pair(cls_nscontrol, c"ProbeMidControl".as_ptr(), 0);
    let sel_compute = sel_reg(c"probeCompute:".as_ptr());
    SEL_MID_VALUE.store(sel_compute as usize, Ordering::Release);
    SUPER_MID_SUB_CLS.store(sub1 as usize, Ordering::Release);
    assert_eq!(
        class_add_method(
            sub1,
            sel_compute,
            sub1_compute as *const c_void,
            c"Q@:Q".as_ptr(),
        ),
        1
    );
    reg_pair(sub1);

    let sub2 = alloc_pair(sub1, c"ProbeLeafControl".as_ptr(), 0);
    SUPER_LEAF_SUB_CLS.store(sub2 as usize, Ordering::Release);
    assert_eq!(
        class_add_method(
            sub2,
            sel_compute,
            sub2_compute as *const c_void,
            c"Q@:Q".as_ptr(),
        ),
        1
    );
    reg_pair(sub2);

    let leaf_inst = msg_id_0(msg_id_0(sub2, sel_alloc), sel_init);
    assert_eq!(msg_usize_1(leaf_inst, sel_compute, 7), 130);
    assert_eq!(is_kind_of(leaf_inst, sub2), 1);
    assert_eq!(is_kind_of(leaf_inst, sub1), 1);
    assert_eq!(is_kind_of(leaf_inst, cls_nscontrol), 1);
    assert_eq!(is_kind_of(leaf_inst, cls_nsview), 1);
    assert_eq!(is_kind_of(leaf_inst, cls_nsbox), 0);
    assert_eq!(class_get_super(sub2), sub1);
    assert_eq!(class_get_super(sub1), cls_nscontrol);

    // Nil receiver in objc_msgSendSuper2 must safely return 0
    let nil_sup = MachOObjcSuper {
        receiver: core::ptr::null_mut(),
        current_class: sub2,
    };
    let send_super2_usize: extern "C" fn(*const MachOObjcSuper, *const c_char, usize) -> usize =
        unsafe { core::mem::transmute(msg_send_super2_addr) };
    assert_eq!(send_super2_usize(&raw const nil_sup, sel_compute, 99), 0);
}

#[test]
fn probe_nsfont_ctfont_toll_free_bridging_and_retain_release() {
    let res = LibSystemResolver::new();

    let objc_lookup: extern "C" fn(*const c_char) -> *mut c_void =
        unsafe { resolve_fn(&res, "_objc_lookUpClass") };
    let sel_reg: extern "C" fn(*const c_char) -> *const c_char =
        unsafe { resolve_fn(&res, "_sel_registerName") };
    let is_kind_of: extern "C" fn(*const c_void, *const c_void) -> c_int =
        unsafe { resolve_fn(&res, "_objc_opt_isKindOfClass") };
    let objc_retain: extern "C" fn(*mut c_void) -> *mut c_void =
        unsafe { resolve_fn(&res, "_objc_retain") };
    let objc_release: extern "C" fn(*mut c_void) =
        unsafe { resolve_fn(&res, "_objc_release") };
    let cf_retain: extern "C" fn(*mut c_void) -> *mut c_void =
        unsafe { resolve_fn(&res, "_CFRetain") };
    let cf_release: extern "C" fn(*mut c_void) =
        unsafe { resolve_fn(&res, "_CFRelease") };
    let ct_font_create_with_name: extern "C" fn(*const c_void, f64, *const c_void) -> *mut c_void =
        unsafe { resolve_fn(&res, "_CTFontCreateWithName") };
    let ct_font_create_ui: extern "C" fn(u32, f64, *const c_void) -> *mut c_void =
        unsafe { resolve_fn(&res, "_CTFontCreateUIFontForLanguage") };
    let ct_font_get_size: extern "C" fn(*const c_void) -> f64 =
        unsafe { resolve_fn(&res, "_CTFontGetSize") };

    let msg_send_addr = res.resolve(None, "_objc_msgSend").unwrap();
    let msg_font_f64: extern "C" fn(*mut c_void, *const c_char, f64) -> *mut c_void =
        unsafe { core::mem::transmute(msg_send_addr) };
    let msg_font_name_f64: extern "C" fn(*mut c_void, *const c_char, *const c_void, f64) -> *mut c_void =
        unsafe { core::mem::transmute(msg_send_addr) };
    let msg_f64_0: extern "C" fn(*mut c_void, *const c_char) -> f64 =
        unsafe { core::mem::transmute(msg_send_addr) };
    let msg_id_0: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
        unsafe { core::mem::transmute(msg_send_addr) };
    let msg_void_0: extern "C" fn(*mut c_void, *const c_char) =
        unsafe { core::mem::transmute(msg_send_addr) };

    let cls_nsfont = objc_lookup(c"NSFont".as_ptr());
    assert!(!cls_nsfont.is_null());
    let sel_point_size = sel_reg(c"pointSize".as_ptr());
    let sel_retain = sel_reg(c"retain".as_ptr());
    let sel_release = sel_reg(c"release".as_ptr());
    let sel_class = sel_reg(c"class".as_ptr());

    // 1. NSFont -> CTFontGetSize + CFRetain/CFRelease + objc retain/release
    let ns_sys = msg_font_f64(cls_nsfont, sel_reg(c"systemFontOfSize:".as_ptr()), 16.5);
    assert!(!ns_sys.is_null());
    assert_eq!(is_kind_of(ns_sys, cls_nsfont), 1);
    assert!((ct_font_get_size(ns_sys) - 16.5).abs() < 1e-6);
    assert!((msg_f64_0(ns_sys, sel_point_size) - 16.5).abs() < 1e-6);

    assert_eq!(cf_retain(ns_sys), ns_sys);
    assert_eq!(objc_retain(ns_sys), ns_sys);
    assert_eq!(msg_id_0(ns_sys, sel_retain), ns_sys);
    msg_void_0(ns_sys, sel_release);
    objc_release(ns_sys);
    cf_release(ns_sys);
    assert!((ct_font_get_size(ns_sys) - 16.5).abs() < 1e-6);

    let cf_helv = make_cf_string(&res, "Helvetica");
    let ns_named = msg_font_name_f64(
        cls_nsfont,
        sel_reg(c"fontWithName:size:".as_ptr()),
        cf_helv,
        21.25,
    );
    assert!(!ns_named.is_null());
    assert!((ct_font_get_size(ns_named) - 21.25).abs() < 1e-6);
    cf_release(cf_helv);

    // 2. CTFontRef -> [ct_font pointSize], [ct_font isKindOfClass:NSFont], [ct_font class], retain/release
    let cf_adwaita = make_cf_string(&res, "Adwaita Sans");
    let ct_font = ct_font_create_with_name(cf_adwaita, 19.75, core::ptr::null());
    assert!(!ct_font.is_null());
    assert_eq!(is_kind_of(ct_font, cls_nsfont), 1);
    assert_eq!(msg_id_0(ct_font, sel_class), cls_nsfont);
    assert!((msg_f64_0(ct_font, sel_point_size) - 19.75).abs() < 1e-6);
    assert!((ct_font_get_size(ct_font) - 19.75).abs() < 1e-6);

    assert_eq!(msg_id_0(ct_font, sel_retain), ct_font);
    assert_eq!(cf_retain(ct_font), ct_font);
    assert_eq!(objc_retain(ct_font), ct_font);
    objc_release(ct_font);
    msg_void_0(ct_font, sel_release);
    cf_release(ct_font);
    cf_release(cf_adwaita);

    let ui_font = ct_font_create_ui(0, 14.0, core::ptr::null());
    assert!(!ui_font.is_null());
    assert!((msg_f64_0(ui_font, sel_point_size) - 14.0).abs() < 1e-6);
    cf_release(ui_font);
}

#[test]
fn probe_ns_intersection_range_16_byte_struct_abi_and_boundaries() {
    let res = LibSystemResolver::new();
    let fn_addr = res.resolve(None, "_NSIntersectionRange").unwrap();
    let intersect: extern "C" fn(NsRange, NsRange) -> NsRange =
        unsafe { core::mem::transmute(fn_addr) };

    // Verify exact 16-byte SysV AMD64 return in RAX (location) and RDX (length) via asm
    let (rax_loc, rdx_len): (usize, usize);
    unsafe {
        core::arch::asm!(
            "call {f}",
            f = in(reg) fn_addr,
            in("rdi") 10usize,
            in("rsi") 15usize,
            in("rdx") 18usize,
            in("rcx") 20usize,
            lateout("rax") rax_loc,
            lateout("rdx") rdx_len,
            clobber_abi("C"),
        );
    }
    assert_eq!((rax_loc, rdx_len), (18, 7));

    // Boundary cases
    let cases = [
        (NsRange { location: 0, length: 10 }, NsRange { location: 0, length: 10 }, NsRange { location: 0, length: 10 }),
        (NsRange { location: 2, length: 10 }, NsRange { location: 5, length: 3 }, NsRange { location: 5, length: 3 }),
        (NsRange { location: 0, length: 5 }, NsRange { location: 5, length: 3 }, NsRange { location: 0, length: 0 }),
        (NsRange { location: 5, length: 0 }, NsRange { location: 0, length: 10 }, NsRange { location: 0, length: 0 }),
        (NsRange { location: 100, length: 5 }, NsRange { location: 10, length: 5 }, NsRange { location: 0, length: 0 }),
        (
            NsRange { location: usize::MAX - 5, length: 10 },
            NsRange { location: usize::MAX - 3, length: 10 },
            NsRange { location: usize::MAX - 3, length: 3 },
        ),
    ];
    for (r1, r2, exp) in cases {
        assert_eq!(intersect(r1, r2), exp, "mismatch for {r1:?} & {r2:?}");
        assert_eq!(intersect(r2, r1), exp, "commutativity mismatch for {r2:?} & {r1:?}");
    }
}

#[test]
fn probe_plot_icon_ref_in_context_valid_null_zero_and_edge_cases() {
    let res = LibSystemResolver::new();

    let get_icon_ref: extern "C" fn(i16, u32, u32, *mut *mut c_void) -> c_int =
        unsafe { resolve_fn(&res, "_GetIconRef") };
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

    let mut icon: *mut c_void = core::ptr::null_mut();
    assert_eq!(get_icon_ref(0, 0x4150_504c, 0x6765_6e72, &raw mut icon), 0);
    assert!(!icon.is_null());

    let rect = CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize { width: 24.0, height: 24.0 },
    };

    // Valid context with external pixel buffer draws pixels and honors 7-arg stack ABI
    let mut ext_buf = vec![0u8; 24 * 24 * 4];
    let ext_ctx = bmp_create(
        ext_buf.as_mut_ptr() as *mut c_void,
        24,
        24,
        8,
        24 * 4,
        core::ptr::null(),
        0,
    );
    assert!(!ext_ctx.is_null());
    assert_eq!(
        plot_icon_ref(ext_ctx, &raw const rect, 0, 0, core::ptr::null(), 0, icon),
        0
    );
    assert!(ext_buf.iter().any(|&b| b != 0));
    ctx_release(ext_ctx);

    // Valid context with owned buffer draws pixels
    let ctx = bmp_create(core::ptr::null_mut(), 24, 24, 8, 0, core::ptr::null(), 0);
    assert!(!ctx.is_null());
    assert_eq!(
        plot_icon_ref(ctx, &raw const rect, 0, 0, core::ptr::null(), 0, icon),
        0
    );
    let px = unsafe { core::slice::from_raw_parts(bmp_data(ctx), 24 * 24 * 4) };
    assert!(px.iter().any(|&b| b != 0));

    // Zero / negative / NaN rects on valid context must not panic or fail
    let zero_rect = CGRect::default();
    assert_eq!(
        plot_icon_ref(ctx, &raw const zero_rect, 0, 0, core::ptr::null(), 0, icon),
        0
    );
    let nan_rect = CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize { width: f64::NAN, height: -5.0 },
    };
    assert_eq!(
        plot_icon_ref(ctx, &raw const nan_rect, 0, 0, core::ptr::null(), 0, icon),
        0
    );
    ctx_release(ctx);

    // Null & zero/bogus-buffer contexts safely return 0 (noErr)
    assert_eq!(
        plot_icon_ref(core::ptr::null_mut(), &raw const rect, 0, 0, core::ptr::null(), 0, icon),
        0
    );
    assert_eq!(
        plot_icon_ref(0x1usize as *mut c_void, &raw const rect, 0, 0, core::ptr::null(), 0, icon),
        0
    );
    let mut zeroed_non_ctx = [0u64; 32];
    assert_eq!(
        plot_icon_ref(
            zeroed_non_ctx.as_mut_ptr() as *mut c_void,
            &raw const rect,
            0,
            0,
            core::ptr::null(),
            0,
            icon,
        ),
        0
    );

    // Null rect or null icon_ref returns paramErr (-50)
    assert_eq!(
        plot_icon_ref(core::ptr::null_mut(), core::ptr::null(), 0, 0, core::ptr::null(), 0, icon),
        -50
    );
    assert_eq!(
        plot_icon_ref(core::ptr::null_mut(), &raw const rect, 0, 0, core::ptr::null(), 0, core::ptr::null()),
        -50
    );

    // Released icon_ref returns invalidIconRefErr (-2580)
    assert_eq!(release_icon_ref(icon), 0);
    assert_eq!(
        plot_icon_ref(core::ptr::null_mut(), &raw const rect, 0, 0, core::ptr::null(), 0, icon),
        -2580
    );
}

#[test]
fn probe_cf_attributed_string_and_ct_line_empty_null_non_attr_edge_cases() {
    let res = LibSystemResolver::new();

    let cf_attr_create: extern "C" fn(*const c_void, *const c_void, *const c_void) -> *mut c_void =
        unsafe { resolve_fn(&res, "_CFAttributedStringCreate") };
    let cf_attr_get_str: extern "C" fn(*const c_void) -> *const c_void =
        unsafe { resolve_fn(&res, "_CFAttributedStringGetString") };
    let cf_attr_get_len: extern "C" fn(*const c_void) -> isize =
        unsafe { resolve_fn(&res, "_CFAttributedStringGetLength") };
    let cf_release: extern "C" fn(*const c_void) = unsafe { resolve_fn(&res, "_CFRelease") };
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

    let ctx = bmp_create(core::ptr::null_mut(), 120, 32, 8, 0, core::ptr::null(), 0);
    assert!(!ctx.is_null());

    // 1. CFAttributedStringCreate(NULL, NULL, NULL)
    let attr_null = cf_attr_create(core::ptr::null(), core::ptr::null(), core::ptr::null());
    assert!(!attr_null.is_null());
    assert_eq!(cf_attr_get_len(attr_null), 0);
    assert_eq!(read_cf_str(&res, cf_attr_get_str(attr_null)).as_deref(), Some(""));
    let line_null_attr = ct_line_create(attr_null);
    assert!(!line_null_attr.is_null());
    assert_eq!(ct_line_bounds(line_null_attr, core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut()), 0.0);
    assert_rect_zero(ct_line_bounds_opts(line_null_attr, 0));
    ct_line_draw(line_null_attr, ctx);
    ct_line_draw(line_null_attr, core::ptr::null_mut());
    cf_release(line_null_attr);
    cf_release(attr_null);

    // 2. CFAttributedStringCreate(NULL, empty CFString, NULL)
    let empty_str = make_cf_string(&res, "");
    let attr_empty = cf_attr_create(core::ptr::null(), empty_str, core::ptr::null());
    assert!(!attr_empty.is_null());
    assert_eq!(cf_attr_get_len(attr_empty), 0);
    let line_empty = ct_line_create(attr_empty);
    assert_eq!(ct_line_bounds(line_empty, core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut()), 0.0);
    assert_rect_zero(ct_line_bounds_opts(line_empty, 0));
    ct_line_draw(line_empty, ctx);
    cf_release(line_empty);
    cf_release(attr_empty);
    cf_release(empty_str);

    // 3. CTLineCreateWithAttributedString(NULL)
    let line_from_null = ct_line_create(core::ptr::null());
    assert!(!line_from_null.is_null());
    let (mut a, mut d, mut l) = (1.0f64, 1.0f64, 1.0f64);
    assert_eq!(ct_line_bounds(line_from_null, &raw mut a, &raw mut d, &raw mut l), 0.0);
    assert_rect_zero(ct_line_bounds_opts(line_from_null, 0));
    ct_line_draw(line_from_null, ctx);
    ct_line_draw(core::ptr::null(), ctx);
    assert_eq!(ct_line_bounds(core::ptr::null(), &raw mut a, &raw mut d, &raw mut l), 0.0);
    assert_eq!((a, d, l), (0.0, 0.0, 0.0));
    cf_release(line_from_null);

    // 4. CTLineCreateWithAttributedString with non-attributed plain CFStringRef (and CFSTR constant string!)
    let plain = make_cf_string(&res, "Plain");
    let line_plain = ct_line_create(plain);
    assert!(!line_plain.is_null());
    let w_plain = ct_line_bounds(line_plain, &raw mut a, &raw mut d, &raw mut l);
    assert!(w_plain > 5.0, "expected positive width for plain CFString, got {w_plain}");
    set_text_pos(ctx, 4.0, 10.0);
    ct_line_draw(line_plain, ctx);
    let pixels = unsafe { core::slice::from_raw_parts(bmp_data(ctx), 120 * 32 * 4) };
    assert!(pixels.iter().any(|&b| b != 0));
    cf_release(line_plain);
    cf_release(plain);

    // CFSTR Mach-O constant string layout passed directly to CTLineCreateWithAttributedString
    let cf_const_cls_ref = res.resolve(None, "___CFConstantStringClassReference").unwrap() as *const c_void;
    let cfstr = CfConstantString {
        isa: cf_const_cls_ref,
        flags: 0x07c8,
        data: c"Const".as_ptr(),
        len: 5,
    };
    let line_cfstr = ct_line_create((&raw const cfstr) as *const c_void);
    assert!(ct_line_bounds(line_cfstr, core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut()) > 5.0);
    cf_release(line_cfstr);

    // 5. CFAttributedStringCreate with NSFont attribute scales CTLine typographic bounds
    let cf_dict_create: extern "C" fn(
        *const c_void,
        *const *const c_void,
        *const *const c_void,
        isize,
        *const c_void,
        *const c_void,
    ) -> *mut c_void = unsafe { resolve_fn(&res, "_CFDictionaryCreate") };
    let objc_lookup: extern "C" fn(*const c_char) -> *mut c_void =
        unsafe { resolve_fn(&res, "_objc_lookUpClass") };
    let sel_reg: extern "C" fn(*const c_char) -> *const c_char =
        unsafe { resolve_fn(&res, "_sel_registerName") };
    let msg_font_f64: extern "C" fn(*mut c_void, *const c_char, f64) -> *mut c_void =
        unsafe { core::mem::transmute(res.resolve(None, "_objc_msgSend").unwrap()) };

    let cls_nsfont = objc_lookup(c"NSFont".as_ptr());
    let sel_sys = sel_reg(c"systemFontOfSize:".as_ptr());
    let font_12 = msg_font_f64(cls_nsfont, sel_sys, 12.0);
    let font_24 = msg_font_f64(cls_nsfont, sel_sys, 24.0);
    let k_ct_font = unsafe { *(res.resolve(None, "_kCTFontAttributeName").unwrap() as *const *const c_void) };
    let sample_txt = make_cf_string(&res, "ScaleTest");

    let k12 = [k_ct_font];
    let v12 = [font_12 as *const c_void];
    let d12 = cf_dict_create(core::ptr::null(), k12.as_ptr(), v12.as_ptr(), 1, core::ptr::null(), core::ptr::null());
    let a12 = cf_attr_create(core::ptr::null(), sample_txt, d12);
    let l12 = ct_line_create(a12);
    let w12 = ct_line_bounds(l12, core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut());

    let k24 = [k_ct_font];
    let v24 = [font_24 as *const c_void];
    let d24 = cf_dict_create(core::ptr::null(), k24.as_ptr(), v24.as_ptr(), 1, core::ptr::null(), core::ptr::null());
    let a24 = cf_attr_create(core::ptr::null(), sample_txt, d24);
    let l24 = ct_line_create(a24);
    let w24 = ct_line_bounds(l24, core::ptr::null_mut(), core::ptr::null_mut(), core::ptr::null_mut());
    assert!(w24 > w12 * 1.5, "expected 24pt NSFont CTLine ({w24}) > 1.5x 12pt ({w12})");

    cf_release(l12);
    cf_release(a12);
    cf_release(d12);
    cf_release(l24);
    cf_release(a24);
    cf_release(d24);
    cf_release(sample_txt);

    // 6. CFAttributedStringCreate with non-string input (e.g. CFNumber) must not crash
    let attr_non_str = cf_attr_create(core::ptr::null(), attr_null_or_non_str_sentinel(&res), core::ptr::null());
    assert!(!attr_non_str.is_null());
    assert_eq!(cf_attr_get_len(attr_non_str), 0);
    cf_release(attr_non_str);

    // 7. CTRunGetAttributes exposes kCTForegroundColorAttributeName as CGColorRef
    let cg_color_create_rgb: extern "C" fn(f64, f64, f64, f64) -> *mut c_void =
        unsafe { resolve_fn(&res, "_CGColorCreateGenericRGB") };
    let cg_color_get_comps: extern "C" fn(*const c_void) -> *const f64 =
        unsafe { resolve_fn(&res, "_CGColorGetComponents") };
    let cg_color_get_alpha: extern "C" fn(*const c_void) -> f64 =
        unsafe { resolve_fn(&res, "_CGColorGetAlpha") };
    let cf_dict_get_val: extern "C" fn(*const c_void, *const c_void) -> *const c_void =
        unsafe { resolve_fn(&res, "_CFDictionaryGetValue") };
    let cf_arr_get_val: extern "C" fn(*const c_void, isize) -> *const c_void =
        unsafe { resolve_fn(&res, "_CFArrayGetValueAtIndex") };
    let cf_arr_get_cnt: extern "C" fn(*const c_void) -> isize =
        unsafe { resolve_fn(&res, "_CFArrayGetCount") };
    let ct_fs_create: extern "C" fn(*const c_void) -> *mut c_void =
        unsafe { resolve_fn(&res, "_CTFramesetterCreateWithAttributedString") };
    let ct_fs_frame: extern "C" fn(*const c_void, NsRange, *const c_void, *const c_void) -> *mut c_void =
        unsafe { resolve_fn(&res, "_CTFramesetterCreateFrame") };
    let ct_frame_lines: extern "C" fn(*const c_void) -> *mut c_void =
        unsafe { resolve_fn(&res, "_CTFrameGetLines") };
    let ct_line_runs: extern "C" fn(*const c_void) -> *mut c_void =
        unsafe { resolve_fn(&res, "_CTLineGetGlyphRuns") };
    let ct_run_attrs: extern "C" fn(*const c_void) -> *mut c_void =
        unsafe { resolve_fn(&res, "_CTRunGetAttributes") };

    let k_ct_fg = unsafe {
        *(res.resolve(None, "_kCTForegroundColorAttributeName").unwrap() as *const *const c_void)
    };
    let color = cg_color_create_rgb(0.25, 0.5, 0.75, 0.9);
    let fg_txt = make_cf_string(&res, "ColorTest");
    let kc = [k_ct_fg];
    let vc = [color as *const c_void];
    let dc = cf_dict_create(core::ptr::null(), kc.as_ptr(), vc.as_ptr(), 1, core::ptr::null(), core::ptr::null());
    let ac = cf_attr_create(core::ptr::null(), fg_txt, dc);
    let fs = ct_fs_create(ac);
    let frame = ct_fs_frame(fs, NsRange { location: 0, length: 0 }, core::ptr::null(), core::ptr::null());
    let lines = ct_frame_lines(frame);
    assert!(cf_arr_get_cnt(lines) >= 1);
    let line0 = cf_arr_get_val(lines, 0);
    let runs = ct_line_runs(line0);
    assert!(cf_arr_get_cnt(runs) >= 1);
    let run0 = cf_arr_get_val(runs, 0);
    let rattrs = ct_run_attrs(run0);
    assert!(!rattrs.is_null());
    let out_color = cf_dict_get_val(rattrs, k_ct_fg);
    assert!(!out_color.is_null(), "CTRunGetAttributes must include kCTForegroundColorAttributeName");
    let comps = unsafe { core::slice::from_raw_parts(cg_color_get_comps(out_color), 4) };
    assert!((comps[0] - 0.25).abs() < 1e-6);
    assert!((comps[1] - 0.50).abs() < 1e-6);
    assert!((comps[2] - 0.75).abs() < 1e-6);
    assert!((cg_color_get_alpha(out_color) - 0.9).abs() < 1e-6);
    cf_release(fg_txt);
    cf_release(dc);
    cf_release(ac);

    ctx_release(ctx);
}

fn assert_rect_zero(r: CGRect) {
    assert_eq!(r.origin.x, 0.0);
    assert_eq!(r.origin.y, 0.0);
    assert_eq!(r.size.width, 0.0);
    assert_eq!(r.size.height, 0.0);
}

fn attr_null_or_non_str_sentinel(res: &LibSystemResolver) -> *const c_void {
    let cf_num_create: extern "C" fn(*const c_void, isize, *const i64) -> *mut c_void =
        unsafe { resolve_fn(res, "_CFNumberCreate") };
    let val = 42i64;
    cf_num_create(core::ptr::null(), 4, &raw const val)
}
