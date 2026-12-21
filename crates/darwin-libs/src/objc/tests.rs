use super::*;

#[test]
fn objc_class_and_is_kind_of_class_hierarchy() {
    let win_cls = (&raw const OBJC_CLASS_NSWINDOW) as *mut c_void;
    let obj_cls = (&raw const OBJC_CLASS_NSOBJECT) as *const c_void;
    // +class on a class object returns itself, not its metaclass
    assert_eq!(
        objc_opt_class(win_cls as *const *const ObjcClass) as *const c_void,
        win_cls as *const c_void
    );
    // Allocated instance has isa == NSWindow and isKindOfClass(NSWindow) & isKindOfClass(NSObject)
    let inst = objc_alloc(win_cls);
    assert!(!inst.is_null());
    assert_eq!(
        objc_opt_class(inst as *const *const ObjcClass) as *const c_void,
        win_cls as *const c_void
    );
    assert_eq!(objc_opt_is_kind_of_class(inst, win_cls), 1);
    assert_eq!(objc_opt_is_kind_of_class(inst, obj_cls), 1);
    assert_eq!(
        objc_opt_is_kind_of_class(inst, (&raw const OBJC_CLASS_NSVIEW) as *const c_void),
        0
    );

    let backing_scale: extern "C" fn(*mut c_void, *const c_char) -> f64 =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    assert_eq!(backing_scale(inst, c"backingScaleFactor".as_ptr()), 1.0);

    let convert_size: extern "C" fn(
        *mut c_void,
        *const c_char,
        darwin_gui::coregraphics::CGSize,
    ) -> darwin_gui::coregraphics::CGSize =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let out_sz = convert_size(
        inst,
        c"convertSizeToBacking:".as_ptr(),
        darwin_gui::coregraphics::CGSize {
            width: 1.0,
            height: 1.0,
        },
    );
    assert_eq!(out_sz.width, 1.0);
    assert_eq!(out_sz.height, 1.0);

    let panel_cls = (&raw const OBJC_CLASS_NSPANEL) as *mut c_void;
    let panel = objc_alloc(panel_cls);
    assert_eq!(objc_opt_is_kind_of_class(panel, win_cls), 1);

    // Verify toll-free-bridged NSDictionary + NSNumber round-trip for IOSurface properties
    let dict_cls = (&raw const OBJC_CLASS_NSDICTIONARY) as *mut c_void;
    let num_cls = (&raw const OBJC_CLASS_NSNUMBER) as *mut c_void;
    let num_fn: extern "C" fn(*mut c_void, *const c_char, i32) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let w_num = num_fn(num_cls, c"numberWithInt:".as_ptr(), 1360);
    let h_num = num_fn(num_cls, c"numberWithInt:".as_ptr(), 756);
    let k_w = 0x1111usize as *const c_void;
    let k_h = 0x2222usize as *const c_void;
    let keys = [k_w, k_h];
    let vals = [w_num as *const c_void, h_num as *const c_void];
    let dict_fn: extern "C" fn(
        *mut c_void,
        *const c_char,
        *const *const c_void,
        *const *const c_void,
        usize,
    ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let dict = dict_fn(
        dict_cls,
        c"dictionaryWithObjects:forKeys:count:".as_ptr(),
        vals.as_ptr(),
        keys.as_ptr(),
        2,
    );
    assert!(!dict.is_null());
    let vw = cf::cf_dictionary_get_value(dict, k_w);
    let vh = cf::cf_dictionary_get_value(dict, k_h);
    let mut out_w: i64 = 0;
    let mut out_h: i64 = 0;
    assert_ne!(cf::cf_number_get_value(vw, 4, (&raw mut out_w) as *mut c_void), 0);
    assert_ne!(cf::cf_number_get_value(vh, 4, (&raw mut out_h) as *mut c_void), 0);
    assert_eq!(out_w, 1360);
    assert_eq!(out_h, 756);

    // Verify NSEvent construction, Cocoa bottom-left Y-flip, and xmm0/(xmm0,xmm1) returns
    let mods = map_x11_modifiers((1 << 0) | (1 << 2));
    assert_eq!(mods, (1 << 17) | (1 << 18));
    let (kcode, ktext) = map_x11_keycode_and_chars(36, 0xff0d, "");
    assert_eq!(kcode, 0x24);
    assert_eq!(ktext, "\r");
    let win_h = 756.0f64;
    let x11_y = 100i32;
    let ev_ptr = alloc_ns_event(NsEventObj {
        isa: &raw const OBJC_CLASS_NSEVENT,
        event_type: 1,
        window: inst,
        location_in_window: darwin_gui::coregraphics::CGPoint {
            x: 240.0,
            y: (win_h - x11_y as f64).max(0.0),
        },
        button_number: 0,
        click_count: 1,
        modifier_flags: mods,
        key_code: kcode,
        chars_cf: cf::create_cf_string_from_str(&ktext),
        delta_y: -3.0,
        timestamp: 12.5,
    });
    let loc_fn: extern "C" fn(*mut c_void, *const c_char) -> darwin_gui::coregraphics::CGPoint =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let pt = loc_fn(ev_ptr, c"locationInWindow".as_ptr());
    assert_eq!(pt.x, 240.0);
    assert_eq!(pt.y, 656.0);
    let f64_fn: extern "C" fn(*mut c_void, *const c_char) -> f64 =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    assert_eq!(f64_fn(ev_ptr, c"scrollingDeltaY".as_ptr()), -3.0);
    assert_eq!(f64_fn(ev_ptr, c"timestamp".as_ptr()), 12.5);
    let usize_fn: extern "C" fn(*mut c_void, *const c_char) -> usize =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    assert_eq!(usize_fn(ev_ptr, c"modifierFlags".as_ptr()), mods);
    assert_eq!(usize_fn(ev_ptr, c"window".as_ptr()), inst as usize);
    let ptr_fn: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let ev_chars = ptr_fn(ev_ptr, c"characters".as_ptr());
    assert_eq!(cf::read_cf_string(ev_chars).as_deref(), Some("\r"));

    // Verify NSString UTF-16 stringWithCharacters:length:, isEqualToString:, & NSScreen deviceDescription
    let str_cls = (&raw const OBJC_CLASS_NSSTRING) as *mut c_void;
    let utf16: [u16; 4] = [b'A' as u16, b'T' as u16, b'E' as u16, b'M' as u16];
    let str_fn: extern "C" fn(*mut c_void, *const c_char, *const u16, usize) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let s1 = str_fn(str_cls, c"stringWithCharacters:length:".as_ptr(), utf16.as_ptr(), 4);
    assert_eq!(cf::read_cf_string(s1).as_deref(), Some("ATEM"));
    let s2 = cf::create_cf_string_from_str("ATEM");
    let eq_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> usize =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    assert_eq!(eq_fn(s1, c"isEqualToString:".as_ptr(), s2), 1);

    let scr = (&raw const NSSCREEN_MAIN_SINGLETON) as *mut c_void;
    let desc = ptr_fn(scr, c"deviceDescription".as_ptr());
    let scr_key = cf::create_cf_string_from_str("NSScreenNumber");
    let num_obj = cf::cf_dictionary_get_value(desc, scr_key);
    let mut scr_id: i64 = 0;
    assert_ne!(cf::cf_number_get_value(num_obj, 4, (&raw mut scr_id) as *mut c_void), 0);
    assert_eq!(scr_id, 1);

    let sub_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let sub_num = sub_fn(desc, c"objectForKeyedSubscript:".as_ptr(), scr_key);
    assert_eq!(sub_num, num_obj as *mut c_void);
    assert_eq!(usize_fn(sub_num, c"unsignedIntValue".as_ptr()), 1);
    assert_eq!(ns_bits_per_pixel_from_depth(520), 32);
    assert_eq!(ns_bits_per_sample_from_depth(520), 8);

    // Verify convertRectToScreen:/convertRectFromScreen:, NSEvent mouseLocation, and height_for_view priority
    WINDOW_FRAMES.lock()
        .insert(
            inst as usize,
            darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 100.0, y: 200.0 },
                size: darwin_gui::coregraphics::CGSize {
                    width: 390.0,
                    height: 340.0,
                },
            },
        );
    let view = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
    VIEW_TO_WINDOW.lock()
        .insert(view as usize, inst as usize);
    // Put stale 1280x800 frame on view; height_for_view must prefer owning NSWindow (340.0)
    WINDOW_FRAMES.lock()
        .insert(
            view as usize,
            darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                size: darwin_gui::coregraphics::CGSize {
                    width: 1280.0,
                    height: 800.0,
                },
            },
        );
    assert_eq!(height_for_view(view), Some(340.0));

    let mut scr_rect = darwin_gui::coregraphics::CGRect::default();
    let pt_rect = darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint { x: 45.0, y: 65.0 },
        size: darwin_gui::coregraphics::CGSize {
            width: 0.0,
            height: 0.0,
        },
    };
    objc_msg_send_stret(
        (&raw mut scr_rect) as *mut c_void,
        inst,
        c"convertRectToScreen:".as_ptr(),
        0,
        0,
        0,
        pt_rect,
    );
    assert_eq!(scr_rect.origin.x, 145.0);
    assert_eq!(scr_rect.origin.y, 265.0);
    assert_eq!(scr_rect.size.width, 0.0);

    let mut back_rect = darwin_gui::coregraphics::CGRect::default();
    objc_msg_send_stret(
        (&raw mut back_rect) as *mut c_void,
        inst,
        c"convertRectFromScreen:".as_ptr(),
        0,
        0,
        0,
        scr_rect,
    );
    assert_eq!(back_rect.origin.x, 45.0);
    assert_eq!(back_rect.origin.y, 65.0);

    *LAST_SCREEN_MOUSE.lock().unwrap() =
        darwin_gui::coregraphics::CGPoint { x: 310.0, y: 275.0 };
    let ev_cls = (&raw const OBJC_CLASS_NSEVENT) as *mut c_void;
    let mloc = loc_fn(ev_cls, c"mouseLocation".as_ptr());
    assert_eq!(mloc.x, 310.0);
    assert_eq!(mloc.y, 275.0);
}

#[test]
fn nscontrol_cell_proxy_and_kvc_value_for_key_collections() {
    let tf = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    NIB_VIEW_META.lock()
        .insert(
            tf as usize,
            NibViewMeta {
                kind: crate::nib::NibViewKind::TextField,
                class_name: "QLabTextField".to_string(),
                title: String::new(),
                image_name: String::new(),
                bordered: true,
                is_default: false,
                is_vertical: false,
                segments: Vec::new(),
                columns: Vec::new(),
                font_size: 12.0,
                alignment: 0,
                action: 0,
                target: 0,
            },
        );
    let cell = msg_send0(tf, c"cell");
    assert!(!cell.is_null());
    assert_ne!(cell, tf, "cell proxy must be distinct from control to avoid recursion");
    assert_eq!(msg_send0(cell, c"controlView"), tf);
    let ph = cf::create_cf_string_from_str("(Untitled Video Cue)");
    let _ = msg_send1(cell, sel_register_name(c"setPlaceholderString:".as_ptr()), ph);
    let stored_ph = TEXT_PLACEHOLDERS.lock().get(&(tf as usize)).cloned();
    assert_eq!(stored_ph.as_deref(), Some("(Untitled Video Cue)"));
    let stored_title = NIB_VIEW_META.lock().get(&(tf as usize)).map(|v| v.title.clone());
    assert_eq!(stored_title.as_deref(), Some(""));

    let d1 = cf::cf_dictionary_create_mutable(core::ptr::null(), 0, core::ptr::null(), core::ptr::null());
    let d2 = cf::cf_dictionary_create_mutable(core::ptr::null(), 0, core::ptr::null(), core::ptr::null());
    let k_name = cf::create_cf_string_from_str("name");
    cf::cf_dictionary_set_value(d1, k_name, cf::create_cf_string_from_str("CueA"));
    cf::cf_dictionary_set_value(d2, k_name, cf::create_cf_string_from_str("CueB"));
    let arr = cf::cf_array_create_mutable(core::ptr::null(), 2, core::ptr::null());
    cf::cf_array_append_value(arr, d1);
    cf::cf_array_append_value(arr, d2);
    let res = msg_send1(arr, sel_register_name(c"valueForKey:".as_ptr()), k_name);
    assert_eq!(cf::cf_array_get_count(res), 2);
    assert_eq!(cf::read_cf_string(cf::cf_array_get_value_at_index(res, 0) as *mut c_void).as_deref(), Some("CueA"));
    assert_eq!(cf::read_cf_string(cf::cf_array_get_value_at_index(res, 1) as *mut c_void).as_deref(), Some("CueB"));
}

#[test]
fn view_for_window_and_mark_window_dirty_no_deadlock() {
    let nswin = objc_alloc((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void) as usize;
    let view = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void) as usize;
    let layer = objc_alloc((&raw const OBJC_CLASS_CALAYER) as *mut c_void) as usize;
    assert!(nswin != 0 && view != 0 && layer != 0);

    WINDOW_VIEWS.lock()
        .insert(nswin, view);
    VIEW_LAYERS.lock()
        .insert(view, layer);

    // Mirrors pump_x11_events: temporary MutexGuard must be dropped before mark_window_dirty
    let mut dispatched = false;
    if let Some(found_view) = view_for_window(nswin) {
        assert_eq!(found_view, view);
        mark_window_dirty(nswin);
        dispatched = true;
    }
    assert!(dispatched);
    assert!(DIRTY_LAYERS.lock().unwrap().contains(&layer));

    // Zero-sized rect preservation via objc_msg_send_stret
    WINDOW_FRAMES.lock()
        .insert(
            nswin,
            darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 50.0, y: 80.0 },
                size: darwin_gui::coregraphics::CGSize {
                    width: 390.0,
                    height: 340.0,
                },
            },
        );
    let mut out_scr = darwin_gui::coregraphics::CGRect::default();
    objc_msg_send_stret(
        (&raw mut out_scr) as *mut c_void,
        nswin as *mut c_void,
        c"convertRectToScreen:".as_ptr(),
        0,
        0,
        0,
        darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 205.0, y: 82.0 },
            size: darwin_gui::coregraphics::CGSize {
                width: 0.0,
                height: 0.0,
            },
        },
    );
    assert_eq!(out_scr.origin.x, 255.0);
    assert_eq!(out_scr.origin.y, 162.0);
    assert_eq!(out_scr.size.width, 0.0);
    assert_eq!(out_scr.size.height, 0.0);
}

#[test]
fn keymap_and_selector_string_work_for_text_input() {
    assert_eq!(map_x11_keycode_and_chars(22, 0xff08, "\x08"), (0x33, "\x7f".to_string()));
    assert_eq!(map_x11_keycode_and_chars(119, 0xffff, ""), (0x75, "\u{f728}".to_string()));
    assert_eq!(map_x11_keycode_and_chars(36, 0xff0d, "\r"), (0x24, "\r".to_string()));
    assert_eq!(map_x11_keycode_and_chars(10, 0x31, "1"), (0x12, "1".to_string()));
    assert_eq!(map_x11_keycode_and_chars(60, 0x2e, "."), (0x2f, ".".to_string()));
    assert_eq!(map_x11_keycode_and_chars(87, 0xffb1, ""), (0x53, "1".to_string()));
    assert_eq!(map_x11_keycode_and_chars(91, 0xffae, ""), (0x41, ".".to_string()));
    assert_eq!(map_x11_keycode_and_chars(113, 0xff51, ""), (0x7b, "\u{f702}".to_string()));

    let s = ns_string_from_selector(c"deleteBackward:".as_ptr());
    assert_eq!(cf::read_cf_string(s).as_deref(), Some("deleteBackward:"));
}

#[test]
fn notification_center_copies_stack_block_and_delivers_notification() {
    #[repr(C)]
    struct TestBlockDesc {
        reserved: usize,
        size: usize,
    }
    #[repr(C)]
    struct TestBlock {
        isa: *const c_void,
        flags: i32,
        reserved: i32,
        invoke: extern "C" fn(*mut c_void, *mut c_void),
        descriptor: *const TestBlockDesc,
        captured_name_slot: *const Mutex<Option<String>>,
        captured_obj_slot: *const AtomicUsize,
    }

    static HIT_NAME: Mutex<Option<String>> = Mutex::new(None);
    static HIT_OBJ: AtomicUsize = AtomicUsize::new(0);
    static DESC: TestBlockDesc = TestBlockDesc {
        reserved: 0,
        size: core::mem::size_of::<TestBlock>(),
    };

    extern "C" fn on_notif(blk: *mut c_void, notif: *mut c_void) {
        let b = unsafe { &*(blk as *const TestBlock) };
        let name_fn: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let n = name_fn(notif, c"name".as_ptr());
        let o = name_fn(notif, c"object".as_ptr());
        unsafe {
            *(*b.captured_name_slot).lock().unwrap() = cf::read_cf_string(n);
            (*b.captured_obj_slot).store(o as usize, Ordering::Release);
        }
    }

    let target_win = 0x1234_5678usize as *mut c_void;
    let notif_name = cf::create_cf_string_from_str("NSWindowDidBecomeKeyNotification");
    let token = {
        let mut stack_blk = TestBlock {
            isa: (&raw const NS_CONCRETE_STACK_BLOCK) as *const c_void,
            flags: 0,
            reserved: 0,
            invoke: on_notif,
            descriptor: &raw const DESC,
            captured_name_slot: &raw const HIT_NAME,
            captured_obj_slot: &raw const HIT_OBJ,
        };
        let add_fn: extern "C" fn(
            *mut c_void,
            *const c_char,
            *mut c_void,
            *mut c_void,
            *mut c_void,
            *mut c_void,
        ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        add_fn(
            (&raw const NSNOTIFICATIONCENTER_SINGLETON) as *mut c_void,
            c"addObserverForName:object:queue:usingBlock:".as_ptr(),
            notif_name,
            target_win,
            core::ptr::null_mut(),
            (&raw mut stack_blk) as *mut c_void,
        )
    };
    assert!(!token.is_null());

    post_ns_notification("NSWindowDidBecomeKeyNotification", target_win);
    assert_eq!(
        HIT_NAME.lock().unwrap().as_deref(),
        Some("NSWindowDidBecomeKeyNotification")
    );
    assert_eq!(HIT_OBJ.load(Ordering::Acquire), target_win as usize);

    let rem_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    rem_fn(
        (&raw const NSNOTIFICATIONCENTER_SINGLETON) as *mut c_void,
        c"removeObserver:".as_ptr(),
        token,
    );
}

#[test]
fn register_objc_categories_attaches_ptr_and_small_methods() {
    #[repr(C)]
    struct PtrMethodEntry {
        name: *const c_char,
        types: *const c_char,
        imp: usize,
    }
    #[repr(C)]
    struct PtrMethodList {
        entsize_and_flags: u32,
        count: u32,
        entries: [PtrMethodEntry; 1],
    }
    #[repr(C)]
    struct SmallMethodEntry {
        name_off: i32,
        types_off: i32,
        imp_off: i32,
    }
    #[repr(C)]
    struct SmallMethodList {
        entsize_and_flags: u32,
        count: u32,
        entries: [SmallMethodEntry; 1],
    }

    #[repr(C)]
    struct SmallTestBlob {
        sel_ref: *const c_char,
        list: SmallMethodList,
    }
    struct SyncBlob(std::cell::UnsafeCell<SmallTestBlob>);
    unsafe impl Sync for SyncBlob {}

    static SMALL_BLOB: SyncBlob = SyncBlob(std::cell::UnsafeCell::new(SmallTestBlob {
        sel_ref: core::ptr::null(),
        list: SmallMethodList {
            entsize_and_flags: 0x8000_000c,
            count: 1,
            entries: [SmallMethodEntry {
                name_off: 0,
                types_off: 0,
                imp_off: 0,
            }],
        },
    }));

    extern "C" fn cat_inst_display_id(_self_obj: *mut c_void, _sel: *const c_char) -> u32 {
        42
    }
    extern "C" fn cat_cls_tag(_self_obj: *mut c_void, _sel: *const c_char) -> u32 {
        99
    }

    let small_list_ptr: *const c_void = unsafe {
        let blob = &mut *SMALL_BLOB.0.get();
        blob.sel_ref = c"macrun_test_small_displayId".as_ptr();
        let entry_addr = (&raw const blob.list.entries[0]) as usize;
        let sel_ref_addr = (&raw const blob.sel_ref) as usize;
        let imp_field_addr = entry_addr + 8;
        let small_imp_addr = cat_inst_display_id as *const () as usize;
        let name_delta = sel_ref_addr as isize - entry_addr as isize;
        let imp_delta = small_imp_addr as isize - imp_field_addr as isize;
        assert!(i32::try_from(name_delta).is_ok() && i32::try_from(imp_delta).is_ok());
        blob.list.entries[0].name_off = name_delta as i32;
        blob.list.entries[0].imp_off = imp_delta as i32;
        (&raw const blob.list) as *const c_void
    };

    let ptr_list = Box::new(PtrMethodList {
        entsize_and_flags: 24,
        count: 1,
        entries: [PtrMethodEntry {
            name: c"macrun_test_class_tag".as_ptr(),
            types: c"I@:".as_ptr(),
            imp: cat_cls_tag as *const () as usize,
        }],
    });

    let cat = Box::new(MachOCategory {
        _name: c"TestCat".as_ptr(),
        cls: (&raw const OBJC_CLASS_NSSCREEN) as *const MachOObjcClass,
        instance_methods: small_list_ptr,
        class_methods: (&*ptr_list as *const PtrMethodList) as *const c_void,
        _protocols: core::ptr::null(),
        _instance_properties: core::ptr::null(),
    });

    register_objc_categories(&[(&*cat as *const MachOCategory) as usize]);

    let call_u32: extern "C" fn(*mut c_void, *const c_char) -> u32 =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    assert_eq!(
        call_u32(
            (&raw const NSSCREEN_MAIN_SINGLETON) as *mut c_void,
            c"macrun_test_small_displayId".as_ptr(),
        ),
        42
    );
    assert_eq!(
        call_u32(
            (&raw const OBJC_CLASS_NSSCREEN) as *mut c_void,
            c"macrun_test_class_tag".as_ptr(),
        ),
        99
    );
}

#[test]
fn popup_focus_and_nsmenu_objc_dispatch() {
    let popup_borderless = objc_alloc((&raw const OBJC_CLASS_NSPANEL) as *mut c_void) as usize;
    let popup_nonactivating = objc_alloc((&raw const OBJC_CLASS_NSPANEL) as *mut c_void) as usize;
    let titled_win = objc_alloc((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void) as usize;
    {
        let mut g = WINDOW_STYLE_MASKS.lock();
        let map = &mut *g;
        map.insert(popup_borderless, 0);
        map.insert(popup_nonactivating, menubar::NS_WINDOW_STYLE_MASK_NONACTIVATING_PANEL);
        map.insert(titled_win, 0xf);
    }
    assert!(!window_can_become_key(popup_borderless));
    assert!(!window_can_become_key(popup_nonactivating));
    assert!(window_can_become_key(titled_win));

    // Verify NSMenu + NSMenuItem + NSMutableSet ObjC dispatch
    let set_fn_u: extern "C" fn(*mut c_void, *const c_char, usize) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let set_fn_p: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let init_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let init_item_fn: extern "C" fn(
        *mut c_void,
        *const c_char,
        *mut c_void,
        *const c_char,
        *mut c_void,
    ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let no_arg_fn: extern "C" fn(*mut c_void, *const c_char) -> usize =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };

    let mset = set_fn_u(
        (&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void,
        c"setWithCapacity:".as_ptr(),
        4,
    );
    let obj_a = 0x1001_0001usize as *mut c_void;
    set_fn_p(mset, c"addObject:".as_ptr(), obj_a);
    assert_eq!(
        set_fn_p(mset, c"containsObject:".as_ptr(), obj_a) as usize,
        1
    );

    let menu = init_fn(
        objc_alloc((&raw const OBJC_CLASS_NSMENU) as *mut c_void),
        c"initWithTitle:".as_ptr(),
        cf::create_cf_string_from_str("File"),
    );
    let item = init_item_fn(
        objc_alloc((&raw const OBJC_CLASS_NSMENUITEM) as *mut c_void),
        c"initWithTitle:action:keyEquivalent:".as_ptr(),
        cf::create_cf_string_from_str("Save"),
        c"saveDoc:".as_ptr(),
        cf::create_cf_string_from_str("s"),
    );
    set_fn_p(menu, c"addItem:".as_ptr(), item);
    assert_eq!(no_arg_fn(menu, c"numberOfItems".as_ptr()), 1);
    assert_eq!(
        set_fn_u(menu, c"itemAtIndex:".as_ptr(), 0),
        item
    );

    // Verify frameRectForContentRect: & contentRectForFrameRect: honor stack_rect rather than stale WINDOW_FRAMES
    let test_win = objc_alloc((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void);
    WINDOW_FRAMES.lock()
        .insert(
            test_win as usize,
            darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                size: darwin_gui::coregraphics::CGSize {
                    width: 640.0,
                    height: 480.0,
                },
            },
        );
    let desired = darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint { x: 1450.0, y: 520.0 },
        size: darwin_gui::coregraphics::CGSize {
            width: 640.0,
            height: 480.0,
        },
    };
    let mut out_frame = darwin_gui::coregraphics::CGRect::default();
    objc_msg_send_stret(
        (&raw mut out_frame) as *mut c_void,
        test_win,
        c"frameRectForContentRect:".as_ptr(),
        0,
        0,
        0,
        desired,
    );
    assert_eq!(out_frame.origin.x, 1450.0);
    assert_eq!(out_frame.origin.y, 520.0);
    assert_eq!(out_frame.size.width, 640.0);
    assert_eq!(out_frame.size.height, 480.0);
}

#[test]
fn separator_item_preserves_subclass_isa() {
    let ro = Box::new(MachOClassRo {
        flags: 0,
        instance_start: 8,
        instance_size: 64,
        reserved: 0,
        ivar_layout: core::ptr::null(),
        name: c"QCocoaNSMenuItemTestSub".as_ptr(),
        base_methods: core::ptr::null(),
        base_protocols: core::ptr::null(),
        ivars: core::ptr::null(),
    });
    let sub_cls = Box::new(MachOObjcClass {
        isa: (&raw const OBJC_META_NSMENUITEM) as *const MachOObjcClass,
        superclass: (&raw const OBJC_CLASS_NSMENUITEM) as *const MachOObjcClass,
        cache: core::ptr::null_mut(),
        vtable: core::ptr::null(),
        data: (&*ro as *const MachOClassRo) as usize,
    });
    let msg_noarg: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let sep = msg_noarg(
        (&*sub_cls as *const MachOObjcClass) as *mut c_void,
        c"separatorItem".as_ptr(),
    );
    assert!(!sep.is_null());
    let isa = unsafe { *(sep as *const *const MachOObjcClass) };
    assert_eq!(isa, &*sub_cls as *const MachOObjcClass);
    assert!(menubar::item_is_separator(sep as usize));
    let is_kind = objc_opt_is_kind_of_class(sep, (&*sub_cls as *const MachOObjcClass) as *const c_void);
    assert_eq!(is_kind, 1);
}

#[test]
fn array_with_objects_and_reverse_passing_test() {
    #[repr(C)]
    struct TestBlock {
        isa: *const c_void,
        flags: i32,
        reserved: i32,
        invoke: usize,
        target: *const c_void,
        visited: [usize; 4],
        visited_len: usize,
    }
    extern "C" fn block_match(
        block: *mut TestBlock,
        obj: *const c_void,
        _idx: usize,
        _stop: *mut u8,
    ) -> u8 {
        unsafe {
            let b = &mut *block;
            if b.visited_len < 4 {
                b.visited[b.visited_len] = obj as usize;
                b.visited_len += 1;
            }
            if obj == b.target { 1 } else { 0 }
        }
    }

    let arr_fn: extern "C" fn(
        *mut c_void,
        *const c_char,
        *const c_void,
        *const c_void,
        *const c_void,
        *const c_void,
    ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let a = 0x1010_0001usize as *const c_void;
    let b = 0x1010_0002usize as *const c_void;
    let c = 0x1010_0003usize as *const c_void;
    let arr = arr_fn(
        (&raw const OBJC_CLASS_NSARRAY) as *mut c_void,
        c"arrayWithObjects:".as_ptr(),
        a,
        b,
        c,
        core::ptr::null(),
    );
    assert_eq!(cf::cf_array_get_count(arr), 3);

    let mut blk = TestBlock {
        isa: (&raw const NS_CONCRETE_GLOBAL_BLOCK) as *const c_void,
        flags: 0,
        reserved: 0,
        invoke: block_match as *const () as usize,
        target: b,
        visited: [0; 4],
        visited_len: 0,
    };
    let idx_fn: extern "C" fn(*mut c_void, *const c_char, usize, *mut TestBlock) -> usize =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let found = idx_fn(
        arr,
        c"indexOfObjectWithOptions:passingTest:".as_ptr(),
        2,
        &raw mut blk,
    );
    assert_eq!(found, 1);
    assert_eq!(&blk.visited[..blk.visited_len], &[c as usize, b as usize]);

    blk.target = 0x1010_9999usize as *const c_void;
    blk.visited_len = 0;
    let not_found = idx_fn(
        arr,
        c"indexOfObjectWithOptions:passingTest:".as_ptr(),
        2,
        &raw mut blk,
    );
    assert_eq!(not_found, 0x7fff_ffff_ffff_ffff);
    assert_eq!(
        &blk.visited[..blk.visited_len],
        &[c as usize, b as usize, a as usize]
    );
}

#[test]
fn responder_chain_dispatches_nil_target_to_app_delegate() {
    #[repr(C)]
    struct PtrMethodEntry {
        name: *const c_char,
        types: *const c_char,
        imp: usize,
    }
    #[repr(C)]
    struct PtrMethodList {
        entsize_and_flags: u32,
        count: u32,
        entries: [PtrMethodEntry; 1],
    }
    extern "C" fn custom_action_imp(
        _self_obj: *mut c_void,
        _sel: *const c_char,
        _sender: *mut c_void,
    ) {
    }

    let method_list = Box::new(PtrMethodList {
        entsize_and_flags: 24,
        count: 1,
        entries: [PtrMethodEntry {
            name: c"macrun_test_delegate_action:".as_ptr(),
            types: c"v@:@".as_ptr(),
            imp: custom_action_imp as *const () as usize,
        }],
    });
    let ro = Box::new(MachOClassRo {
        flags: 0,
        instance_start: 8,
        instance_size: 64,
        reserved: 0,
        ivar_layout: core::ptr::null(),
        name: c"TestMenuAppDelegate".as_ptr(),
        base_methods: (&*method_list as *const PtrMethodList) as *const c_void,
        base_protocols: core::ptr::null(),
        ivars: core::ptr::null(),
    });
    let del_cls = Box::new(MachOObjcClass {
        isa: (&raw const OBJC_METACLASS_NSOBJECT) as *const MachOObjcClass,
        superclass: (&raw const OBJC_CLASS_NSOBJECT) as *const MachOObjcClass,
        cache: core::ptr::null_mut(),
        vtable: core::ptr::null(),
        data: (&*ro as *const MachOClassRo) as usize,
    });
    let del_obj = objc_alloc((&*del_cls as *const MachOObjcClass) as *mut c_void);

    let set_del_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let prev_del = app_delegate();
    set_del_fn(
        (&raw const NSAPP_SINGLETON) as *mut c_void,
        c"setDelegate:".as_ptr(),
        del_obj,
    );
    let resolved = resolve_action_target(0, c"macrun_test_delegate_action:".as_ptr());
    assert_eq!(resolved, del_obj);
    set_del_fn(
        (&raw const NSAPP_SINGLETON) as *mut c_void,
        c"setDelegate:".as_ptr(),
        prev_del as *mut c_void,
    );

    let show_all_item = 0x9100_0001usize;
    menubar::init_menu_item(
        show_all_item,
        "Show All",
        c"unhideAllApplications:".as_ptr() as usize,
        "",
    );
    let val_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> usize =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    assert_eq!(
        val_fn(
            (&raw const NSAPP_SINGLETON) as *mut c_void,
            c"validateMenuItem:".as_ptr(),
            show_all_item as *mut c_void,
        ),
        0
    );
}

#[test]
fn drag_session_lifecycle_and_dragging_location_abi() {
    static DRAG_TEST_GUARD: Mutex<()> = Mutex::new(());
    let _guard = DRAG_TEST_GUARD.lock().unwrap();

    #[repr(C)]
    struct PtrMethodEntry {
        name: *const c_char,
        types: *const c_char,
        imp: usize,
    }
    #[repr(C)]
    struct PtrMethodList {
        entsize_and_flags: u32,
        count: u32,
        entries: [PtrMethodEntry; 6],
    }

    static CALL_LOG: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    static LAST_LOC: Mutex<(f64, f64)> = Mutex::new((0.0, 0.0));
    static LAST_END_PT: Mutex<(f64, f64)> = Mutex::new((0.0, 0.0));
    static LAST_END_OP: AtomicUsize = AtomicUsize::new(99);
    static LAST_PERFORM_MASK: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn mock_source_mask(
        _self_obj: *mut c_void,
        _sel: *const c_char,
        _session: *mut c_void,
        _ctx: usize,
    ) -> usize {
        CALL_LOG.lock().unwrap().push("sourceMask");
        1 // NSDragOperationCopy
    }
    extern "C" fn mock_dragging_entered(
        _self_obj: *mut c_void,
        _sel: *const c_char,
        sender: *mut c_void,
    ) -> usize {
        CALL_LOG.lock().unwrap().push("entered");
        let get_pt: extern "C" fn(*mut c_void, *const c_char) -> darwin_gui::coregraphics::CGPoint =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let pt = get_pt(sender, c"draggingLocation".as_ptr());
        *LAST_LOC.lock().unwrap() = (pt.x, pt.y);
        1
    }
    extern "C" fn mock_dragging_updated(
        _self_obj: *mut c_void,
        _sel: *const c_char,
        _sender: *mut c_void,
    ) -> usize {
        CALL_LOG.lock().unwrap().push("updated");
        1
    }
    extern "C" fn mock_dragging_exited(
        _self_obj: *mut c_void,
        _sel: *const c_char,
        _sender: *mut c_void,
    ) -> usize {
        CALL_LOG.lock().unwrap().push("exited");
        0
    }
    extern "C" fn mock_perform_drag(
        _self_obj: *mut c_void,
        _sel: *const c_char,
        sender: *mut c_void,
    ) -> u8 {
        CALL_LOG.lock().unwrap().push("perform");
        let get_pt: extern "C" fn(*mut c_void, *const c_char) -> darwin_gui::coregraphics::CGPoint =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let pt = get_pt(sender, c"draggingLocation".as_ptr());
        *LAST_LOC.lock().unwrap() = (pt.x, pt.y);
        let get_u: extern "C" fn(*mut c_void, *const c_char) -> usize =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        LAST_PERFORM_MASK.store(
            get_u(sender, c"draggingSourceOperationMask".as_ptr()),
            Ordering::SeqCst,
        );
        1
    }
    extern "C" fn mock_drag_ended(
        _self_obj: *mut c_void,
        _sel: *const c_char,
        _session: *mut c_void,
        pt: darwin_gui::coregraphics::CGPoint,
        op: usize,
    ) {
        CALL_LOG.lock().unwrap().push("ended");
        *LAST_END_PT.lock().unwrap() = (pt.x, pt.y);
        LAST_END_OP.store(op, Ordering::SeqCst);
    }

    let method_list = Box::new(PtrMethodList {
        entsize_and_flags: 24,
        count: 6,
        entries: [
            PtrMethodEntry {
                name: c"draggingSession:sourceOperationMaskForDraggingContext:".as_ptr(),
                types: c"Q@:@q".as_ptr(),
                imp: mock_source_mask as *const () as usize,
            },
            PtrMethodEntry {
                name: c"draggingEntered:".as_ptr(),
                types: c"Q@:@".as_ptr(),
                imp: mock_dragging_entered as *const () as usize,
            },
            PtrMethodEntry {
                name: c"draggingUpdated:".as_ptr(),
                types: c"Q@:@".as_ptr(),
                imp: mock_dragging_updated as *const () as usize,
            },
            PtrMethodEntry {
                name: c"draggingExited:".as_ptr(),
                types: c"v@:@".as_ptr(),
                imp: mock_dragging_exited as *const () as usize,
            },
            PtrMethodEntry {
                name: c"performDragOperation:".as_ptr(),
                types: c"B@:@".as_ptr(),
                imp: mock_perform_drag as *const () as usize,
            },
            PtrMethodEntry {
                name: c"draggingSession:endedAtPoint:operation:".as_ptr(),
                types: c"v@:@{CGPoint=dd}Q".as_ptr(),
                imp: mock_drag_ended as *const () as usize,
            },
        ],
    });
    let ro = Box::new(MachOClassRo {
        flags: 0,
        instance_start: 8,
        instance_size: 64,
        reserved: 0,
        ivar_layout: core::ptr::null(),
        name: c"TestDragView".as_ptr(),
        base_methods: (&*method_list as *const PtrMethodList) as *const c_void,
        base_protocols: core::ptr::null(),
        ivars: core::ptr::null(),
    });
    let view_cls = Box::new(MachOObjcClass {
        isa: (&raw const OBJC_METACLASS_NSOBJECT) as *const MachOObjcClass,
        superclass: (&raw const OBJC_CLASS_NSVIEW) as *const MachOObjcClass,
        cache: core::ptr::null_mut(),
        vtable: core::ptr::null(),
        data: (&*ro as *const MachOClassRo) as usize,
    });
    let view_obj = objc_alloc((&*view_cls as *const MachOObjcClass) as *mut c_void);
    let win_obj = objc_alloc((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void);

    WINDOW_FRAMES.lock().insert(
        win_obj as usize,
        darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 100.0, y: 200.0 },
            size: darwin_gui::coregraphics::CGSize {
                width: 800.0,
                height: 600.0,
            },
        },
    );
    WINDOW_VIEWS.lock()
        .insert(win_obj as usize, view_obj as usize);
    VIEW_TO_WINDOW.lock()
        .insert(view_obj as usize, win_obj as usize);

    // Also check pasteboardWithName: and NSImage initWithCGImage:size:
    let pb_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let drag_pb = pb_fn(
        (&raw const OBJC_CLASS_NSPASTEBOARD) as *mut c_void,
        c"pasteboardWithName:".as_ptr(),
        cf::create_cf_string_from_str("Apple CFPasteboard drag"),
    );
    assert_eq!(drag_pb as usize, (&raw const NSPASTEBOARD_DRAG_SINGLETON) as usize);

    let img_init: extern "C" fn(
        *mut c_void,
        *const c_char,
        *mut c_void,
    ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let cg_img = darwin_gui::coregraphics::cg_image_create(
        48,
        24,
        8,
        32,
        48 * 4,
        core::ptr::null(),
        0,
        core::ptr::null(),
        core::ptr::null(),
        false,
        0,
    );
    let ns_img = img_init(
        objc_alloc((&raw const OBJC_CLASS_NSIMAGE) as *mut c_void),
        c"initWithCGImage:size:".as_ptr(),
        cg_img,
    );
    let get_sz: extern "C" fn(*mut c_void, *const c_char) -> darwin_gui::coregraphics::CGSize =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let img_sz = get_sz(ns_img, c"size".as_ptr());
    assert_eq!((img_sz.width, img_sz.height), (48.0, 24.0));

    // 1) Normal drag lifecycle: begin -> move -> update -> drop
    CALL_LOG.lock().unwrap().clear();
    let begin_fn: extern "C" fn(
        *mut c_void,
        *const c_char,
        *mut c_void,
        *mut c_void,
        *mut c_void,
    ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let session = begin_fn(
        view_obj,
        c"beginDraggingSessionWithItems:event:source:".as_ptr(),
        core::ptr::null_mut(),
        core::ptr::null_mut(),
        view_obj,
    );
    assert!(!session.is_null());

    handle_drag_mouse_move(win_obj as usize, 150, 100, 0);
    assert_eq!(*LAST_LOC.lock().unwrap(), (150.0, 500.0));
    handle_drag_mouse_move(win_obj as usize, 320, 250, 0);
    finish_active_drag(Some((win_obj as usize, 320, 250, 0)), false);

    assert!(ACTIVE_DRAG.lock().unwrap().is_none());
    assert_eq!(LAST_PERFORM_MASK.load(Ordering::SeqCst), 1);
    assert_eq!(*LAST_LOC.lock().unwrap(), (320.0, 350.0));
    assert_eq!(*LAST_END_PT.lock().unwrap(), (420.0, 550.0));
    assert_eq!(LAST_END_OP.load(Ordering::SeqCst), 1);
    assert_eq!(
        CALL_LOG.lock().unwrap().as_slice(),
        &["sourceMask", "entered", "updated", "updated", "perform", "ended"]
    );

    // 2) Cancel path: begin -> move -> cancel -> exited + ended with op=0
    CALL_LOG.lock().unwrap().clear();
    LAST_END_OP.store(99, Ordering::SeqCst);
    let _session2 = begin_fn(
        view_obj,
        c"beginDraggingSessionWithItems:event:source:".as_ptr(),
        core::ptr::null_mut(),
        core::ptr::null_mut(),
        view_obj,
    );
    handle_drag_mouse_move(win_obj as usize, 200, 120, 0);
    finish_active_drag(None, true);
    assert!(ACTIVE_DRAG.lock().unwrap().is_none());
    assert_eq!(LAST_END_OP.load(Ordering::SeqCst), 0);
    assert_eq!(
        CALL_LOG.lock().unwrap().as_slice(),
        &["sourceMask", "entered", "exited", "ended"]
    );
}

#[test]
fn mouse_click_count_tracks_double_and_triple_clicks() {
    static TEST_LOCK: Mutex<()> = Mutex::new(());
    let _guard = TEST_LOCK.lock().unwrap();
    *LAST_CLICK.lock().unwrap() = None;

    assert_eq!(next_click_count(1, 1, 100, 200, 10.0), 1);
    assert_eq!(current_click_count(1, 1), 1);
    assert_eq!(next_click_count(1, 1, 103, 197, 10.2), 2);
    assert_eq!(current_click_count(1, 1), 2);
    assert_eq!(next_click_count(1, 1, 104, 198, 10.4), 3);
    assert_eq!(next_click_count(1, 1, 104, 198, 10.5), 3);
    // Exceeding 0.5s resets to 1
    assert_eq!(next_click_count(1, 1, 104, 198, 11.1), 1);
    // Exceeding 6px distance resets to 1
    assert_eq!(next_click_count(1, 1, 120, 198, 11.2), 1);
    // Changing window or button resets to 1
    assert_eq!(next_click_count(2, 1, 120, 198, 11.3), 1);
    assert_eq!(next_click_count(2, 3, 120, 198, 11.4), 1);
}

#[test]
fn next_event_matching_mask_until_date_idle_and_wake() {
    let _main_rl_guard = cf::MAIN_RL_TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let app = (&raw const NSAPP_SINGLETON) as *mut c_void;
    let sel = c"nextEventMatchingMask:untilDate:inMode:dequeue:".as_ptr();
    let zero_rect = darwin_gui::coregraphics::CGRect::default();

    // 1. a2 == 0 (untilDate == nil) must return promptly without blocking.
    let t0 = std::time::Instant::now();
    let ev0 = objc_msg_send_builtin(app, sel, usize::MAX as *mut c_void, 0, 0, 1, 0.0, 0.0, 0.0, 0.0, zero_rect);
    assert!(ev0.is_null());
    assert!(t0.elapsed() < std::time::Duration::from_millis(50));

    // 2. Non-zero future NSDate sleeps in wait_main_runloop and wakes promptly on cf_run_loop_wake_up.
    struct WaitState {
        before_waiting: AtomicBool,
        after_waiting: AtomicBool,
        done: AtomicBool,
    }
    let st = Box::into_raw(Box::new(WaitState {
        before_waiting: AtomicBool::new(false),
        after_waiting: AtomicBool::new(false),
        done: AtomicBool::new(false),
    }));
    extern "C" fn on_wait_obs(_obs: *mut c_void, activity: usize, info: *mut c_void) {
        let s = unsafe { &*(info as *const WaitState) };
        if activity == (1 << 5) {
            s.before_waiting.store(true, Ordering::Release);
        } else if activity == (1 << 6) {
            s.after_waiting.store(true, Ordering::Release);
        }
    }
    let obs_ctx = cf::CfRunLoopObserverContext {
        version: 0,
        info: st as *mut c_void,
        retain: core::ptr::null(),
        release: core::ptr::null(),
        copy_description: core::ptr::null(),
    };
    let main_rl = cf::cf_run_loop_get_main();
    let obs = cf::cf_run_loop_observer_create(
        core::ptr::null(),
        (1 << 5) | (1 << 6),
        1,
        0,
        on_wait_obs as *const () as usize,
        &raw const obs_ctx,
    );
    cf::cf_run_loop_add_observer(main_rl, obs, core::ptr::null());

    let st_addr = st as usize;
    let rl_addr = main_rl as usize;
    let waker = std::thread::spawn(move || {
        let s = unsafe { &*(st_addr as *const WaitState) };
        while !s.done.load(Ordering::Acquire) {
            if s.before_waiting.load(Ordering::Acquire) {
                cf::cf_run_loop_wake_up(rl_addr as *mut c_void);
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    });

    let distant_future = (&raw const NSDATE_DISTANT_FUTURE_SINGLETON) as usize;
    let t1 = std::time::Instant::now();
    for _ in 0..4 {
        let ev = objc_msg_send_builtin(
            app,
            sel,
            usize::MAX as *mut c_void,
            distant_future,
            0,
            1,
            0.0,
            0.0,
            0.0,
            0.0,
            zero_rect,
        );
        assert!(ev.is_null());
        let s = unsafe { &*st };
        if s.before_waiting.load(Ordering::Acquire) && s.after_waiting.load(Ordering::Acquire) {
            break;
        }
    }
    let elapsed = t1.elapsed();
    unsafe { (*st).done.store(true, Ordering::Release) };
    waker.join().unwrap();

    let s = unsafe { &*st };
    assert!(s.before_waiting.load(Ordering::Acquire));
    assert!(s.after_waiting.load(Ordering::Acquire));
    assert!(elapsed < std::time::Duration::from_millis(200));

    cf::cf_run_loop_remove_observer(main_rl, obs, core::ptr::null());
    cf::cf_run_loop_observer_invalidate(obs);
    cf::cf_release(obs);
    unsafe { drop(Box::from_raw(st)) };
}

#[test]
fn runtime_class_pair_inheritance_and_nsfont_work() {
    assert_eq!(
        OBJC_CLASS_NSBUTTON.superclass,
        &raw const crate::objc_extra::OBJC_CLASS_NSCONTROL
    );
    assert_eq!(
        OBJC_CLASS_NSPOPUPBUTTON.superclass,
        &raw const crate::objc_extra::OBJC_CLASS_NSCONTROL
    );
    assert_eq!(
        OBJC_CLASS_NSTEXTFIELD.superclass,
        &raw const crate::objc_extra::OBJC_CLASS_NSCONTROL
    );

    let sub = objc_allocate_class_pair(
        &raw const crate::objc_extra::OBJC_CLASS_NSBOX,
        c"M3TestBoxSubclass".as_ptr(),
        0,
    );
    assert!(!sub.is_null());
    let sub_meta = object_get_class(sub as *const *const ObjcClass);
    assert_ne!(
        sub_meta as *const ObjcClass,
        &raw const OBJC_METACLASS_NSOBJECT
    );
    assert_eq!(
        class_get_superclass(sub_meta),
        &raw const crate::objc_extra::OBJC_META_NSBOX
    );
    objc_register_class_pair(sub);
    assert_eq!(
        objc_look_up_class(c"M3TestBoxSubclass".as_ptr()),
        sub as *const c_void
    );

    let inst = objc_alloc(sub);
    assert_ne!(
        objc_opt_is_kind_of_class(inst, (&raw const OBJC_CLASS_NSVIEW) as *const c_void),
        0
    );

    // Verify lookup_imp_from_class walks through OBJC_CLASS_MAGIC built-in classes
    extern "C" fn dummy_view_imp() {}
    objc_class_add_method(
        (&raw const OBJC_CLASS_NSVIEW) as *mut c_void,
        c"m3TestCategoryMethod".as_ptr(),
        dummy_view_imp as *const c_void,
        c"v@:".as_ptr(),
    );
    assert_eq!(
        lookup_imp_from_class(sub as *const MachOObjcClass, "m3TestCategoryMethod"),
        dummy_view_imp as *const () as usize
    );

    // Verify NSFont systemFontOfSize:weight: and pointSize
    let font = objc_nsfont_system_weight(
        (&raw const OBJC_CLASS_NSFONT) as *mut c_void,
        c"systemFontOfSize:weight:".as_ptr(),
        15.0,
        0.4,
    );
    assert!(!font.is_null());
    assert_eq!(
        objc_opt_is_kind_of_class(font, (&raw const OBJC_CLASS_NSFONT) as *const c_void),
        1
    );
    assert!((objc_nsfont_point_size(font, c"pointSize".as_ptr()) - 15.0).abs() < 1e-6);
}

#[test]
fn info_plist_string_is_strict_about_value_type() {
    let xml = r#"<plist><dict>
        <key>NSMainNibFile</key>
        <string>QLab</string>
        <key>NSAppleScriptEnabled</key><true/>
        <key>NSPrincipalClass</key>  <string>Q&amp;Lab</string>
    </dict></plist>"#;
    assert_eq!(info_plist_string(xml, "NSMainNibFile").as_deref(), Some("QLab"));
    assert_eq!(info_plist_string(xml, "NSPrincipalClass").as_deref(), Some("Q&Lab"));
    // A boolean must not be mistaken for the next <string> in the document.
    assert_eq!(info_plist_string(xml, "NSAppleScriptEnabled"), None);
    assert_eq!(info_plist_string(xml, "Missing"), None);
}

#[test]
fn nib_outlets_wire_guest_setters_and_ivars() {
    #[repr(C)]
    struct PtrMethodEntry {
        name: *const c_char,
        types: *const c_char,
        imp: usize,
    }
    #[repr(C)]
    struct PtrMethodList {
        entsize_and_flags: u32,
        count: u32,
        entries: [PtrMethodEntry; 1],
    }
    #[repr(C)]
    struct IvarEntry {
        offset: *const u32,
        name: *const c_char,
        types: *const c_char,
        alignment: u32,
        size: u32,
    }
    #[repr(C)]
    struct IvarList {
        entsize: u32,
        count: u32,
        entries: [IvarEntry; 2],
    }
    static SETTER_ARG: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn set_helper_imp(_s: *mut c_void, _sel: *const c_char, v: *mut c_void) {
        SETTER_ARG.store(v as usize, Ordering::SeqCst);
    }
    static OFF_WINDOW: u32 = 16;
    static OFF_CTRL: u32 = 24;

    let methods = Box::new(PtrMethodList {
        entsize_and_flags: 24,
        count: 1,
        entries: [PtrMethodEntry {
            name: c"setHelper:".as_ptr(),
            types: c"v@:@".as_ptr(),
            imp: set_helper_imp as *const () as usize,
        }],
    });
    let ivars = Box::new(IvarList {
        entsize: 32,
        count: 2,
        entries: [
            IvarEntry {
                offset: &raw const OFF_WINDOW,
                name: c"_eulaWindow".as_ptr(),
                types: c"@".as_ptr(),
                alignment: 3,
                size: 8,
            },
            IvarEntry {
                offset: &raw const OFF_CTRL,
                name: c"aboutController".as_ptr(),
                types: c"@".as_ptr(),
                alignment: 3,
                size: 8,
            },
        ],
    });
    let ro = Box::new(MachOClassRo {
        flags: 0,
        instance_start: 8,
        instance_size: 64,
        reserved: 0,
        ivar_layout: core::ptr::null(),
        name: c"MacrunNibOwnerTest".as_ptr(),
        base_methods: (&*methods as *const PtrMethodList) as *const c_void,
        base_protocols: core::ptr::null(),
        ivars: (&*ivars as *const IvarList) as *const c_void,
    });
    let cls = Box::new(MachOObjcClass {
        isa: (&raw const OBJC_META_NSAPPLICATION) as *const MachOObjcClass,
        superclass: (&raw const OBJC_CLASS_NSAPPLICATION) as *const MachOObjcClass,
        cache: core::ptr::null_mut(),
        vtable: core::ptr::null(),
        data: (&*ro as *const MachOClassRo) as usize,
    });
    let cls_ptr = (&*cls as *const MachOObjcClass) as *mut c_void;
    assert!(class_inherits_from(
        cls_ptr,
        (&raw const OBJC_CLASS_NSAPPLICATION) as *const c_void
    ));
    assert!(!class_inherits_from(
        cls_ptr,
        (&raw const OBJC_CLASS_NSWINDOW) as *const c_void
    ));
    assert_eq!(macho_class_name(cls_ptr as usize), Some("MacrunNibOwnerTest"));
    assert_eq!(find_ivar_offset(cls_ptr, &["eulaWindow", "_eulaWindow"]), Some(16));

    let owner = objc_alloc(cls_ptr);
    let dst_a = 0x7100_0010usize as *mut c_void;
    let dst_b = 0x7100_0020usize as *mut c_void;
    let dst_c = 0x7100_0030usize as *mut c_void;
    assert!(connect_nib_outlet(owner, "helper", dst_a));
    assert_eq!(SETTER_ARG.load(Ordering::SeqCst), dst_a as usize);
    assert!(connect_nib_outlet(owner, "eulaWindow", dst_b));
    assert!(connect_nib_outlet(owner, "aboutController", dst_c));
    unsafe {
        assert_eq!(*((owner as usize + 16) as *const usize), dst_b as usize);
        assert_eq!(*((owner as usize + 24) as *const usize), dst_c as usize);
    }
    assert!(!connect_nib_outlet(owner, "noSuchOutlet", dst_a));
}

#[test]
fn tier1_2_3_undo_autolayout_tabview_and_nsimage() {
    // Tier 1: NSImage initWithData: decodes a 1x1 PNG into a valid CGImageRef
    const PNG_1X1: &[u8] = &[
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A,
        0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
        0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01,
        0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
        0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41,
        0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
        0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99,
        0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
        0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
    ];
    let data = cf::cf_data_create(core::ptr::null(), PNG_1X1.as_ptr(), PNG_1X1.len() as isize);
    let img = objc_alloc((&raw const OBJC_CLASS_NSIMAGE) as *mut c_void);
    let _ = msg_send1(img, sel_register_name(c"initWithData:".as_ptr()), data);
    let cg = msg_send0(img, c"CGImageForProposedRect:context:hints:");
    assert!(!cg.is_null(), "NSImage initWithData: should produce CGImageRef");
    assert_eq!(darwin_gui::coregraphics::cg_image_get_width(cg), 1);

    // Tier 2: NSUndoManager registerUndo -> undo -> redo
    let um = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    assert_eq!(msg_send0(um, c"canUndo") as usize, 0);
    let dummy = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    let sel_reg = sel_register_name(c"registerUndoWithTarget:selector:object:".as_ptr());
    let f_reg: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *const c_char, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let _ = f_reg(um, sel_reg, dummy, sel_register_name(c"description".as_ptr()), core::ptr::null_mut());
    assert_eq!(msg_send0(um, c"canUndo") as usize, 1);
    let _ = msg_send0(um, c"undo");
    assert_eq!(msg_send0(um, c"canUndo") as usize, 0);
    assert_eq!(msg_send0(um, c"canRedo") as usize, 1);
    let _ = msg_send0(um, c"redo");
    assert_eq!(msg_send0(um, c"canUndo") as usize, 1);

    // Tier 3: NSTabView switching
    let tv = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    let t0 = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    let t1 = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    let _ = msg_send1(tv, sel_register_name(c"addTabViewItem:".as_ptr()), t0);
    let _ = msg_send1(tv, sel_register_name(c"addTabViewItem:".as_ptr()), t1);
    assert_eq!(msg_send0(tv, c"numberOfTabViewItems") as usize, 2);
    let _ = msg_send1(tv, sel_register_name(c"selectTabViewItemAtIndex:".as_ptr()), 1usize as *mut c_void);
    assert_eq!(msg_send0(tv, c"selectedTabViewItem"), t1);

    // Tier 3: NSLayoutConstraint solver
    let v1 = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    LAYOUT_CONSTRAINTS.lock().insert(
        0x7999_0001,
        LayoutConstraintSpec {
            first_item: v1 as usize,
            first_attr: 7, // Width
            relation: 0,
            second_item: 0,
            second_attr: 0,
            multiplier: 1.0,
            constant: 240.0,
            active: true,
        },
    );
    apply_active_layout_constraints(&[0x7999_0001]);
    let r = WINDOW_FRAMES.lock().get(&(v1 as usize)).copied().unwrap();
    assert!((r.size.width - 240.0).abs() < 1e-6);

    // Next-Wave: Opt-in Metal->Vulkan MTLDevice exposes real GPU name + command queue
    let dev = create_vulkan_mtl_device("AMD Radeon Vulkan");
    let name_cf = msg_send0(dev, c"name");
    assert_eq!(cf::read_cf_string(name_cf).as_deref(), Some("AMD Radeon Vulkan"));
    let cq = msg_send0(dev, c"newCommandQueue");
    assert!(!cq.is_null());

    // Next-Wave: AVPlayer lifecycle
    let dummy_item = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    let player = msg_send1(
        (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void,
        sel_register_name(c"playerWithPlayerItem:".as_ptr()),
        dummy_item,
    );
    assert_eq!(msg_send0(player, c"currentItem"), dummy_item);
    let _ = msg_send0(player, c"play");
    assert_eq!(crate::avfoundation::is_player_playing(player as usize), Some(true));
    let _ = msg_send0(player, c"pause");
    assert_eq!(crate::avfoundation::is_player_playing(player as usize), Some(false));

    // Xcode 27.2 AppKit NSOutlineView / NSTableView contract tests
    let ov = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
    let item0 = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    let item1 = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    OUTLINE_ROW_ITEMS.lock()
        .insert(ov as usize, vec![item0 as usize, item1 as usize]);
    assert_eq!(msg_send1(ov, sel_register_name(c"itemAtRow:".as_ptr()), 1usize as *mut c_void), item1);
    assert_eq!(msg_send1(ov, sel_register_name(c"rowForItem:".as_ptr()), item1) as isize, 1);
    assert_eq!(msg_send1(ov, sel_register_name(c"childIndexForItem:".as_ptr()), item0) as isize, 0);
    assert_eq!(msg_send0(ov, c"numberOfSelectedRows") as usize, 0);
    let iset = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    INDEX_SETS.lock().insert(iset as usize, vec![1]);
    let f_sel: extern "C" fn(*mut c_void, *const c_char, *mut c_void, u8) =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    f_sel(ov, sel_register_name(c"selectRowIndexes:byExtendingSelection:".as_ptr()), iset, 0);
    assert_eq!(msg_send0(ov, c"numberOfSelectedRows") as usize, 1);
    assert_eq!(msg_send1(ov, sel_register_name(c"isRowSelected:".as_ptr()), 1usize as *mut c_void) as usize, 1);
    assert_eq!(msg_send1(ov, sel_register_name(c"isRowSelected:".as_ptr()), 0usize as *mut c_void) as usize, 0);
    let _ = msg_send1(ov, sel_register_name(c"expandItem:".as_ptr()), item0);
    assert_eq!(msg_send1(ov, sel_register_name(c"isItemExpanded:".as_ptr()), item0) as usize, 1);
    let _ = msg_send1(ov, sel_register_name(c"collapseItem:".as_ptr()), item0);
    assert_eq!(msg_send1(ov, sel_register_name(c"isItemExpanded:".as_ptr()), item0) as usize, 0);
    let _ = msg_send1(ov, sel_register_name(c"deselectRow:".as_ptr()), 1usize as *mut c_void);
    assert_eq!(msg_send0(ov, c"numberOfSelectedRows") as usize, 0);
}

#[test]
fn xcode27_nsobject_protocol_class_and_instance_methods() {
    let ns_obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    assert!(!ns_obj.is_null());
    assert_ne!(msg_send0(ns_obj, c"hash") as usize, 0);
    assert_eq!(msg_send0(ns_obj, c"isProxy") as usize, 0);
    assert_eq!(msg_send0(ns_obj, c"retainCount") as usize, 1);
    assert_eq!(msg_send0(ns_obj, c"allowsWeakReference") as usize, 1);
    assert_eq!(msg_send0(ns_obj, c"retainWeakReference") as usize, 1);
    assert_eq!(msg_send0(ns_obj, c"isNSObject__") as usize, 1);
    assert!(!msg_send0(ns_obj, c"zone").is_null());
    assert!(!msg_send0(ns_obj, c"classForCoder").is_null());

    let s = cf::create_cf_string_from_str("hello");
    assert_eq!(msg_send0(s, c"isNSString__") as usize, 1);
    assert_ne!(msg_send0(s, c"hash") as usize, 0);

    let desc_sel = sel_register_name(c"description".as_ptr());
    let performed = msg_send1(ns_obj, sel_register_name(c"performSelector:".as_ptr()), desc_sel as *mut c_void);
    assert!(!performed.is_null());

    let sig = msg_send1(ns_obj, sel_register_name(c"methodSignatureForSelector:".as_ptr()), desc_sel as *mut c_void);
    assert!(!sig.is_null());

    let cls = (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void;
    assert_eq!(msg_send1(cls, sel_register_name(c"isSubclassOfClass:".as_ptr()), cls) as usize, 1);
    let _ = msg_send1(cls, sel_register_name(c"setVersion:".as_ptr()), 7usize as *mut c_void);
    assert_eq!(msg_send0(cls, c"version") as usize, 7);
}

#[test]
fn nsurl_bookmark_roundtrip_and_nsthread_main_queue() {
    let nsurl_cls = (&raw const OBJC_CLASS_NSURL) as *mut c_void;
    let p = cf::create_cf_string_from_str("/tmp/test_audio.wav");
    let url = msg_send1(nsurl_cls, sel_register_name(c"fileURLWithPath:".as_ptr()), p);
    assert!(!url.is_null());

    let bm_sel = sel_register_name(
        c"bookmarkDataWithOptions:includingResourceValuesForKeys:relativeToURL:error:".as_ptr(),
    );
    let bm_fn: extern "C" fn(*mut c_void, *const c_char, usize, *mut c_void, *mut c_void, *mut *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let mut err: *mut c_void = core::ptr::null_mut();
    let bm = bm_fn(url, bm_sel, 0, core::ptr::null_mut(), core::ptr::null_mut(), &raw mut err);
    assert!(!bm.is_null());
    assert!(err.is_null());
    assert!(msg_send0(bm, c"length") as usize > 10);

    let res_sel = sel_register_name(
        c"URLByResolvingBookmarkData:options:relativeToURL:bookmarkDataIsStale:error:".as_ptr(),
    );
    let res_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void, usize, *mut c_void, *mut u8, *mut *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let mut stale: u8 = 1;
    let resolved = res_fn(nsurl_cls, res_sel, bm, 0, core::ptr::null_mut(), &raw mut stale, &raw mut err);
    assert!(!resolved.is_null());
    assert_eq!(stale, 0);
    let resolved_path = cf::read_cf_string(msg_send0(resolved, c"path")).unwrap_or_default();
    assert_eq!(resolved_path, "/tmp/test_audio.wav");

    // Test background thread queueing onto main thread selector queue
    let target = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    let desc_sel = sel_register_name(c"description".as_ptr());
    let p_sel = sel_register_name(c"performSelectorOnMainThread:withObject:waitUntilDone:".as_ptr());
    let pf: extern "C" fn(*mut c_void, *const c_char, *const c_char, *mut c_void, u8) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let t_u = target as usize;
    let p_u = p_sel as usize;
    let d_u = desc_sel as usize;
    let h = std::thread::spawn(move || {
        let _ = pf(t_u as *mut c_void, p_u as *const c_char, d_u as *const c_char, core::ptr::null_mut(), 1);
    });
    for _ in 0..40 {
        if drain_main_thread_selectors() > 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    h.join().unwrap();
}

#[test]
fn array0_mutable_copy_cfboolean_and_indexes_passing_test() {
    // 1. NS_ARRAY0_STRUCT mutableCopy produces a real mutable CFArray that survives insert + copy
    let a0 = (&raw const crate::objc_extra::NS_ARRAY0_STRUCT) as *mut c_void;
    let m = msg_send0(a0, c"mutableCopy");
    assert_ne!(m, a0);
    let item = cf::create_cf_string_from_str("Patch 1");
    let ins_sel = sel_register_name(c"insertObject:atIndex:".as_ptr());
    let ins_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void, usize) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    ins_fn(m, ins_sel, item, 0);
    let snap = msg_send0(m, c"copy");
    assert_ne!(snap, m);
    assert_eq!(msg_send0(snap, c"count") as usize, 1);

    // Mutating m further does not mutate snap
    let item2 = cf::create_cf_string_from_str("Patch 2");
    ins_fn(m, ins_sel, item2, 1);
    assert_eq!(msg_send0(m, c"count") as usize, 2);
    assert_eq!(msg_send0(snap, c"count") as usize, 1);

    // 2. CFBoolean direct struct (___kCFBooleanTrue / ___kCFBooleanFalse) boolValue
    let b_true = cf::K_CF_BOOLEAN_TRUE.0 as *mut c_void;
    let b_false = cf::K_CF_BOOLEAN_FALSE.0 as *mut c_void;
    assert_eq!(msg_send0(b_true, c"boolValue") as usize, 1);
    assert_eq!(msg_send0(b_false, c"boolValue") as usize, 0);
    assert_eq!(msg_send0(b_true, c"integerValue") as usize, 1);

    // 3. indexesOfObjectsPassingTest: invokes predicate block
    #[repr(C)]
    struct TestBlock {
        isa: usize,
        flags: i32,
        reserved: i32,
        invoke: usize,
    }
    extern "C" fn match_patch2(_blk: *mut c_void, obj: *mut c_void, _idx: usize, _stop: *mut u8) -> u8 {
        if cf::read_cf_string(obj).as_deref() == Some("Patch 2") { 1 } else { 0 }
    }
    let blk = TestBlock {
        isa: 0,
        flags: 0,
        reserved: 0,
        invoke: match_patch2 as *const () as usize,
    };
    let idx_sel = sel_register_name(c"indexesOfObjectsPassingTest:".as_ptr());
    let idx_set = msg_send1(m, idx_sel, (&raw const blk) as *mut c_void);
    assert_eq!(msg_send0(idx_set, c"count") as usize, 1);
    let contains_sel = sel_register_name(c"containsIndex:".as_ptr());
    assert_eq!(msg_send1(idx_set, contains_sel, 1usize as *mut c_void) as usize, 1);
    assert_eq!(msg_send1(idx_set, contains_sel, 0usize as *mut c_void) as usize, 0);
}

#[test]
fn number_with_float_preserves_f32_abi_and_audio_sink_matching() {
    let nsnum_cls = (&raw const OBJC_CLASS_NSNUMBER) as *mut c_void;
    let sel_f = sel_register_name(c"numberWithFloat:".as_ptr());
    let send_f32: extern "C" fn(*mut c_void, *const c_char, f32) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let num = send_f32(nsnum_cls, sel_f, 1.0_f32);
    let val = read_ns_number_f64(num).expect("numberWithFloat:1.0 should decode");
    assert!((val - 1.0).abs() < 1e-6, "expected 1.0, got {val}");

    let num_half = send_f32(nsnum_cls, sel_f, 0.5_f32);
    let val_half = read_ns_number_f64(num_half).expect("numberWithFloat:0.5 should decode");
    assert!((val_half - 0.5).abs() < 1e-6, "expected 0.5, got {val_half}");

    let devs = vec![
        crate::host_bridges::HostAudioDevice {
            device_id: 100,
            node_name: "alsa_output.pci-0000_0c_00.1.hdmi-stereo-extra3".into(),
            description: "Navi 48 HDMI/DP Audio Controller Digital Stereo (HDMI 4) [TD1655]".into(),
            manufacturer: "HDMI / DisplayPort".into(),
            sample_rate: 48000.0,
            output_channels: 2,
            input_channels: 0,
            is_default_output: false,
            is_default_input: false,
        },
        crate::host_bridges::HostAudioDevice {
            device_id: 101,
            node_name: "alsa_output.usb-Solid_State_Logic_SSL_2_-00.HiFi__Line2__sink".into(),
            description: "SSL 2+ Line Outputs 3 + 4".into(),
            manufacturer: "Solid State Logic".into(),
            sample_rate: 48000.0,
            output_channels: 2,
            input_channels: 0,
            is_default_output: false,
            is_default_input: false,
        },
        crate::host_bridges::HostAudioDevice {
            device_id: 102,
            node_name: "alsa_output.usb-Solid_State_Logic_SSL_2_-00.HiFi__Line1__sink".into(),
            description: "SSL 2+ Line Outputs 1/L + 2/R".into(),
            manufacturer: "Solid State Logic".into(),
            sample_rate: 48000.0,
            output_channels: 2,
            input_channels: 0,
            is_default_output: true,
            is_default_input: false,
        },
    ];
    assert_eq!(
        match_host_audio_sink_in(
            "Navi 48 HDMI/DP Audio Controller Digital Stereo (HDMI 4) [TD1655] - (2 Out)",
            &devs
        )
        .as_deref(),
        Some("alsa_output.pci-0000_0c_00.1.hdmi-stereo-extra3")
    );
    assert_eq!(
        match_host_audio_sink_in("SSL 2+ Line Outputs 3 + 4 - (2 Out)", &devs).as_deref(),
        Some("alsa_output.usb-Solid_State_Logic_SSL_2_-00.HiFi__Line2__sink")
    );
    assert_eq!(
        match_host_audio_sink_in("SSL 2+ Line Outputs 1/L + 2/R - (2 Out) - (disconnected)", &devs)
            .as_deref(),
        Some("alsa_output.usb-Solid_State_Logic_SSL_2_-00.HiFi__Line1__sink")
    );
}

#[test]
fn dealloc_purges_per_instance_side_tables() {
    let view = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
    let ptr = view as usize;
    VIEW_TAGS.lock().insert(ptr, 42);
    VIEW_DISABLED.lock().insert(ptr);
    BUTTON_STATES.lock().insert(ptr, 1);
    ASSOC_OBJECTS.lock().insert((ptr, 0x9999), 0x1234);

    let _ = msg_send0(view, c"dealloc");

    assert!(!VIEW_TAGS.lock().contains_key(&ptr));
    assert!(!VIEW_DISABLED.lock().contains(&ptr));
    assert!(!BUTTON_STATES.lock().contains_key(&ptr));
    assert!(!ASSOC_OBJECTS.lock().contains_key(&(ptr, 0x9999)));
}

#[test]
fn content_view_superview_returns_window_frame_view_for_convert_rect() {
    let win = objc_alloc((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void);
    let view = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
    let initial = darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint { x: 100.0, y: 200.0 },
        size: darwin_gui::coregraphics::CGSize {
            width: 735.0,
            height: 245.0,
        },
    };
    WINDOW_FRAMES.lock().insert(win as usize, initial);
    let _ = msg_send1(win, c"setContentView:".as_ptr(), view);

    let fv = msg_send0(view, c"superview");
    assert!(!fv.is_null());
    assert_eq!(msg_send0(fv, c"superview"), core::ptr::null_mut());
    assert_eq!(msg_send0(fv, c"window"), win);

    // `[fv subviews]` includes `contentView`
    let subs = msg_send0(fv, c"subviews");
    assert!(!subs.is_null());
    assert_eq!(cf::cf_array_get_count(subs), 1);
    assert_eq!(cf::cf_array_get_value_at_index(subs, 0) as *mut c_void, view);

    let zero_rect = darwin_gui::coregraphics::CGRect::default();
    let mut fv_frame = zero_rect;
    objc_msg_send_stret(
        (&raw mut fv_frame) as *mut c_void,
        fv,
        c"frame".as_ptr(),
        0,
        0,
        0,
        zero_rect,
    );
    assert_eq!(fv_frame.origin.x, 0.0);
    assert_eq!(fv_frame.origin.y, 0.0);
    assert_eq!(fv_frame.size.width, 735.0);
    assert_eq!(fv_frame.size.height, 245.0);

    let mut fv_bounds = zero_rect;
    objc_msg_send_stret(
        (&raw mut fv_bounds) as *mut c_void,
        fv,
        c"bounds".as_ptr(),
        0,
        0,
        0,
        zero_rect,
    );
    assert_eq!(fv_bounds.size.width, 735.0);
    assert_eq!(fv_bounds.size.height, 245.0);

    let mut view_frame = zero_rect;
    objc_msg_send_stret(
        (&raw mut view_frame) as *mut c_void,
        view,
        c"frame".as_ptr(),
        0,
        0,
        0,
        zero_rect,
    );
    let mut conv_rect = zero_rect;
    objc_msg_send_stret(
        (&raw mut conv_rect) as *mut c_void,
        fv,
        c"convertRect:toView:".as_ptr(),
        0,
        0,
        0,
        view_frame,
    );
    assert_eq!(conv_rect.origin.x, 0.0);
    assert_eq!(conv_rect.origin.y, 0.0);
    assert_eq!(conv_rect.size.width, 735.0);
    assert_eq!(conv_rect.size.height, 245.0);

    let mut scr_rect = zero_rect;
    objc_msg_send_stret(
        (&raw mut scr_rect) as *mut c_void,
        win,
        c"convertRectToScreen:".as_ptr(),
        0,
        0,
        0,
        conv_rect,
    );
    assert_eq!(scr_rect.size.width, 735.0);
    assert_eq!(scr_rect.size.height, 245.0);

    // Resizing the window keeps `[fv frame]` synced automatically.
    let set_frame_fn: extern "C" fn(
        *mut c_void,
        *const c_char,
        usize,
        usize,
        usize,
        f64,
        f64,
        f64,
        f64,
        darwin_gui::coregraphics::CGRect,
    ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let resized = darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint { x: 50.0, y: 60.0 },
        size: darwin_gui::coregraphics::CGSize {
            width: 1280.0,
            height: 720.0,
        },
    };
    set_frame_fn(
        win,
        c"setFrame:display:".as_ptr(),
        1,
        0,
        0,
        0.0,
        0.0,
        0.0,
        0.0,
        resized,
    );
    let mut fv_frame_after = zero_rect;
    objc_msg_send_stret(
        (&raw mut fv_frame_after) as *mut c_void,
        fv,
        c"frame".as_ptr(),
        0,
        0,
        0,
        zero_rect,
    );
    assert_eq!(fv_frame_after.origin.x, 0.0);
    assert_eq!(fv_frame_after.origin.y, 0.0);
    assert_eq!(fv_frame_after.size.width, 1280.0);
    assert_eq!(fv_frame_after.size.height, 720.0);

    let fv_ptr = fv as usize;
    let win_ptr = win as usize;
    let _ = msg_send0(win, c"dealloc");
    assert!(!WINDOW_FRAME_VIEWS.lock().contains_key(&win_ptr));
    assert!(!FRAME_VIEW_TO_WINDOW.lock().contains_key(&fv_ptr));
}

#[test]
fn nsmenu_update_skips_menu_will_open_and_prevents_recursion() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEEDS_UPDATE_COUNT: AtomicUsize = AtomicUsize::new(0);
    static WILL_OPEN_COUNT: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn menu_needs_update(_self: *mut c_void, _sel: *const c_char, menu: *mut c_void) {
        NEEDS_UPDATE_COUNT.fetch_add(1, Ordering::SeqCst);
        let _ = msg_send0(menu, c"update");
    }
    extern "C" fn menu_will_open(_self: *mut c_void, _sel: *const c_char, menu: *mut c_void) {
        WILL_OPEN_COUNT.fetch_add(1, Ordering::SeqCst);
        let _ = msg_send0(menu, c"update");
    }

    NEEDS_UPDATE_COUNT.store(0, Ordering::SeqCst);
    WILL_OPEN_COUNT.store(0, Ordering::SeqCst);

    let cls = objc_allocate_class_pair(
        &raw const OBJC_CLASS_NSOBJECT,
        c"Phase9TestMenuDelegate".as_ptr(),
        0,
    );
    assert!(!cls.is_null());
    objc_class_add_method(
        cls,
        c"menuNeedsUpdate:".as_ptr(),
        menu_needs_update as *const c_void,
        c"v@:@".as_ptr(),
    );
    objc_class_add_method(
        cls,
        c"menuWillOpen:".as_ptr(),
        menu_will_open as *const c_void,
        c"v@:@".as_ptr(),
    );
    objc_register_class_pair(cls);

    let del = objc_alloc(cls);
    let menu = msg_send1(
        objc_alloc((&raw const OBJC_CLASS_NSMENU) as *mut c_void),
        c"initWithTitle:".as_ptr(),
        cf::create_cf_string_from_str("Phase9"),
    );
    let _ = msg_send1(menu, c"setDelegate:".as_ptr(), del);

    let _ = msg_send0(menu, c"update");
    assert_eq!(NEEDS_UPDATE_COUNT.load(Ordering::SeqCst), 1);
    assert_eq!(WILL_OPEN_COUNT.load(Ordering::SeqCst), 0);

    notify_menu_will_open(menu as usize);
    assert_eq!(NEEDS_UPDATE_COUNT.load(Ordering::SeqCst), 2);
    assert_eq!(WILL_OPEN_COUNT.load(Ordering::SeqCst), 1);
}

#[test]
fn phase10_nsopenglview_foundation_helpers_and_event_pressure() {
    // 1. NSOpenGLView inheritance, initWithFrame:pixelFormat:, openGLContext, currentVirtualScreen
    let gl_view_cls = (&raw const OBJC_CLASS_NSOPENGLVIEW) as *mut c_void;
    assert_eq!(
        objc_look_up_class(c"NSOpenGLView".as_ptr()),
        gl_view_cls as *const c_void
    );
    let pf_attrs: [c_int; 1] = [0];
    let pf = msg_send1(
        objc_alloc((&raw const OBJC_CLASS_NSOPENGLPIXELFORMAT) as *mut c_void),
        c"initWithAttributes:".as_ptr(),
        pf_attrs.as_ptr() as *mut c_void,
    );
    assert!(!pf.is_null());

    let init_gl_fn: extern "C" fn(
        *mut c_void,
        *const c_char,
        *mut c_void,
        usize,
        usize,
        f64,
        f64,
        f64,
        f64,
        darwin_gui::coregraphics::CGRect,
    ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let rect = darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint { x: 10.0, y: 20.0 },
        size: darwin_gui::coregraphics::CGSize {
            width: 320.0,
            height: 240.0,
        },
    };
    let gl_view = init_gl_fn(
        objc_alloc(gl_view_cls),
        c"initWithFrame:pixelFormat:".as_ptr(),
        pf,
        0,
        0,
        0.0,
        0.0,
        0.0,
        0.0,
        rect,
    );
    assert!(!gl_view.is_null());
    assert_eq!(
        objc_opt_is_kind_of_class(gl_view, (&raw const OBJC_CLASS_NSVIEW) as *const c_void),
        1
    );
    assert_eq!(msg_send0(gl_view, c"pixelFormat"), pf);
    let gl_ctx = msg_send0(gl_view, c"openGLContext");
    assert!(!gl_ctx.is_null());
    assert_eq!(msg_send0(gl_ctx, c"view"), gl_view);
    assert_eq!(msg_send0(gl_ctx, c"currentVirtualScreen") as usize, 0);

    // 2. NSProcessInfo activeProcessorCount
    let pi = msg_send0((&raw const OBJC_CLASS_NSPROCESSINFO) as *mut c_void, c"processInfo");
    assert!((msg_send0(pi, c"activeProcessorCount") as usize) >= 1);

    // 3. NSFileManager attributesOfItemAtPath:error:
    let tmp = std::env::temp_dir().join("macrun_phase10_attr_test.txt");
    std::fs::write(&tmp, b"hello!").unwrap();
    let fm = msg_send0(
        (&raw const OBJC_CLASS_NSFILEMANAGER) as *mut c_void,
        c"defaultManager",
    );
    let mut err: *mut c_void = 0x1234 as *mut c_void;
    let fn2: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let attrs = fn2(
        fm,
        c"attributesOfItemAtPath:error:".as_ptr(),
        cf::create_cf_string_from_str(tmp.to_str().unwrap()),
        (&raw mut err) as *mut c_void,
    );
    assert!(err.is_null());
    assert!(!attrs.is_null());
    let fsize_num = cf::cf_dictionary_get_value(attrs, cf::create_cf_string_from_str("NSFileSize"));
    let mut fsize = 0i64;
    assert_ne!(
        cf::cf_number_get_value(fsize_num, 4, (&raw mut fsize) as *mut c_void),
        0
    );
    assert_eq!(fsize, 6);
    let _ = std::fs::remove_file(&tmp);

    // 4. NSURL URLByAppendingPathComponent:
    let base_url = msg_send1(
        (&raw const OBJC_CLASS_NSURL) as *mut c_void,
        c"fileURLWithPath:".as_ptr(),
        cf::create_cf_string_from_str("/tmp/dir"),
    );
    let child_url = msg_send1(
        base_url,
        c"URLByAppendingPathComponent:".as_ptr(),
        cf::create_cf_string_from_str("clip.mov"),
    );
    let child_path = cf::read_cf_string(cf::cf_url_copy_file_system_path(child_url, 0)).unwrap();
    assert_eq!(child_path, "/tmp/dir/clip.mov");

    // 5. NSCharacterSet + stringByTrimmingCharactersInSet:
    let ws = msg_send0(
        (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void,
        c"whitespaceAndNewlineCharacterSet",
    );
    let trimmed = msg_send1(
        cf::create_cf_string_from_str("  resolume \n\t"),
        c"stringByTrimmingCharactersInSet:".as_ptr(),
        ws,
    );
    assert_eq!(cf::read_cf_string(trimmed).as_deref(), Some("resolume"));

    // 6. NSData initWithBase64EncodedString:options:
    let decoded = fn2(
        objc_alloc((&raw const OBJC_CLASS_NSDATA) as *mut c_void),
        c"initWithBase64EncodedString:options:".as_ptr(),
        cf::create_cf_string_from_str("UmVzb2x1bWU="),
        core::ptr::null_mut(),
    );
    let len = cf::cf_data_get_length(decoded) as usize;
    let ptr = cf::cf_data_get_byte_ptr(decoded);
    let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
    assert_eq!(bytes, b"Resolume");

    // 7. NSEvent pressure float ABI
    let ev_p: f32 = objc_event_pressure(core::ptr::null_mut(), c"pressure".as_ptr());
    assert_eq!(ev_p, 1.0);
}

#[test]
fn ns_directory_enumerator_lazy_skip_descendents_and_url_resource_values() {
    let root = std::env::temp_dir().join("macrun_phase11_enum_test");
    let _ = std::fs::remove_dir_all(&root);
    let sub = root.join("skip_me");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::write(root.join(".hidden"), b"h").unwrap();
    std::fs::write(root.join("top.txt"), b"topdata").unwrap();
    std::fs::write(sub.join("secret.txt"), b"nope").unwrap();

    let fm = msg_send0(
        (&raw const OBJC_CLASS_NSFILEMANAGER) as *mut c_void,
        c"defaultManager",
    );
    let en = msg_send1(
        fm,
        c"enumeratorAtPath:".as_ptr(),
        cf::create_cf_string_from_str(root.to_str().unwrap()),
    );
    assert!(!en.is_null());

    let mut seen = Vec::new();
    loop {
        let item = msg_send0(en, c"nextObject");
        if item.is_null() {
            break;
        }
        let s = cf::read_cf_string(item).unwrap();
        if s == "skip_me" {
            let _ = msg_send0(en, c"skipDescendents");
        }
        seen.push(s);
    }
    assert!(seen.contains(&"top.txt".to_string()));
    assert!(seen.contains(&".hidden".to_string()));
    assert!(seen.contains(&"skip_me".to_string()));
    assert!(!seen.iter().any(|s| s.contains("secret.txt")));

    let fn3: extern "C" fn(
        *mut c_void,
        *const c_char,
        *mut c_void,
        *mut c_void,
        *mut c_void,
    ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };

    let hidden_url = msg_send1(
        (&raw const OBJC_CLASS_NSURL) as *mut c_void,
        c"fileURLWithPath:".as_ptr(),
        cf::create_cf_string_from_str(root.join(".hidden").to_str().unwrap()),
    );
    let mut err: *mut c_void = 0x1234 as *mut c_void;
    assert_eq!(
        msg_send1(
            hidden_url,
            c"checkResourceIsReachableAndReturnError:".as_ptr(),
            (&raw mut err) as *mut c_void,
        ) as usize,
        1
    );
    assert!(err.is_null());

    let mut out_val: *mut c_void = core::ptr::null_mut();
    assert_eq!(
        fn3(
            hidden_url,
            c"getResourceValue:forKey:error:".as_ptr(),
            (&raw mut out_val) as *mut c_void,
            cf::create_cf_string_from_str("NSURLIsHiddenKey"),
            (&raw mut err) as *mut c_void,
        ) as usize,
        1
    );
    assert_eq!(cf::cf_boolean_get_value(out_val), 1);

    let top_url = msg_send1(
        (&raw const OBJC_CLASS_NSURL) as *mut c_void,
        c"fileURLWithPath:".as_ptr(),
        cf::create_cf_string_from_str(root.join("top.txt").to_str().unwrap()),
    );
    assert_eq!(
        fn3(
            top_url,
            c"getResourceValue:forKey:error:".as_ptr(),
            (&raw mut out_val) as *mut c_void,
            cf::create_cf_string_from_str("NSURLFileSizeKey"),
            (&raw mut err) as *mut c_void,
        ) as usize,
        1
    );
    let mut fsz = 0i64;
    assert_ne!(cf::cf_number_get_value(out_val, 4, (&raw mut fsz) as *mut c_void), 0);
    assert_eq!(fsz, 7);

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn nsdictionary_objects_for_keys_and_objects_and_keys() {
    let k1 = cf::create_cf_string_from_str("alpha");
    let k2 = cf::create_cf_string_from_str("beta");
    let v1 = cf::create_cf_string_from_str("one");
    let v2 = cf::create_cf_string_from_str("two");

    let keys_ptrs = [k1 as *const c_void, k2 as *const c_void];
    let vals_ptrs = [v1 as *const c_void, v2 as *const c_void];
    let keys_arr = cf::cf_array_create(core::ptr::null(), keys_ptrs.as_ptr(), 2, core::ptr::null());
    let vals_arr = cf::cf_array_create(core::ptr::null(), vals_ptrs.as_ptr(), 2, core::ptr::null());

    let fn2: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let d1 = fn2(
        (&raw const OBJC_CLASS_NSDICTIONARY) as *mut c_void,
        c"dictionaryWithObjects:forKeys:".as_ptr(),
        vals_arr,
        keys_arr,
    );
    assert_eq!(cf::cf_dictionary_get_count(d1), 2);
    assert_eq!(
        cf::read_cf_string(cf::cf_dictionary_get_value(d1, k1)).as_deref(),
        Some("one")
    );
    assert_eq!(
        cf::read_cf_string(cf::cf_dictionary_get_value(d1, k2)).as_deref(),
        Some("two")
    );

    let fn5: extern "C" fn(
        *mut c_void,
        *const c_char,
        *mut c_void,
        *mut c_void,
        *mut c_void,
        *mut c_void,
        *mut c_void,
    ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let d2 = fn5(
        (&raw const OBJC_CLASS_NSDICTIONARY) as *mut c_void,
        c"dictionaryWithObjectsAndKeys:".as_ptr(),
        v1,
        k1,
        v2,
        k2,
        core::ptr::null_mut(),
    );
    assert_eq!(cf::cf_dictionary_get_count(d2), 2);
    assert_eq!(
        cf::read_cf_string(cf::cf_dictionary_get_value(d2, k1)).as_deref(),
        Some("one")
    );
    assert_eq!(
        cf::read_cf_string(cf::cf_dictionary_get_value(d2, k2)).as_deref(),
        Some("two")
    );

    cf::cf_release(d2);
    cf::cf_release(d1);
    cf::cf_release(vals_arr);
    cf::cf_release(keys_arr);
    cf::cf_release(k1);
    cf::cf_release(k2);
    cf::cf_release(v1);
    cf::cf_release(v2);
}

#[test]
fn nsopengl_current_context_wraps_raw_cgl_context() {
    let attribs = [0i32];
    let mut pix = core::ptr::null_mut();
    let mut npix = 0i32;
    assert_eq!(
        darwin_gui::opengl::cgl_choose_pixel_format(attribs.as_ptr(), &raw mut pix, &raw mut npix),
        0
    );
    let mut cgl_ctx = core::ptr::null_mut();
    assert_eq!(
        darwin_gui::opengl::cgl_create_context(pix, core::ptr::null_mut(), &raw mut cgl_ctx),
        0
    );
    assert!(!cgl_ctx.is_null());
    assert_eq!(darwin_gui::opengl::cgl_set_current_context(cgl_ctx), 0);

    let ns_ctx = msg_send0(
        (&raw const OBJC_CLASS_NSOPENGLCONTEXT) as *mut c_void,
        c"currentContext",
    );
    assert!(!ns_ctx.is_null());
    let wrapped = msg_send0(ns_ctx, c"CGLContextObj");
    assert_eq!(wrapped, cgl_ctx);

    let _ = msg_send0(
        (&raw const OBJC_CLASS_NSOPENGLCONTEXT) as *mut c_void,
        c"clearCurrentContext",
    );
    assert!(
        msg_send0(
            (&raw const OBJC_CLASS_NSOPENGLCONTEXT) as *mut c_void,
            c"currentContext",
        )
        .is_null()
    );
    OPENGL_CONTEXTS.lock().remove(&(ns_ctx as usize));
    darwin_gui::opengl::cgl_release_context(cgl_ctx);
    darwin_gui::opengl::cgl_release_context(cgl_ctx);
    darwin_gui::opengl::cgl_release_pixel_format(pix);
}

#[test]
fn nsstring_file_system_representation_returns_utf8_path() {
    let s = cf::create_cf_string_from_str("/Users/user/Documents");
    let cptr = msg_send0(s, c"fileSystemRepresentation") as *const c_char;
    assert!(!cptr.is_null());
    let text = unsafe { core::ffi::CStr::from_ptr(cptr) }.to_str().unwrap();
    assert_eq!(text, "/Users/user/Documents");
}

#[test]
fn display_cocoa_frame_roundtrip_and_fullscreen_matching() {
    let mk = |id, name: &str, x, y, w, h, main| darwin_gui::x11_backend::HostDisplayInfo {
        display_id: id,
        name: name.to_string(),
        make: String::new(),
        model: String::new(),
        x,
        y,
        width: w,
        height: h,
        refresh_hz: 60.0,
        phys_w_mm: 500,
        phys_h_mm: 300,
        scale: 1.0,
        is_main: main,
    };
    let displays = vec![
        mk(1, "DP-2", 0, 0, 3440, 1440, true),
        mk(2, "DP-1", 0, -1440, 3440, 1440, false),
        mk(3, "HDMI-A-1", 3440, 0, 1920, 1080, false),
    ];
    let main_h = 1440.0;
    for d in &displays {
        let cf_rect = display_to_cocoa_frame(d, main_h);
        let top_x = cf_rect.origin.x.round() as i32;
        let top_y = (main_h - (cf_rect.origin.y + cf_rect.size.height)).round() as i32;
        assert_eq!((top_x, top_y), (d.x, d.y), "roundtrip origin for {}", d.name);
        // Borderless fullscreen window matches exact display_id
        assert_eq!(
            matching_fullscreen_display_id_in(cf_rect, 0, &displays, main_h),
            Some(d.display_id)
        );
        // Titled window does not trigger fullscreen display capture
        assert_eq!(
            matching_fullscreen_display_id_in(
                cf_rect,
                menubar::NS_WINDOW_STYLE_MASK_TITLED,
                &displays,
                main_h,
            ),
            None
        );
    }
    // Non-display-sized borderless window (e.g. popup menu) does not match
    let popup = darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint { x: 100.0, y: 200.0 },
        size: darwin_gui::coregraphics::CGSize {
            width: 300.0,
            height: 400.0,
        },
    };
    assert_eq!(matching_fullscreen_display_id_in(popup, 0, &displays, main_h), None);
}

#[test]
fn nsview_frame_did_change_notification_fires_on_post() {
    static HIT_OBJ: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn on_notif(_blk: *mut c_void, notif: *mut c_void) {
        let obj = msg_send0(notif, c"object");
        HIT_OBJ.store(obj as usize, Ordering::Release);
    }
    #[repr(C)]
    struct BlockDesc {
        reserved: usize,
        size: usize,
    }
    #[repr(C)]
    struct BlockLiteral {
        isa: *const c_void,
        flags: i32,
        reserved: i32,
        invoke: extern "C" fn(*mut c_void, *mut c_void),
        descriptor: *const BlockDesc,
    }
    static DESC: BlockDesc = BlockDesc {
        reserved: 0,
        size: core::mem::size_of::<BlockLiteral>(),
    };
    let mut stack_blk = BlockLiteral {
        isa: core::ptr::null(),
        flags: 0,
        reserved: 0,
        invoke: on_notif,
        descriptor: &raw const DESC,
    };
    let target_view = 0x55AA_1234usize as *mut c_void;
    let notif_name = cf::create_cf_string_from_str("NSViewFrameDidChangeNotification");
    let add_fn: extern "C" fn(
        *mut c_void,
        *const c_char,
        *mut c_void,
        *mut c_void,
        *mut c_void,
        *mut c_void,
    ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let token = add_fn(
        (&raw const NSNOTIFICATIONCENTER_SINGLETON) as *mut c_void,
        c"addObserverForName:object:queue:usingBlock:".as_ptr(),
        notif_name,
        target_view,
        core::ptr::null_mut(),
        (&raw mut stack_blk) as *mut c_void,
    );
    assert!(!token.is_null());

    HIT_OBJ.store(0, Ordering::Release);
    post_ns_notification("NSViewFrameDidChangeNotification", target_view);
    assert_eq!(HIT_OBJ.load(Ordering::Acquire), target_view as usize);

    let rem_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    rem_fn(
        (&raw const NSNOTIFICATIONCENTER_SINGLETON) as *mut c_void,
        c"removeObserver:".as_ptr(),
        token,
    );
}

#[test]
fn window_alpha_roundtrip_and_dealloc_purge() {
    let win = objc_alloc_init((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void);
    assert!(!win.is_null());

    let get_alpha: extern "C" fn(*mut c_void, *const c_char) -> f64 =
        unsafe { core::mem::transmute(objc_msg_send_fpret as *const ()) };
    let set_alpha: extern "C" fn(*mut c_void, *const c_char, f64) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };

    assert!((get_alpha(win, c"alphaValue".as_ptr()) - 1.0).abs() < 1e-6);
    set_alpha(win, c"setAlphaValue:".as_ptr(), 0.0);
    assert!((get_alpha(win, c"alphaValue".as_ptr()) - 0.0).abs() < 1e-6);
    set_alpha(win, c"setAlphaValue:".as_ptr(), 0.5);
    assert!((get_alpha(win, c"alphaValue".as_ptr()) - 0.5).abs() < 1e-6);

    cleanup_deallocated_objc_object(win as usize);
    assert!((get_alpha(win, c"alphaValue".as_ptr()) - 1.0).abs() < 1e-6);
}

#[test]
fn nsscreen_visible_frame_insets_for_desktop_chrome() {
    let scr = (&raw const NSSCREEN_MAIN_SINGLETON) as *mut c_void;
    let prev = WINDOW_FRAMES.lock().insert(
        scr as usize,
        darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
            size: darwin_gui::coregraphics::CGSize {
                width: 3440.0,
                height: 1440.0,
            },
        },
    );

    let zero_rect = darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
        size: darwin_gui::coregraphics::CGSize { width: 0.0, height: 0.0 },
    };
    let mut frame = zero_rect;
    let mut visible = zero_rect;
    objc_msg_send_stret(
        (&raw mut frame) as *mut c_void,
        scr,
        c"frame".as_ptr(),
        0,
        0,
        0,
        zero_rect,
    );
    objc_msg_send_stret(
        (&raw mut visible) as *mut c_void,
        scr,
        c"visibleFrame".as_ptr(),
        0,
        0,
        0,
        zero_rect,
    );

    if let Some(old) = prev {
        WINDOW_FRAMES.lock().insert(scr as usize, old);
    } else {
        WINDOW_FRAMES.lock().remove(&(scr as usize));
    }

    assert_eq!(frame.origin.y, 0.0);
    assert_eq!(frame.size.width, 3440.0);
    assert_eq!(frame.size.height, 1440.0);
    assert!(visible.origin.y > 0.0, "expected bottom dock reserve, got {:?}", visible);
    assert!(
        visible.size.height < frame.size.height - 80.0,
        "expected visibleFrame height inset below frame height, got frame={frame:?} visible={visible:?}"
    );
}

#[test]
fn sanitize_rect_and_window_geometry_preserve_zero_sized_rects() {
    use darwin_gui::coregraphics::{CGPoint, CGRect, CGSize};

    let zero = CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize { width: 0.0, height: 0.0 },
    };
    let s_zero = sanitize_rect(zero);
    assert_eq!((s_zero.origin.x, s_zero.origin.y, s_zero.size.width, s_zero.size.height), (0.0, 0.0, 0.0, 0.0));

    let anchor = CGRect {
        origin: CGPoint { x: 2423.0, y: 914.0 },
        size: CGSize { width: 0.0, height: 0.0 },
    };
    let s_anchor = sanitize_rect(anchor);
    assert_eq!(
        (s_anchor.origin.x, s_anchor.origin.y, s_anchor.size.width, s_anchor.size.height),
        (2423.0, 914.0, 0.0, 0.0)
    );

    // Invalid rects still fall back to (80, 80, 1280, 800)
    for bad in [
        CGRect {
            origin: CGPoint { x: f64::NAN, y: 0.0 },
            size: CGSize { width: 100.0, height: 100.0 },
        },
        CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize { width: -5.0, height: 100.0 },
        },
        CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize { width: 9000.0, height: 100.0 },
        },
        CGRect {
            origin: CGPoint { x: 200_000.0, y: 0.0 },
            size: CGSize { width: 100.0, height: 100.0 },
        },
    ] {
        let out = sanitize_rect(bad);
        assert_eq!((out.origin.x, out.origin.y, out.size.width, out.size.height), (80.0, 80.0, 1280.0, 800.0));
    }

    // Geometry conversion selectors preserve zero-sized and negative multi-monitor rects
    let test_win = objc_alloc((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void);
    let mut out_frame = zero;
    objc_msg_send_stret(
        (&raw mut out_frame) as *mut c_void,
        test_win,
        c"frameRectForContentRect:".as_ptr(),
        0,
        0,
        0,
        anchor,
    );
    assert_eq!(
        (out_frame.origin.x, out_frame.origin.y, out_frame.size.width, out_frame.size.height),
        (2423.0, 914.0, 0.0, 0.0)
    );

    let neg_monitor = CGRect {
        origin: CGPoint { x: -1920.0, y: -200.0 },
        size: CGSize { width: 0.0, height: 0.0 },
    };
    let mut constrained = zero;
    objc_msg_send_stret(
        (&raw mut constrained) as *mut c_void,
        test_win,
        c"constrainFrameRect:toScreen:".as_ptr(),
        0,
        0,
        0,
        neg_monitor,
    );
    assert_eq!(
        (constrained.origin.x, constrained.origin.y, constrained.size.width, constrained.size.height),
        (-1920.0, -200.0, 0.0, 0.0)
    );

    // initWithContentRect: + setFrame:display: store exact zero-sized frame instead of (80, 80, 1280, 800)
    let send_rect_fn: extern "C" fn(
        *mut c_void,
        *const c_char,
        usize,
        usize,
        usize,
        f64,
        f64,
        f64,
        f64,
        CGRect,
    ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let popup = objc_alloc((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void);
    send_rect_fn(
        popup,
        c"initWithContentRect:styleMask:backing:defer:".as_ptr(),
        0,
        2,
        1,
        0.0,
        0.0,
        0.0,
        0.0,
        zero,
    );
    let init_stored = WINDOW_FRAMES.lock().get(&(popup as usize)).copied().unwrap();
    assert_eq!(
        (init_stored.origin.x, init_stored.origin.y, init_stored.size.width, init_stored.size.height),
        (0.0, 0.0, 0.0, 0.0)
    );
    send_rect_fn(
        popup,
        c"setFrame:display:".as_ptr(),
        0,
        0,
        0,
        0.0,
        0.0,
        0.0,
        0.0,
        anchor,
    );
    let set_stored = WINDOW_FRAMES.lock().get(&(popup as usize)).copied().unwrap();
    assert_eq!(
        (set_stored.origin.x, set_stored.origin.y, set_stored.size.width, set_stored.size.height),
        (2423.0, 914.0, 0.0, 0.0)
    );
}

#[test]
fn file_panel_alloc_init_and_subclass_dispatch_async_completion_and_urls() {
    use std::sync::atomic::{AtomicIsize, AtomicUsize};

    const BLOCK_HAS_COPY_DISPOSE: i32 = 1 << 25;

    #[repr(C)]
    struct TestBlockDesc {
        reserved: usize,
        size: usize,
        copy: extern "C" fn(*mut c_void, *const c_void),
        dispose: extern "C" fn(*mut c_void),
    }

    #[repr(C)]
    struct TestBlock {
        isa: *const c_void,
        flags: std::sync::atomic::AtomicI32,
        reserved: i32,
        invoke: extern "C" fn(*mut c_void, isize),
        descriptor: *const TestBlockDesc,
        captured_panel: usize,
    }

    static COPY_COUNT: AtomicUsize = AtomicUsize::new(0);
    static DISPOSE_COUNT: AtomicUsize = AtomicUsize::new(0);
    static CALL_COUNT: AtomicUsize = AtomicUsize::new(0);
    static LAST_RESP: AtomicIsize = AtomicIsize::new(-999);
    static LAST_URL_COUNT: AtomicUsize = AtomicUsize::new(0);

    extern "C" fn copy_helper(_dst: *mut c_void, _src: *const c_void) {
        COPY_COUNT.fetch_add(1, Ordering::AcqRel);
    }
    extern "C" fn dispose_helper(_src: *mut c_void) {
        DISPOSE_COUNT.fetch_add(1, Ordering::AcqRel);
    }
    extern "C" fn completion_invoke(blk: *mut c_void, resp: isize) {
        let b = unsafe { &*(blk as *const TestBlock) };
        LAST_RESP.store(resp, Ordering::Release);
        let urls = msg_send0(b.captured_panel as *mut c_void, c"URLs");
        let cnt = if urls.is_null() {
            0
        } else {
            cf::cf_array_get_count(urls).max(0) as usize
        };
        LAST_URL_COUNT.store(cnt, Ordering::Release);
        CALL_COUNT.fetch_add(1, Ordering::AcqRel);
    }

    let send1 = |obj: *mut c_void, sel: &CStr, arg: *mut c_void| -> *mut c_void {
        msg_send1(obj, sel_register_name(sel.as_ptr()), arg)
    };
    let send2 = |obj: *mut c_void, sel: &CStr, a1: usize, a2: usize| -> *mut c_void {
        let f: extern "C" fn(*mut c_void, *const c_char, usize, usize) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        f(obj, sel_register_name(sel.as_ptr()), a1, a2)
    };

    let prev_env = std::env::var_os("MACRUN_FILE_DIALOG_RESPONSE");

    let open_panel = objc_alloc_init((&raw const OBJC_CLASS_NSOPENPANEL) as *mut c_void);
    let save_panel = objc_alloc_init((&raw const OBJC_CLASS_NSSAVEPANEL) as *mut c_void);
    assert!(!open_panel.is_null());
    assert!(!save_panel.is_null());

    // Dynamic JUCE-like subclass of NSOpenPanel allocated via class_createInstance + init
    let sub_cls = objc_allocate_class_pair(
        &raw const OBJC_CLASS_NSOPENPANEL,
        c"JUCEOpenPanelTest".as_ptr(),
        0,
    );
    assert!(!sub_cls.is_null());
    objc_register_class_pair(sub_cls);
    let sub_raw = crate::objc_extra::class_create_instance(sub_cls, 0);
    let sub_panel = msg_send0(sub_raw, c"init");
    assert!(!sub_panel.is_null());

    for panel in [open_panel, save_panel, sub_panel] {
        let title_cf = cf::create_cf_string_from_str("Choose Folder");
        send1(panel, c"setTitle:", title_cf);
        send1(panel, c"setCanChooseDirectories:", 1usize as *mut c_void);
        send1(panel, c"setCanChooseFiles:", core::ptr::null_mut());
        send1(panel, c"setAllowsMultipleSelection:", 1usize as *mut c_void);

        let st = FILE_PANELS.lock().get(&(panel as usize)).cloned().expect("panel state registered");
        assert_eq!(st.title, "Choose Folder");
        assert!(st.can_choose_dirs);
        assert!(!st.can_choose_files);
        assert!(st.allows_multiple);
    }

    // Synchronous runModal: OK and Cancel
    unsafe { std::env::set_var("MACRUN_FILE_DIALOG_RESPONSE", "/tmp") };
    let r_ok = msg_send0(open_panel, c"runModal") as isize;
    assert_eq!(r_ok, 1);
    let urls = msg_send0(open_panel, c"URLs");
    assert_eq!(cf::cf_array_get_count(urls), 1);
    let u0 = cf::cf_array_get_value_at_index(urls, 0) as *mut c_void;
    let scheme = msg_send0(u0, c"scheme");
    assert_eq!(cf::read_cf_string(scheme).as_deref(), Some("file"));
    let path = msg_send0(u0, c"path");
    assert_eq!(cf::read_cf_string(path).as_deref(), Some("/tmp"));

    unsafe { std::env::set_var("MACRUN_FILE_DIALOG_RESPONSE", "") };
    let r_cancel = msg_send0(open_panel, c"runModal") as isize;
    assert_eq!(r_cancel, 0);

    // Async beginWithCompletionHandler: with stack block (BLOCK_HAS_COPY_DISPOSE)
    let desc = TestBlockDesc {
        reserved: 0,
        size: core::mem::size_of::<TestBlock>(),
        copy: copy_helper,
        dispose: dispose_helper,
    };
    let wait_for_calls = |expected: usize| {
        for _ in 0..200 {
            let _ = cf::pump_main_runloop();
            if CALL_COUNT.load(Ordering::Acquire) >= expected {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!(
            "timed out waiting for completion block call {expected}, got {}",
            CALL_COUNT.load(Ordering::Acquire)
        );
    };

    COPY_COUNT.store(0, Ordering::Release);
    DISPOSE_COUNT.store(0, Ordering::Release);
    CALL_COUNT.store(0, Ordering::Release);

    unsafe { std::env::set_var("MACRUN_FILE_DIALOG_RESPONSE", "/tmp") };
    let mut stack_blk_ok = TestBlock {
        isa: core::ptr::null(),
        flags: std::sync::atomic::AtomicI32::new(BLOCK_HAS_COPY_DISPOSE),
        reserved: 0,
        invoke: completion_invoke,
        descriptor: &desc,
        captured_panel: sub_panel as usize,
    };
    let _ = send1(
        sub_panel,
        c"beginWithCompletionHandler:",
        (&raw mut stack_blk_ok) as *mut c_void,
    );
    // Must have copied the stack block immediately before returning.
    assert_eq!(COPY_COUNT.load(Ordering::Acquire), 1);
    wait_for_calls(1);
    assert_eq!(LAST_RESP.load(Ordering::Acquire), 1);
    assert_eq!(LAST_URL_COUNT.load(Ordering::Acquire), 1);
    assert_eq!(DISPOSE_COUNT.load(Ordering::Acquire), 1);

    // Async beginSheetModalForWindow:completionHandler: with Cancel
    unsafe { std::env::set_var("MACRUN_FILE_DIALOG_RESPONSE", "") };
    let mut stack_blk_cancel = TestBlock {
        isa: core::ptr::null(),
        flags: std::sync::atomic::AtomicI32::new(BLOCK_HAS_COPY_DISPOSE),
        reserved: 0,
        invoke: completion_invoke,
        descriptor: &desc,
        captured_panel: sub_panel as usize,
    };
    let dummy_win = objc_alloc_init((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void);
    let _ = send2(
        sub_panel,
        c"beginSheetModalForWindow:completionHandler:",
        dummy_win as usize,
        (&raw mut stack_blk_cancel) as usize,
    );
    assert_eq!(COPY_COUNT.load(Ordering::Acquire), 2);
    wait_for_calls(2);
    assert_eq!(LAST_RESP.load(Ordering::Acquire), 0);
    assert_eq!(LAST_URL_COUNT.load(Ordering::Acquire), 0);
    assert_eq!(DISPOSE_COUNT.load(Ordering::Acquire), 2);

    // Restore env var
    unsafe {
        match prev_env {
            Some(v) => std::env::set_var("MACRUN_FILE_DIALOG_RESPONSE", v),
            None => std::env::remove_var("MACRUN_FILE_DIALOG_RESPONSE"),
        }
    }
}

#[test]
fn file_panel_portal_uri_decoding_and_options() {
    assert_eq!(
        decode_file_uri("file:///home/user/FreeFrame").as_deref(),
        Some("/home/user/FreeFrame")
    );
    assert_eq!(
        decode_file_uri("file:///home/user/My%20Plugins/Caf%C3%A9").as_deref(),
        Some("/home/user/My Plugins/Café")
    );
    assert_eq!(decode_file_uri("https://example.com/a"), None);
    assert_eq!(decode_file_uri("file://"), None);
    assert_eq!(decode_file_uri(""), None);

    let dir_state = FilePanelState {
        is_save: false,
        can_choose_files: false,
        can_choose_dirs: true,
        allows_multiple: false,
        title: "Choose Folder".into(),
        name_field: String::new(),
        initial_dir: "/tmp".into(),
        filters: Vec::new(),
        urls: Vec::new(),
    };
    let dir_opts = build_portal_options(&dir_state, "tok_dir");
    assert_eq!(
        dir_opts.get("handle_token").map(|v| v.value_signature().to_string()),
        Some("s".to_string())
    );
    assert_eq!(
        bool::try_from(dir_opts.get("modal").unwrap().try_clone().unwrap()).ok(),
        Some(true)
    );
    assert_eq!(
        bool::try_from(dir_opts.get("directory").unwrap().try_clone().unwrap()).ok(),
        Some(true)
    );
    assert!(!dir_opts.contains_key("multiple"));
    let folder = dir_opts.get("current_folder").expect("current_folder set");
    assert_eq!(folder.value_signature().to_string(), "ay");
    let folder_bytes: Vec<u8> = Vec::try_from(folder.try_clone().unwrap()).unwrap();
    assert_eq!(folder_bytes, b"/tmp\0".to_vec());

    let multi_state = FilePanelState {
        is_save: false,
        can_choose_files: true,
        can_choose_dirs: false,
        allows_multiple: true,
        ..Default::default()
    };
    let multi_opts = build_portal_options(&multi_state, "tok_multi");
    assert!(!multi_opts.contains_key("directory"));
    assert_eq!(
        bool::try_from(multi_opts.get("multiple").unwrap().try_clone().unwrap()).ok(),
        Some(true)
    );

    let save_state = FilePanelState {
        is_save: true,
        name_field: "preset.avc".into(),
        ..Default::default()
    };
    let save_opts = build_portal_options(&save_state, "tok_save");
    assert!(!save_opts.contains_key("directory"));
    assert!(!save_opts.contains_key("multiple"));
    assert_eq!(
        String::try_from(save_opts.get("current_name").unwrap().try_clone().unwrap()).ok(),
        Some("preset.avc".to_string())
    );
}

#[test]
fn url_session_delegate_post_and_download_against_local_http_server() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Condvar, Mutex};

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local test server");
    let addr = listener.local_addr().unwrap();
    let captured_post = Arc::new(Mutex::new(None::<(String, Vec<(String, String)>, String)>));
    let captured_post_srv = Arc::clone(&captured_post);

    let srv = std::thread::spawn(move || {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().expect("accept");
            let _ = stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
            let mut buf = Vec::new();
            let mut tmp = [0u8; 4096];
            let mut header_end = None;
            let mut content_len = 0usize;
            loop {
                match stream.read(&mut tmp) {
                    Ok(0) => break,
                    Ok(n) => {
                        buf.extend_from_slice(&tmp[..n]);
                        if header_end.is_none() {
                            if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                header_end = Some(pos + 4);
                                let hdr_str = String::from_utf8_lossy(&buf[..pos]);
                                for line in hdr_str.lines().skip(1) {
                                    if let Some((k, v)) = line.split_once(':') {
                                        if k.trim().eq_ignore_ascii_case("content-length") {
                                            content_len = v.trim().parse().unwrap_or(0);
                                        }
                                    }
                                }
                            }
                        }
                        if let Some(he) = header_end {
                            if buf.len() >= he + content_len {
                                break;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
            let he = header_end.unwrap_or(buf.len());
            let head = String::from_utf8_lossy(&buf[..he]).to_string();
            let body = String::from_utf8_lossy(&buf[he..]).to_string();
            let mut lines = head.lines();
            let req_line = lines.next().unwrap_or("").to_string();
            let headers: Vec<(String, String)> = lines
                .filter_map(|l| l.split_once(':'))
                .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
                .collect();

            if req_line.starts_with("POST /register/") {
                *captured_post_srv.lock().unwrap() = Some((req_line, headers, body));
                let payload = r#"{"status":"ok"}"#;
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nX-Reg-Reply: accepted\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                let _ = stream.write_all(resp.as_bytes());
            } else if req_line.starts_with("GET /update/appcast.xml") {
                let payload = "<rss><channel><title>LocalTest</title></channel></rss>";
                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/xml; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    payload.len(),
                    payload
                );
                let _ = stream.write_all(resp.as_bytes());
            } else {
                let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            }
        }
    });

    #[derive(Default)]
    struct DelState {
        status_code: i64,
        expected_len: i64,
        reply_hdr: String,
        resp_url: String,
        mime: String,
        data: Vec<u8>,
        downloaded: String,
        err_domain: Option<String>,
        done: bool,
    }
    static DEL_STATE: Mutex<Option<(DelState, Arc<(Mutex<bool>, Condvar)>)>> = Mutex::new(None);

    extern "C" fn did_recv_resp(
        _self: *mut c_void,
        _sel: *const c_char,
        _session: *mut c_void,
        _task: *mut c_void,
        resp: *mut c_void,
        completion: *mut c_void,
    ) {
        let code = msg_send0(resp, c"statusCode") as isize as i64;
        let exp_len = msg_send0(resp, c"expectedContentLength") as isize as i64;
        let hdrs = msg_send0(resp, c"allHeaderFields");
        let reply = if !hdrs.is_null() {
            let k = cf::create_cf_string_from_str("X-Reg-Reply");
            cf::read_cf_string(cf::cf_dictionary_get_value(hdrs, k)).unwrap_or_default()
        } else {
            String::new()
        };
        let u = msg_send0(resp, c"URL");
        let resp_url = cf::read_cf_string(cf::cf_url_get_string(u)).unwrap_or_default();
        let mime = cf::read_cf_string(msg_send0(resp, c"MIMEType")).unwrap_or_default();

        if let Some((ref mut st, _)) = *DEL_STATE.lock().unwrap() {
            st.status_code = code;
            st.expected_len = exp_len;
            st.reply_hdr = reply;
            st.resp_url = resp_url;
            st.mime = mime;
        }
        // Invoke completionHandler(NSURLSessionResponseAllow = 1)
        let invoke = unsafe { *((completion as usize + 16) as *const usize) };
        let f: extern "C" fn(*mut c_void, isize) = unsafe { core::mem::transmute(invoke) };
        f(completion, 1);
    }

    extern "C" fn did_recv_data(
        _self: *mut c_void,
        _sel: *const c_char,
        _session: *mut c_void,
        _task: *mut c_void,
        data: *mut c_void,
    ) {
        let len = cf::cf_data_get_length(data).max(0) as usize;
        let ptr = cf::cf_data_get_byte_ptr(data);
        if !ptr.is_null() && len > 0 {
            let bytes = unsafe { core::slice::from_raw_parts(ptr, len) };
            if let Some((ref mut st, _)) = *DEL_STATE.lock().unwrap() {
                st.data.extend_from_slice(bytes);
            }
        }
    }

    extern "C" fn did_finish_dl(
        _self: *mut c_void,
        _sel: *const c_char,
        _session: *mut c_void,
        task: *mut c_void,
        location: *mut c_void,
    ) {
        let path_cf = cf::cf_url_copy_file_system_path(location, 0);
        let path = cf::read_cf_string(path_cf).unwrap_or_default();
        let content = std::fs::read_to_string(&path).unwrap_or_default();
        let resp = msg_send0(task, c"response");
        let mime = if !resp.is_null() {
            cf::read_cf_string(msg_send0(resp, c"MIMEType")).unwrap_or_default()
        } else {
            String::new()
        };
        if let Some((ref mut st, _)) = *DEL_STATE.lock().unwrap() {
            st.downloaded = content;
            st.mime = mime;
        }
    }

    extern "C" fn did_complete(
        _self: *mut c_void,
        _sel: *const c_char,
        _session: *mut c_void,
        _task: *mut c_void,
        err: *mut c_void,
    ) {
        let dom = if !err.is_null() {
            cf::read_cf_string(msg_send0(err, c"domain"))
        } else {
            None
        };
        let signal = {
            let mut g = DEL_STATE.lock().unwrap();
            if let Some((ref mut st, ref sig)) = *g {
                st.err_domain = dom;
                st.done = true;
                Some(Arc::clone(sig))
            } else {
                None
            }
        };
        if let Some(sig) = signal {
            let mut d = sig.0.lock().unwrap();
            *d = true;
            sig.1.notify_all();
        }
    }

    let cls = objc_allocate_class_pair(
        &raw const OBJC_CLASS_NSOBJECT,
        c"MacrunTestURLSessionDelegate".as_ptr(),
        0,
    ) as *mut c_void;
    assert!(!cls.is_null());
    assert_eq!(
        objc_class_add_method(
            cls,
            sel_register_name(c"URLSession:dataTask:didReceiveResponse:completionHandler:".as_ptr()),
            did_recv_resp as *const () as *const c_void,
            c"v@:@@@@".as_ptr(),
        ),
        1
    );
    assert_eq!(
        objc_class_add_method(
            cls,
            sel_register_name(c"URLSession:dataTask:didReceiveData:".as_ptr()),
            did_recv_data as *const () as *const c_void,
            c"v@:@@@".as_ptr(),
        ),
        1
    );
    assert_eq!(
        objc_class_add_method(
            cls,
            sel_register_name(c"URLSession:downloadTask:didFinishDownloadingToURL:".as_ptr()),
            did_finish_dl as *const () as *const c_void,
            c"v@:@@@".as_ptr(),
        ),
        1
    );
    assert_eq!(
        objc_class_add_method(
            cls,
            sel_register_name(c"URLSession:task:didCompleteWithError:".as_ptr()),
            did_complete as *const () as *const c_void,
            c"v@:@@@".as_ptr(),
        ),
        1
    );
    objc_register_class_pair(cls);
    let delegate = objc_alloc(cls);

    // 1. Configure session with additional header
    let cfg = msg_send0(
        (&raw const crate::objc_extra::OBJC_CLASS_NSURLSESSIONCONFIGURATION) as *mut c_void,
        c"defaultSessionConfiguration",
    );
    let hk = cf::create_cf_string_from_str("X-Session-Hdr") as *const c_void;
    let hv = cf::create_cf_string_from_str("macrun-local") as *const c_void;
    let add_hdrs = cf::cf_dictionary_create(
        core::ptr::null(),
        &raw const hk,
        &raw const hv,
        1,
        core::ptr::null(),
        core::ptr::null(),
    );
    msg_send1(cfg, sel_register_name(c"setHTTPAdditionalHeaders:".as_ptr()), add_hdrs);

    let send3: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let session = send3(
        (&raw const crate::objc_extra::OBJC_CLASS_NSURLSESSION) as *mut c_void,
        sel_register_name(c"sessionWithConfiguration:delegate:delegateQueue:".as_ptr()),
        cfg,
        delegate,
        core::ptr::null_mut(),
    );

    // 2. JUCE-style Registration POST
    let reg_url_str = cf::create_cf_string_from_str(&format!("http://{addr}/register/"));
    let reg_url = cf::cf_url_create_with_string(core::ptr::null(), reg_url_str, core::ptr::null());
    let send_req: extern "C" fn(*mut c_void, *const c_char, *mut c_void, usize, f64) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let req = send_req(
        (&raw const crate::objc_extra::OBJC_CLASS_NSMUTABLEURLREQUEST) as *mut c_void,
        sel_register_name(c"requestWithURL:cachePolicy:timeoutInterval:".as_ptr()),
        reg_url,
        0,
        5.0,
    );
    msg_send1(req, sel_register_name(c"setHTTPMethod:".as_ptr()), cf::create_cf_string_from_str("POST"));
    msg_send2(
        req,
        sel_register_name(c"setValue:forHTTPHeaderField:".as_ptr()),
        cf::create_cf_string_from_str("application/x-www-form-urlencoded"),
        cf::create_cf_string_from_str("Content-Type"),
    );
    msg_send2(
        req,
        sel_register_name(c"addValue:forHTTPHeaderField:".as_ptr()),
        cf::create_cf_string_from_str("ArenaLocalTest/7.29"),
        cf::create_cf_string_from_str("User-Agent"),
    );
    let body_bytes = b"serial=LOCAL-TEST-123";
    let body_data = cf::cf_data_create(core::ptr::null(), body_bytes.as_ptr(), body_bytes.len() as isize);
    msg_send1(req, sel_register_name(c"setHTTPBody:".as_ptr()), body_data);

    let sig1 = Arc::new((Mutex::new(false), Condvar::new()));
    *DEL_STATE.lock().unwrap() = Some((DelState::default(), Arc::clone(&sig1)));
    let task1 = msg_send1(session, sel_register_name(c"dataTaskWithRequest:".as_ptr()), req);
    msg_send0(task1, c"resume");
    {
        let g = sig1.0.lock().unwrap();
        let (g, _) = sig1.1.wait_timeout_while(g, std::time::Duration::from_secs(5), |d| !*d).unwrap();
        assert!(*g, "POST dataTask timed out");
    }
    let st1 = DEL_STATE.lock().unwrap().take().unwrap().0;
    assert_eq!(st1.status_code, 200);
    assert_eq!(st1.expected_len, r#"{"status":"ok"}"#.len() as i64);
    assert_eq!(st1.reply_hdr, "accepted");
    assert_eq!(st1.mime, "application/json");
    assert!(st1.resp_url.contains("/register/"));
    assert_eq!(String::from_utf8_lossy(&st1.data), r#"{"status":"ok"}"#);
    assert!(st1.err_domain.is_none());

    let (req_line, srv_hdrs, srv_body) = captured_post.lock().unwrap().take().expect("server captured POST");
    assert!(req_line.starts_with("POST /register/"), "{req_line}");
    assert_eq!(srv_body, "serial=LOCAL-TEST-123");
    assert!(srv_hdrs.iter().any(|(k, v)| k == "x-session-hdr" && v == "macrun-local"));
    assert!(srv_hdrs.iter().any(|(k, v)| k == "content-type" && v == "application/x-www-form-urlencoded"));
    assert!(srv_hdrs.iter().any(|(k, v)| k == "user-agent" && v == "ArenaLocalTest/7.29"));

    // 3. Sparkle-style Download task
    let dl_url_str = cf::create_cf_string_from_str(&format!("http://{addr}/update/appcast.xml"));
    let dl_url = cf::cf_url_create_with_string(core::ptr::null(), dl_url_str, core::ptr::null());
    let dl_req = msg_send1(
        (&raw const crate::objc_extra::OBJC_CLASS_NSMUTABLEURLREQUEST) as *mut c_void,
        sel_register_name(c"requestWithURL:".as_ptr()),
        dl_url,
    );
    let sig2 = Arc::new((Mutex::new(false), Condvar::new()));
    *DEL_STATE.lock().unwrap() = Some((DelState::default(), Arc::clone(&sig2)));
    let task2 = msg_send1(session, sel_register_name(c"downloadTaskWithRequest:".as_ptr()), dl_req);
    msg_send0(task2, c"resume");
    {
        let g = sig2.0.lock().unwrap();
        let (g, _) = sig2.1.wait_timeout_while(g, std::time::Duration::from_secs(5), |d| !*d).unwrap();
        assert!(*g, "downloadTask timed out");
    }
    let st2 = DEL_STATE.lock().unwrap().take().unwrap().0;
    assert_eq!(st2.downloaded, "<rss><channel><title>LocalTest</title></channel></rss>");
    assert_eq!(st2.mime, "application/xml");
    assert!(st2.err_domain.is_none());
    srv.join().expect("server thread");

    // 4. Connection refused error path against closed local port
    let closed_port = {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let bad_url_str = cf::create_cf_string_from_str(&format!("http://127.0.0.1:{closed_port}/fail"));
    let bad_url = cf::cf_url_create_with_string(core::ptr::null(), bad_url_str, core::ptr::null());
    let bad_req = msg_send1(
        (&raw const crate::objc_extra::OBJC_CLASS_NSMUTABLEURLREQUEST) as *mut c_void,
        sel_register_name(c"requestWithURL:".as_ptr()),
        bad_url,
    );
    let sig3 = Arc::new((Mutex::new(false), Condvar::new()));
    *DEL_STATE.lock().unwrap() = Some((DelState::default(), Arc::clone(&sig3)));
    let task3 = msg_send1(session, sel_register_name(c"dataTaskWithRequest:".as_ptr()), bad_req);
    msg_send0(task3, c"resume");
    {
        let g = sig3.0.lock().unwrap();
        let (g, _) = sig3.1.wait_timeout_while(g, std::time::Duration::from_secs(5), |d| !*d).unwrap();
        assert!(*g, "error task timed out");
    }
    let st3 = DEL_STATE.lock().unwrap().take().unwrap().0;
    assert_eq!(st3.err_domain.as_deref(), Some("NSURLErrorDomain"));
}

#[test]
fn framework_bundle_resources_info_plist_and_nib_lookup() {
    let base = std::env::temp_dir().join(format!("macrun_fw_bundle_test_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let fw = base.join("Mini.app/Contents/Frameworks/MiniSparkle.framework");
    let ver_b = fw.join("Versions/B");
    let res = ver_b.join("Resources");
    let nib_dir = res.join("SUUpdatePermissionPrompt.nib");
    std::fs::create_dir_all(&nib_dir).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("B", fw.join("Versions/Current")).unwrap();
    std::fs::write(
        res.join("Info.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
  <key>CFBundleIdentifier</key><string>org.sparkle-project.Sparkle</string>
  <key>CFBundleShortVersionString</key><string>2.6.0</string>
</dict></plist>"#,
    )
    .unwrap();
    std::fs::write(nib_dir.join("keyedobjects-110000.nib"), b"NIBArchive\x01").unwrap();

    let fw_path_str = fw.to_string_lossy().into_owned();
    let bundle = msg_send1(
        (&raw const OBJC_CLASS_NSBUNDLE) as *mut c_void,
        sel_register_name(c"bundleWithPath:".as_ptr()),
        cf::create_cf_string_from_str(&fw_path_str),
    );
    assert!(!bundle.is_null());
    assert_eq!(cf::read_cf_string(msg_send0(bundle, c"bundlePath")).as_deref(), Some(fw_path_str.as_str()));
    assert_eq!(
        cf::read_cf_string(msg_send0(bundle, c"resourcePath")).as_deref(),
        Some(fw.join("Versions/Current/Resources").to_string_lossy().as_ref())
    );
    assert_eq!(
        cf::read_cf_string(msg_send0(bundle, c"bundleIdentifier")).as_deref(),
        Some("org.sparkle-project.Sparkle")
    );
    assert_eq!(
        cf::read_cf_string(msg_send1(
            bundle,
            sel_register_name(c"objectForInfoDictionaryKey:".as_ptr()),
            cf::create_cf_string_from_str("CFBundleShortVersionString"),
        ))
        .as_deref(),
        Some("2.6.0")
    );
    let nib_path = msg_send2(
        bundle,
        sel_register_name(c"pathForResource:ofType:".as_ptr()),
        cf::create_cf_string_from_str("SUUpdatePermissionPrompt"),
        cf::create_cf_string_from_str("nib"),
    );
    assert!(cf::read_cf_string(nib_path).is_some_and(|p| p.ends_with("SUUpdatePermissionPrompt.nib")));

    let img_path = fw.join("Versions/B/Sparkle").to_string_lossy().into_owned();
    assert_eq!(bundle_root_from_image_path(&img_path).as_deref(), Some(fw.as_path()));
    let located = crate::nib::locate_nib(&bundle_resources_dir_for(&fw), "SUUpdatePermissionPrompt", "en");
    assert_eq!(
        located,
        Some(fw.join("Versions/Current/Resources/SUUpdatePermissionPrompt.nib/keyedobjects-110000.nib"))
    );

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn format_ns_string_supports_positional_specifiers() {
    let app_name = cf::create_cf_string_from_str("Resolume Arena") as usize;
    let out = format_ns_string(
        "Should %1$@ automatically check for updates? You can always check for updates manually from the %1$@ menu.",
        &[app_name],
        &[],
    );
    assert_eq!(
        out,
        "Should Resolume Arena automatically check for updates? You can always check for updates manually from the Resolume Arena menu."
    );

    let first = cf::create_cf_string_from_str("first") as usize;
    let second = cf::create_cf_string_from_str("second") as usize;
    let out2 = format_ns_string("%2$@ before %1$@ (%3$d)", &[first, second, 42], &[]);
    assert_eq!(out2, "second before first (42)");

    let cstr = c"ok";
    let out3 = format_ns_string("%s %d %.1f", &[cstr.as_ptr() as usize, 7], &[3.5]);
    assert_eq!(out3, "ok 7 3.5");
}

#[test]
fn nsstackview_vertical_layout_stacks_visible_rows_and_skips_hidden() {
    use darwin_gui::coregraphics::{CGPoint, CGRect, CGSize};
    let make_rect = |w: f64, h: f64| CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize { width: w, height: h },
    };

    let win = objc_alloc((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void);
    let cv = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
    let stack = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
    let row1 = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
    let row2 = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
    let row3 = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);

    WINDOW_FRAMES.lock().insert(win as usize, make_rect(488.0, 379.0));
    WINDOW_FRAMES.lock().insert(cv as usize, make_rect(488.0, 379.0));
    WINDOW_FRAMES.lock().insert(stack as usize, make_rect(437.0, 379.0));
    WINDOW_FRAMES.lock().insert(row1 as usize, make_rect(437.0, 78.0));
    WINDOW_FRAMES.lock().insert(row2 as usize, make_rect(437.0, 205.0));
    WINDOW_FRAMES.lock().insert(row3 as usize, make_rect(437.0, 55.0));

    WINDOW_VIEWS.lock().insert(win as usize, cv as usize);
    VIEW_TO_WINDOW.lock().insert(cv as usize, win as usize);
    add_subview_impl(cv as usize, stack as usize, None);
    attach_subtree_to_window(cv as usize, win as usize);

    STACK_VIEW_PROPS.lock().insert(
        stack as usize,
        StackViewProps {
            is_vertical: true,
            spacing: 0.0,
            detaches_hidden: true,
        },
    );
    VIEW_HIDDEN.lock().insert(row2 as usize, true);

    let sel_add = sel_register_name(c"addArrangedSubview:".as_ptr());
    msg_send1(stack, sel_add, row1);
    msg_send1(stack, sel_add, row2);
    msg_send1(stack, sel_add, row3);

    let (win_h, r1, r3) = {
        let frames = WINDOW_FRAMES.lock();
        (
            frames.get(&(win as usize)).unwrap().size.height,
            *frames.get(&(row1 as usize)).unwrap(),
            *frames.get(&(row3 as usize)).unwrap(),
        )
    };
    assert_eq!(win_h, 78.0 + 55.0 + 16.0);
    assert!(
        r1.origin.y > r3.origin.y + r3.size.height - 1.0,
        "row1 ({:?}) should sit above row3 ({:?})",
        r1,
        r3
    );

    // Unhiding row2 re-layouts all 3 rows and grows the window height cleanly.
    msg_send1(row2, sel_register_name(c"setHidden:".as_ptr()), core::ptr::null_mut());
    let (win_h2, r1_2, r2_2, r3_2) = {
        let frames = WINDOW_FRAMES.lock();
        (
            frames.get(&(win as usize)).unwrap().size.height,
            *frames.get(&(row1 as usize)).unwrap(),
            *frames.get(&(row2 as usize)).unwrap(),
            *frames.get(&(row3 as usize)).unwrap(),
        )
    };
    assert_eq!(win_h2, 78.0 + 205.0 + 55.0 + 16.0);
    assert!(r1_2.origin.y >= r2_2.origin.y + r2_2.size.height - 1.0);
    assert!(r2_2.origin.y >= r3_2.origin.y + r3_2.size.height - 1.0);
}

#[test]
fn stack_block_copy_and_set_property_copy_move_block_to_heap() {
    #[repr(C)]
    struct Desc {
        reserved: usize,
        size: usize,
    }
    #[repr(C)]
    struct StackBlk {
        isa: *const c_void,
        flags: i32,
        reserved: i32,
        invoke: extern "C" fn(*mut c_void) -> u64,
        descriptor: *const Desc,
        magic: u64,
    }
    extern "C" fn invoke_fn(blk: *mut c_void) -> u64 {
        unsafe { (*(blk as *const StackBlk)).magic }
    }
    static DESC: Desc = Desc {
        reserved: 0,
        size: core::mem::size_of::<StackBlk>(),
    };

    let (heap_copy, heap_zone, heap_prop, stack_addr) = {
        let mut blk = StackBlk {
            isa: (&raw const NS_CONCRETE_STACK_BLOCK) as *const c_void,
            flags: 0,
            reserved: 0,
            invoke: invoke_fn,
            descriptor: &raw const DESC,
            magic: 0xCAFE_BABE,
        };
        let ptr = (&raw mut blk) as *mut c_void;
        let saddr = ptr as usize;

        let c1 = msg_send0(ptr, c"copy");
        let c2 = msg_send1(ptr, sel_register_name(c"copyWithZone:".as_ptr()), core::ptr::null_mut());
        let mut owner = [0usize; 2];
        objc_set_property_copy(owner.as_mut_ptr() as *mut c_void, core::ptr::null(), ptr, 8);
        let c3 = owner[1] as *mut c_void;

        // Wipe the stack frame copy before returning.
        unsafe { core::ptr::write_bytes(&raw mut blk, 0, 1) };
        (c1, c2, c3, saddr)
    };

    let malloc_isa = (&raw const NS_CONCRETE_MALLOC_BLOCK) as *const c_void;
    for copy_ptr in [heap_copy, heap_zone, heap_prop] {
        assert!(!copy_ptr.is_null());
        assert_ne!(copy_ptr as usize, stack_addr);
        let b = unsafe { &*(copy_ptr as *const StackBlk) };
        assert_eq!(b.isa, malloc_isa);
        assert_eq!((b.invoke)(copy_ptr), 0xCAFE_BABE);
        crate::dispatch::block_release(copy_ptr);
    }
}

#[test]
fn sparkle_permission_prompt_nib_decodes_button_tags_if_present() {
    let fw_res = std::path::Path::new(
        "/home/okuu/distroshelf/archeon/.local/share/macrun/prefixes/streaming/Applications/Resolume Arena/Arena.app/Contents/Frameworks/Sparkle.framework/Versions/B/Resources",
    );
    let Some(path) = crate::nib::locate_nib(fw_res, "SUUpdatePermissionPrompt", "en") else {
        return;
    };
    let data = std::fs::read(&path).expect("read SUUpdatePermissionPrompt nib");
    let nib = crate::nib::NibArchive::parse(&data).expect("parse SUUpdatePermissionPrompt nib");
    let plan = nib.main_plan();
    let mut found_check = false;
    let mut found_dont = false;
    for (_, role) in &plan.roles {
        if let crate::nib::NibRole::View(spec) = role {
            if spec.kind == crate::nib::NibViewKind::Button {
                if spec.title.contains("Check Automatically") {
                    assert_eq!(spec.tag, 1, "Check Automatically button should have tag 1");
                    found_check = true;
                } else if spec.title.contains("Don") && spec.title.contains("Check") {
                    assert_eq!(spec.tag, 0, "Don't Check button should have tag 0");
                    found_dont = true;
                }
            }
        }
    }
    assert!(found_check, "did not find 'Check Automatically' button in nib");
    assert!(found_dont, "did not find 'Don't Check' button in nib");
}

#[test]
fn window_controller_close_hides_owned_window() {
    use std::sync::atomic::{AtomicBool, Ordering};
    static WILL_CLOSE_FIRED: AtomicBool = AtomicBool::new(false);
    WILL_CLOSE_FIRED.store(false, Ordering::Release);

    #[repr(C)]
    struct Desc {
        reserved: usize,
        size: usize,
    }
    #[repr(C)]
    struct NotifBlk {
        isa: *const c_void,
        flags: i32,
        reserved: i32,
        invoke: extern "C" fn(*mut c_void, *mut c_void),
        descriptor: *const Desc,
    }
    extern "C" fn on_close(_blk: *mut c_void, _notif: *mut c_void) {
        WILL_CLOSE_FIRED.store(true, Ordering::Release);
    }
    static DESC: Desc = Desc {
        reserved: 0,
        size: core::mem::size_of::<NotifBlk>(),
    };

    let win = objc_alloc((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void);
    let wc = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSWINDOWCONTROLLER) as *mut c_void);
    msg_send1(wc, sel_register_name(c"setWindow:".as_ptr()), win);
    WINDOW_VISIBLE.lock().insert(win as usize, true);

    let mut blk = NotifBlk {
        isa: (&raw const NS_CONCRETE_GLOBAL_BLOCK) as *const c_void,
        flags: 1 << 28,
        reserved: 0,
        invoke: on_close,
        descriptor: &raw const DESC,
    };
    let notif_name = cf::create_cf_string_from_str("NSWindowWillCloseNotification");
    let add_fn: extern "C" fn(
        *mut c_void,
        *const c_char,
        *mut c_void,
        *mut c_void,
        *mut c_void,
        *mut c_void,
    ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let token = add_fn(
        (&raw const NSNOTIFICATIONCENTER_SINGLETON) as *mut c_void,
        sel_register_name(c"addObserverForName:object:queue:usingBlock:".as_ptr()),
        notif_name,
        win,
        core::ptr::null_mut(),
        (&raw mut blk) as *mut c_void,
    );

    msg_send0(wc, c"close");
    assert_eq!(
        WINDOW_VISIBLE.lock().get(&(win as usize)).copied(),
        Some(false)
    );
    assert!(WILL_CLOSE_FIRED.load(Ordering::Acquire));

    msg_send1(
        (&raw const NSNOTIFICATIONCENTER_SINGLETON) as *mut c_void,
        sel_register_name(c"removeObserver:".as_ptr()),
        token,
    );
}

#[test]
fn nsxpc_connection_resume_fires_invalidation_handler_asynchronously() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    #[repr(C)]
    struct Desc {
        reserved: usize,
        size: usize,
    }
    #[repr(C)]
    struct InvBlk {
        isa: *const c_void,
        flags: i32,
        reserved: i32,
        invoke: extern "C" fn(*mut c_void),
        descriptor: *const Desc,
        counter: *const AtomicUsize,
    }
    extern "C" fn on_inv(raw: *mut c_void) {
        let b = unsafe { &*(raw as *const InvBlk) };
        unsafe { (*b.counter).fetch_add(1, Ordering::AcqRel) };
    }
    static DESC: Desc = Desc {
        reserved: 0,
        size: core::mem::size_of::<InvBlk>(),
    };

    // Case 1: resume fires invalidationHandler asynchronously exactly once.
    let fired = AtomicUsize::new(0);
    let conn = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSXPCCONNECTION) as *mut c_void);
    let svc = cf::create_cf_string_from_str("org.sparkle-project.InstallerStatus");
    let init_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void, usize) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    init_fn(conn, sel_register_name(c"initWithMachServiceName:options:".as_ptr()), svc, 0);
    let mut blk = InvBlk {
        isa: (&raw const NS_CONCRETE_STACK_BLOCK) as *const c_void,
        flags: 0,
        reserved: 0,
        invoke: on_inv,
        descriptor: &raw const DESC,
        counter: &raw const fired,
    };
    msg_send1(
        conn,
        sel_register_name(c"setInvalidationHandler:".as_ptr()),
        (&raw mut blk) as *mut c_void,
    );
    let proxy = msg_send0(conn, c"remoteObjectProxy");
    assert!(!proxy.is_null());
    msg_send0(conn, c"resume");
    // Must not fire synchronously inside resume.
    assert_eq!(fired.load(Ordering::Acquire), 0);

    let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
    while fired.load(Ordering::Acquire) == 0 && std::time::Instant::now() < deadline {
        crate::dispatch::drain_main_queue();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(fired.load(Ordering::Acquire), 1);

    // Case 2: invalidate before timer fires suppresses the handler.
    let suppressed = AtomicUsize::new(0);
    let conn2 =
        objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSXPCCONNECTION) as *mut c_void);
    init_fn(conn2, sel_register_name(c"initWithMachServiceName:options:".as_ptr()), svc, 0);
    let mut blk2 = InvBlk {
        isa: (&raw const NS_CONCRETE_STACK_BLOCK) as *const c_void,
        flags: 0,
        reserved: 0,
        invoke: on_inv,
        descriptor: &raw const DESC,
        counter: &raw const suppressed,
    };
    msg_send1(
        conn2,
        sel_register_name(c"setInvalidationHandler:".as_ptr()),
        (&raw mut blk2) as *mut c_void,
    );
    msg_send0(conn2, c"resume");
    msg_send0(conn2, c"invalidate");
    let wait_until = std::time::Instant::now() + std::time::Duration::from_millis(50);
    while std::time::Instant::now() < wait_until {
        crate::dispatch::drain_main_queue();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(suppressed.load(Ordering::Acquire), 0);
}

#[test]
fn nsxml_document_parses_sparkle_appcast_rss_namespaces_and_xpath() {
    let xml = r#"<?xml version="1.0" encoding="utf-8"?>
<rss version="2.0" xmlns:sparkle="http://www.andymatuschak.org/xml-namespaces/sparkle">
  <channel>
    <title>Resolume Arena</title>
    <item>
      <title>Version 7.30.0</title>
      <enclosure url="https://example.com/Arena.dmg" sparkle:version="33100" sparkle:shortVersionString="7.30.0" length="12345" type="application/octet-stream"/>
    </item>
  </channel>
</rss>"#;
    let data = cf::cf_data_create(core::ptr::null(), xml.as_ptr(), xml.len() as isize);
    let doc = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSXMLDOCUMENT) as *mut c_void);
    let mut err: *mut c_void = core::ptr::null_mut();
    let init_fn: extern "C" fn(
        *mut c_void,
        *const c_char,
        *mut c_void,
        usize,
        *mut *mut c_void,
    ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let ret = init_fn(
        doc,
        sel_register_name(c"initWithData:options:error:".as_ptr()),
        data,
        0,
        &raw mut err,
    );
    assert_eq!(ret, doc);
    assert!(err.is_null());

    let xpath = cf::create_cf_string_from_str("/rss/channel/item");
    let xpath_fn: extern "C" fn(
        *mut c_void,
        *const c_char,
        *mut c_void,
        *mut *mut c_void,
    ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let items = xpath_fn(
        doc,
        sel_register_name(c"nodesForXPath:error:".as_ptr()),
        xpath,
        &raw mut err,
    );
    assert_eq!(cf::cf_array_get_count(items), 1);
    let item = cf::cf_array_get_value_at_index(items, 0) as *mut c_void;

    let titles = msg_send1(
        item,
        sel_register_name(c"elementsForName:".as_ptr()),
        cf::create_cf_string_from_str("title"),
    );
    assert_eq!(cf::cf_array_get_count(titles), 1);
    let title_node = cf::cf_array_get_value_at_index(titles, 0) as *mut c_void;
    assert_eq!(
        cf::read_cf_string(msg_send0(title_node, c"stringValue")).as_deref(),
        Some("Version 7.30.0")
    );

    let encs = msg_send1(
        item,
        sel_register_name(c"elementsForName:".as_ptr()),
        cf::create_cf_string_from_str("enclosure"),
    );
    assert_eq!(cf::cf_array_get_count(encs), 1);
    let enc = cf::cf_array_get_value_at_index(encs, 0) as *mut c_void;

    let ver_attr = msg_send1(
        enc,
        sel_register_name(c"attributeForName:".as_ptr()),
        cf::create_cf_string_from_str("sparkle:version"),
    );
    assert!(!ver_attr.is_null());
    assert_eq!(
        cf::read_cf_string(msg_send0(ver_attr, c"localName")).as_deref(),
        Some("version")
    );
    assert_eq!(
        cf::read_cf_string(msg_send0(ver_attr, c"URI")).as_deref(),
        Some("http://www.andymatuschak.org/xml-namespaces/sparkle")
    );
    assert_eq!(
        cf::read_cf_string(msg_send0(ver_attr, c"stringValue")).as_deref(),
        Some("33100")
    );

    let url_attr = msg_send1(
        enc,
        sel_register_name(c"attributeForName:".as_ptr()),
        cf::create_cf_string_from_str("url"),
    );
    assert!(!url_attr.is_null());
    assert_eq!(
        cf::read_cf_string(msg_send0(url_attr, c"stringValue")).as_deref(),
        Some("https://example.com/Arena.dmg")
    );
    assert!(msg_send0(url_attr, c"URI").is_null());

    // Sparkle SUAppcast traversal: childCount, childAtIndex:, parent, nextSibling, previousSibling,
    // and nil name/localName on text nodes.
    assert_eq!(msg_send0(item, c"childCount") as usize, 2);
    let first = msg_send1(item, sel_register_name(c"childAtIndex:".as_ptr()), core::ptr::null_mut());
    assert_eq!(first, title_node);
    assert_eq!(msg_send0(first, c"parent"), item);
    assert!(msg_send0(first, c"previousSibling").is_null());
    let second = msg_send0(first, c"nextSibling");
    assert_eq!(second, enc);
    assert_eq!(msg_send0(second, c"previousSibling"), title_node);
    assert!(msg_send0(second, c"nextSibling").is_null());
    assert_eq!(msg_send0(second, c"parent"), item);

    let text_node = msg_send1(
        title_node,
        sel_register_name(c"childAtIndex:".as_ptr()),
        core::ptr::null_mut(),
    );
    assert!(!text_node.is_null());
    assert!(msg_send0(text_node, c"name").is_null());
    assert!(msg_send0(text_node, c"localName").is_null());
    assert_eq!(
        cf::read_cf_string(msg_send0(text_node, c"stringValue")).as_deref(),
        Some("Version 7.30.0")
    );
}

#[test]
fn nsalert_alert_with_error_extracts_fields_and_runs_headless() {
    let k_desc = cf::create_cf_string_from_str("NSLocalizedDescription") as *const c_void;
    let v_desc = cf::create_cf_string_from_str("You're up to date!") as *const c_void;
    let k_sugg = cf::create_cf_string_from_str("NSLocalizedRecoverySuggestion") as *const c_void;
    let v_sugg = cf::create_cf_string_from_str("Arena 7.29.0 is currently the newest version available.")
        as *const c_void;
    let k_opts = cf::create_cf_string_from_str("NSLocalizedRecoveryOptions") as *const c_void;
    let opt_ok = cf::create_cf_string_from_str("OK") as *const c_void;
    let v_opts = cf::cf_array_create(core::ptr::null(), &raw const opt_ok, 1, core::ptr::null())
        as *const c_void;

    let keys = [k_desc, k_sugg, k_opts];
    let vals = [v_desc, v_sugg, v_opts];
    let ui = cf::cf_dictionary_create(
        core::ptr::null(),
        keys.as_ptr(),
        vals.as_ptr(),
        3,
        core::ptr::null(),
        core::ptr::null(),
    );
    let err = crate::objc::doc_pasteboard::create_ns_error(
        core::ptr::null_mut(),
        true,
        cf::create_cf_string_from_str("SUSparkleErrorDomain"),
        1001,
        ui,
    );

    let alert = msg_send1(
        (&raw const OBJC_CLASS_NSALERT) as *mut c_void,
        sel_register_name(c"alertWithError:".as_ptr()),
        err,
    );
    assert!(!alert.is_null());
    assert_eq!(
        cf::read_cf_string(msg_send0(alert, c"messageText")).as_deref(),
        Some("You're up to date!")
    );
    assert_eq!(
        cf::read_cf_string(msg_send0(alert, c"informativeText")).as_deref(),
        Some("Arena 7.29.0 is currently the newest version available.")
    );

    let btn2 = msg_send1(
        alert,
        sel_register_name(c"addButtonWithTitle:".as_ptr()),
        cf::create_cf_string_from_str("Version History"),
    );
    assert!(!btn2.is_null());
    let btns = msg_send0(alert, c"buttons");
    assert_eq!(cf::cf_array_get_count(btns), 2);

    // Ensure headless modal run returns NSAlertFirstButtonReturn without blocking.
    let res = msg_send0(alert, c"runModal") as isize;
    assert_eq!(res, 1000);

    // Button click action sets MODAL_STOP_CODE / MODAL_STOPPED from VIEW_TAGS.
    MODAL_STOPPED.store(false, Ordering::Release);
    MODAL_STOP_CODE.store(0, Ordering::Release);
    msg_send1(
        nsapp_ptr(),
        sel_register_name(c"_macrunAlertButtonClicked:".as_ptr()),
        btn2,
    );
    assert!(MODAL_STOPPED.swap(false, Ordering::AcqRel));
    assert_eq!(MODAL_STOP_CODE.load(Ordering::Acquire), 1001);
}

#[test]
fn juce_url_session_percent_encoding_deferred_invalidate_and_mutable_data_drain() {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Condvar, Mutex};

    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local test server");
    let port = listener.local_addr().unwrap().port();
    let srv = std::thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf);
            let body = b"registration-ok-payload";
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(resp.as_bytes());
            let _ = stream.write_all(body);
        }
    });

    // 1. URLQueryAllowedCharacterSet + stringByAddingPercentEncodingWithAllowedCharacters:
    let raw_url = cf::create_cf_string_from_str(&format!(
        "http://127.0.0.1:{port}/register?serial=TEST KEY"
    ));
    let allowed = msg_send0(
        (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void,
        c"URLQueryAllowedCharacterSet",
    );
    let escaped = msg_send1(
        raw_url,
        sel_register_name(c"stringByAddingPercentEncodingWithAllowedCharacters:".as_ptr()),
        allowed,
    );
    let escaped_str = cf::read_cf_string(escaped).unwrap_or_default();
    assert_eq!(
        escaped_str,
        format!("http://127.0.0.1:{port}/register?serial=TEST%20KEY")
    );
    let unescaped = cf::read_cf_string(msg_send0(escaped, c"stringByRemovingPercentEncoding"))
        .unwrap_or_default();
    assert_eq!(
        unescaped,
        format!("http://127.0.0.1:{port}/register?serial=TEST KEY")
    );

    // 2. NSURLComponents initWithURL:resolvingAgainstBaseURL: + setQueryItems:
    let base_url = msg_send1(
        (&raw const OBJC_CLASS_NSURL) as *mut c_void,
        sel_register_name(c"URLWithString:".as_ptr()),
        cf::create_cf_string_from_str(&format!("http://127.0.0.1:{port}/register")),
    );
    let comps = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    let init_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void, usize) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let comps = init_fn(
        comps,
        sel_register_name(c"initWithURL:resolvingAgainstBaseURL:".as_ptr()),
        base_url,
        0,
    );
    let qi_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let qi = qi_fn(
        (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void,
        sel_register_name(c"queryItemWithName:value:".as_ptr()),
        cf::create_cf_string_from_str("serial"),
        cf::create_cf_string_from_str("TESTKEY"),
    );
    let qi_arr = cf::cf_array_create(
        core::ptr::null(),
        &raw const qi as *const *const c_void,
        1,
        core::ptr::null(),
    );
    msg_send1(comps, sel_register_name(c"setQueryItems:".as_ptr()), qi_arr);
    let built_url = msg_send0(comps, c"URL");
    assert!(!built_url.is_null());

    // 3. JUCE delegate receiving response, data, complete, THEN deferred invalidate,
    // mirroring Arena's exact ObjC call sequence (ivar "state", [NSMutableData data],
    // [NSOperationQueue currentQueue], isKindOfClass:NSHTTPURLResponse, setLength:0,
    // allHeaderFields, appendData:, suspend).
    #[derive(Default)]
    struct JuceDelState {
        status: i64,
        has_headers: bool,
        events: Vec<&'static str>,
        buf: usize,
        sent_body: i64,
    }
    type JuceStateSlot = Mutex<(JuceDelState, Arc<(Mutex<bool>, Condvar)>)>;

    unsafe fn read_delegate_state(self_obj: *mut c_void) -> &'static JuceStateSlot {
        let mut raw: *mut c_void = core::ptr::null_mut();
        crate::objc::runtime_ext::darwin_object_get_instance_variable(
            self_obj,
            c"state".as_ptr(),
            &raw mut raw,
        );
        assert!(!raw.is_null(), "delegate ivar 'state' must round-trip non-null");
        unsafe { &*(raw as *const JuceStateSlot) }
    }

    extern "C" fn j_did_send_body(
        self_obj: *mut c_void,
        _sel: *const c_char,
        _session: *mut c_void,
        _task: *mut c_void,
        _bytes_sent: i64,
        total_sent: i64,
        _total_expected: i64,
    ) {
        let slot = unsafe { read_delegate_state(self_obj) };
        let mut g = slot.lock().unwrap();
        g.0.sent_body = total_sent;
        g.0.events.push("sent_body");
    }
    extern "C" fn j_did_resp(
        self_obj: *mut c_void,
        _sel: *const c_char,
        _session: *mut c_void,
        _task: *mut c_void,
        resp: *mut c_void,
        completion: *mut c_void,
    ) {
        let http_cls = objc_opt_class(
            (&raw const crate::objc_extra::OBJC_CLASS_NSHTTPURLRESPONSE) as *const *const ObjcClass,
        ) as *const c_void;
        assert_ne!(
            objc_opt_is_kind_of_class(resp, http_cls),
            0,
            "response must be kind of NSHTTPURLResponse"
        );
        let hdrs = msg_send0(resp, c"allHeaderFields");
        let code = msg_send0(resp, c"statusCode") as isize as i64;
        let slot = unsafe { read_delegate_state(self_obj) };
        {
            let mut g = slot.lock().unwrap();
            msg_send1(
                g.0.buf as *mut c_void,
                sel_register_name(c"setLength:".as_ptr()),
                core::ptr::null_mut(),
            );
            g.0.status = code;
            g.0.has_headers = !hdrs.is_null();
            g.0.events.push("response");
        }
        let invoke = unsafe { *((completion as usize + 16) as *const usize) };
        let f: extern "C" fn(*mut c_void, isize) = unsafe { core::mem::transmute(invoke) };
        f(completion, 1);
    }
    extern "C" fn j_did_data(
        self_obj: *mut c_void,
        _sel: *const c_char,
        _session: *mut c_void,
        task: *mut c_void,
        data: *mut c_void,
    ) {
        let slot = unsafe { read_delegate_state(self_obj) };
        {
            let mut g = slot.lock().unwrap();
            msg_send1(
                g.0.buf as *mut c_void,
                sel_register_name(c"appendData:".as_ptr()),
                data,
            );
            g.0.events.push("data");
        }
        let _ = msg_send0(task, c"suspend");
    }
    extern "C" fn j_did_complete(
        self_obj: *mut c_void,
        _sel: *const c_char,
        _session: *mut c_void,
        _task: *mut c_void,
        _err: *mut c_void,
    ) {
        let slot = unsafe { read_delegate_state(self_obj) };
        slot.lock().unwrap().0.events.push("complete");
    }
    extern "C" fn j_did_invalidate(
        self_obj: *mut c_void,
        _sel: *const c_char,
        _session: *mut c_void,
        _err: *mut c_void,
    ) {
        let slot = unsafe { read_delegate_state(self_obj) };
        let done = {
            let mut g = slot.lock().unwrap();
            g.0.events.push("invalidated");
            Arc::clone(&g.1)
        };
        let (lk, cv) = &*done;
        *lk.lock().unwrap() = true;
        cv.notify_all();
    }

    let cls = objc_allocate_class_pair(
        &raw const OBJC_CLASS_NSOBJECT,
        c"TestJuceURLSessionDelegate".as_ptr(),
        0,
    );
    assert!(crate::objc::runtime_ext::darwin_class_add_ivar(
        cls as *mut c_void,
        c"state".as_ptr(),
        core::mem::size_of::<*mut c_void>(),
        3,
        c"^v".as_ptr(),
    ));
    objc_class_add_method(
        cls,
        sel_register_name(
            c"URLSession:task:didSendBodyData:totalBytesSent:totalBytesExpectedToSend:".as_ptr(),
        ),
        j_did_send_body as *const () as usize as *mut c_void,
        c"v@:@@qqq".as_ptr(),
    );
    objc_class_add_method(
        cls,
        sel_register_name(c"URLSession:dataTask:didReceiveResponse:completionHandler:".as_ptr()),
        j_did_resp as *const () as usize as *mut c_void,
        c"v@:@@@@".as_ptr(),
    );
    objc_class_add_method(
        cls,
        sel_register_name(c"URLSession:dataTask:didReceiveData:".as_ptr()),
        j_did_data as *const () as usize as *mut c_void,
        c"v@:@@@".as_ptr(),
    );
    objc_class_add_method(
        cls,
        sel_register_name(c"URLSession:task:didCompleteWithError:".as_ptr()),
        j_did_complete as *const () as usize as *mut c_void,
        c"v@:@@@".as_ptr(),
    );
    objc_class_add_method(
        cls,
        sel_register_name(c"URLSession:didBecomeInvalidWithError:".as_ptr()),
        j_did_invalidate as *const () as usize as *mut c_void,
        c"v@:@@".as_ptr(),
    );
    objc_register_class_pair(cls);

    let done = Arc::new((Mutex::new(false), Condvar::new()));
    let mdata = msg_send0(
        (&raw const crate::objc_extra::OBJC_CLASS_NSMUTABLEDATA) as *mut c_void,
        c"data",
    );
    assert!(!mdata.is_null(), "[NSMutableData data] must return a valid mutable data object");
    assert_eq!(msg_send0(mdata, c"length") as usize, 0);

    let state_slot: JuceStateSlot = Mutex::new((
        JuceDelState {
            buf: mdata as usize,
            ..Default::default()
        },
        Arc::clone(&done),
    ));

    let del_raw = crate::objc::extra::class_create_instance(cls as *mut c_void, 0);
    let del = msg_send0(del_raw, c"init");
    crate::objc::runtime_ext::darwin_object_set_instance_variable(
        del,
        c"state".as_ptr(),
        (&raw const state_slot) as *mut c_void,
    );

    let cfg = msg_send0(
        (&raw const crate::objc_extra::OBJC_CLASS_NSURLSESSIONCONFIGURATION) as *mut c_void,
        c"defaultSessionConfiguration",
    );
    let del_queue = msg_send0(
        (&raw const crate::objc_extra::OBJC_CLASS_NSOPERATIONQUEUE) as *mut c_void,
        c"currentQueue",
    );
    assert!(
        del_queue.is_null(),
        "[NSOperationQueue currentQueue] must return nil off-queue to avoid deadlocks"
    );
    let sess_fn: extern "C" fn(
        *mut c_void,
        *const c_char,
        *mut c_void,
        *mut c_void,
        *mut c_void,
    ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let session = sess_fn(
        (&raw const crate::objc_extra::OBJC_CLASS_NSURLSESSION) as *mut c_void,
        sel_register_name(c"sessionWithConfiguration:delegate:delegateQueue:".as_ptr()),
        cfg,
        del,
        del_queue,
    );

    let req = msg_send1(
        (&raw const crate::objc_extra::OBJC_CLASS_NSMUTABLEURLREQUEST) as *mut c_void,
        sel_register_name(c"requestWithURL:".as_ptr()),
        built_url,
    );
    msg_send1(
        req,
        sel_register_name(c"setHTTPMethod:".as_ptr()),
        cf::create_cf_string_from_str("POST"),
    );
    let post_body = b"serial=TESTKEY";
    msg_send1(
        req,
        sel_register_name(c"setHTTPBody:".as_ptr()),
        cf::cf_data_create(core::ptr::null(), post_body.as_ptr(), post_body.len() as isize),
    );
    let task = msg_send1(session, sel_register_name(c"dataTaskWithRequest:".as_ptr()), req);
    msg_send0(task, c"resume");
    // JUCE immediately calls finishTasksAndInvalidate right after [task resume]!
    msg_send0(session, c"finishTasksAndInvalidate");

    let (lk, cv) = &*done;
    let g = lk.lock().unwrap();
    let (g2, _) = cv
        .wait_timeout_while(g, std::time::Duration::from_secs(5), |d| !*d)
        .unwrap();
    assert!(*g2, "timed out waiting for deferred URLSession:didBecomeInvalidWithError:");
    let _ = srv.join();

    let (status, has_headers, events, sent_body) = {
        let g = state_slot.lock().unwrap();
        (g.0.status, g.0.has_headers, g.0.events.clone(), g.0.sent_body)
    };
    assert_eq!(status, 200);
    assert!(has_headers, "allHeaderFields must be non-null");
    assert_eq!(sent_body, post_body.len() as i64);
    assert_eq!(
        events,
        vec!["sent_body", "response", "data", "complete", "invalidated"]
    );

    // 4. Drain NSMutableData chunk by chunk using getBytes:length: + replaceBytesInRange:withBytes:length:
    let mut drained = Vec::new();
    let get_bytes_fn: extern "C" fn(*mut c_void, *const c_char, *mut u8, usize) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let replace_fn: extern "C" fn(
        *mut c_void,
        *const c_char,
        usize,
        usize,
        *const u8,
        usize,
    ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let sel_gb = sel_register_name(c"getBytes:length:".as_ptr());
    let sel_rep = sel_register_name(c"replaceBytesInRange:withBytes:length:".as_ptr());
    loop {
        let rem = msg_send0(mdata, c"length") as usize;
        if rem == 0 {
            break;
        }
        let take = rem.min(6);
        let mut chunk = vec![0u8; take];
        get_bytes_fn(mdata, sel_gb, chunk.as_mut_ptr(), take);
        replace_fn(mdata, sel_rep, 0, take, core::ptr::null(), 0);
        drained.extend_from_slice(&chunk);
    }
    assert_eq!(msg_send0(mdata, c"length") as usize, 0);
    assert_eq!(drained, b"registration-ok-payload");

    // 5. Verify [NSMutableData data] + appendData: multi-chunk and self-append safety.
    let self_buf = msg_send0(
        (&raw const crate::objc_extra::OBJC_CLASS_NSMUTABLEDATA) as *mut c_void,
        c"data",
    );
    let seed = cf::cf_data_create(core::ptr::null(), b"ab".as_ptr(), 2);
    msg_send1(self_buf, sel_register_name(c"appendData:".as_ptr()), seed);
    msg_send1(self_buf, sel_register_name(c"appendData:".as_ptr()), self_buf);
    let out_len = msg_send0(self_buf, c"length") as usize;
    assert_eq!(out_len, 4);
    let mut out_bytes = vec![0u8; out_len];
    get_bytes_fn(self_buf, sel_gb, out_bytes.as_mut_ptr(), out_len);
    assert_eq!(&out_bytes, b"abab");
}

#[test]
fn external_file_drop_dispatches_dragging_protocol_and_pasteboard_files() {
    #[derive(Default)]
    struct DropLog {
        events: Vec<&'static str>,
        avail_type: String,
        plist_paths: Vec<String>,
        url_paths: Vec<String>,
        loc: (f64, f64),
    }
    static DROP_LOG: Mutex<Option<DropLog>> = Mutex::new(None);

    extern "C" fn on_entered(
        _self: *mut c_void,
        _sel: *const c_char,
        sender: *mut c_void,
    ) -> usize {
        let pb = msg_send0(sender, c"draggingPasteboard");
        let get_pt: extern "C" fn(*mut c_void, *const c_char) -> darwin_gui::coregraphics::CGPoint =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let pt = get_pt(sender, sel_register_name(c"draggingLocation".as_ptr()));
        let want0 = cf::create_cf_string_from_str("public.text") as *const c_void;
        let want1 = cf::create_cf_string_from_str("NSFilenamesPboardType") as *const c_void;
        let want_arr = cf::cf_array_create(
            core::ptr::null(),
            [want0, want1].as_ptr(),
            2,
            core::ptr::null(),
        );
        let avail = msg_send1(
            pb,
            sel_register_name(c"availableTypeFromArray:".as_ptr()),
            want_arr,
        );
        let types = msg_send0(pb, c"types");
        assert!(cf::cf_array_get_count(types) >= 2);
        if let Some(ref mut log) = *DROP_LOG.lock().unwrap() {
            log.events.push("entered");
            log.avail_type = cf::read_cf_string(avail).unwrap_or_default();
            log.loc = (pt.x, pt.y);
        }
        1 // NSDragOperationCopy
    }

    extern "C" fn on_prepare(
        _self: *mut c_void,
        _sel: *const c_char,
        _sender: *mut c_void,
    ) -> usize {
        if let Some(ref mut log) = *DROP_LOG.lock().unwrap() {
            log.events.push("prepare");
        }
        1
    }

    extern "C" fn on_perform(
        _self: *mut c_void,
        _sel: *const c_char,
        sender: *mut c_void,
    ) -> usize {
        let pb = msg_send0(sender, c"draggingPasteboard");
        let pl = msg_send1(
            pb,
            sel_register_name(c"propertyListForType:".as_ptr()),
            cf::create_cf_string_from_str("NSFilenamesPboardType"),
        );
        let mut plist_paths = Vec::new();
        for i in 0..cf::cf_array_get_count(pl).max(0) {
            if let Some(s) = cf::read_cf_string(cf::cf_array_get_value_at_index(pl, i)) {
                plist_paths.push(s);
            }
        }

        let nsurl_cls = (&raw const OBJC_CLASS_NSURL) as *const c_void;
        let classes = cf::cf_array_create(
            core::ptr::null(),
            &raw const nsurl_cls,
            1,
            core::ptr::null(),
        );
        let read_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(objc_msg_send as *const ()) };
        let urls = read_fn(
            pb,
            sel_register_name(c"readObjectsForClasses:options:".as_ptr()),
            classes,
            core::ptr::null_mut(),
        );
        let mut url_paths = Vec::new();
        for i in 0..cf::cf_array_get_count(urls).max(0) {
            let u = cf::cf_array_get_value_at_index(urls, i);
            assert_eq!(
                msg_send0(u as *mut c_void, c"isFileURL") as usize,
                1,
                "dropped file NSURL must report isFileURL == YES"
            );
            let p = cf::cf_url_copy_file_system_path(u, 0);
            if let Some(s) = cf::read_cf_string(p) {
                url_paths.push(s);
            }
        }
        let web_url = msg_send1(
            (&raw const OBJC_CLASS_NSURL) as *mut c_void,
            sel_register_name(c"URLWithString:".as_ptr()),
            cf::create_cf_string_from_str("https://example.com"),
        );
        assert_eq!(
            msg_send0(web_url, c"isFileURL") as usize,
            0,
            "https NSURL must report isFileURL == NO"
        );

        if let Some(ref mut log) = *DROP_LOG.lock().unwrap() {
            log.events.push("perform");
            log.plist_paths = plist_paths;
            log.url_paths = url_paths;
        }
        1
    }

    extern "C" fn on_conclude(
        _self: *mut c_void,
        _sel: *const c_char,
        _sender: *mut c_void,
    ) {
        if let Some(ref mut log) = *DROP_LOG.lock().unwrap() {
            log.events.push("conclude");
        }
    }

    let cls = objc_allocate_class_pair(
        &raw const OBJC_CLASS_NSVIEW,
        c"TestExternalFileDropView".as_ptr(),
        0,
    );
    objc_class_add_method(
        cls,
        sel_register_name(c"draggingEntered:".as_ptr()),
        on_entered as *const () as usize as *mut c_void,
        c"Q@:@".as_ptr(),
    );
    objc_class_add_method(
        cls,
        sel_register_name(c"prepareForDragOperation:".as_ptr()),
        on_prepare as *const () as usize as *mut c_void,
        c"B@:@".as_ptr(),
    );
    objc_class_add_method(
        cls,
        sel_register_name(c"performDragOperation:".as_ptr()),
        on_perform as *const () as usize as *mut c_void,
        c"B@:@".as_ptr(),
    );
    objc_class_add_method(
        cls,
        sel_register_name(c"concludeDragOperation:".as_ptr()),
        on_conclude as *const () as usize as *mut c_void,
        c"v@:@".as_ptr(),
    );
    objc_register_class_pair(cls);

    let win = objc_alloc((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void);
    let view = objc_alloc(cls as *mut c_void);
    WINDOW_FRAMES.lock().insert(
        win as usize,
        darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
            size: darwin_gui::coregraphics::CGSize {
                width: 800.0,
                height: 600.0,
            },
        },
    );
    WINDOW_VIEWS.lock().insert(win as usize, view as usize);
    VIEW_TO_WINDOW.lock().insert(view as usize, win as usize);

    *DROP_LOG.lock().unwrap() = Some(DropLog::default());
    let dropped = vec![
        "/home/user/clip 1.mov".to_string(),
        "/tmp/overlay.png".to_string(),
    ];
    dispatch_external_file_drop(win as usize, 120, 150, dropped.clone());

    let log = DROP_LOG.lock().unwrap().take().unwrap();
    assert_eq!(log.events, vec!["entered", "prepare", "perform", "conclude"]);
    assert_eq!(log.avail_type, "NSFilenamesPboardType");
    assert_eq!(log.plist_paths, dropped);
    assert_eq!(log.url_paths, dropped);
    assert_eq!(log.loc, (120.0, 450.0));
    assert!(DRAG_DROP_FILES.lock().unwrap().is_empty());
    assert!(ACTIVE_DRAG.lock().unwrap().is_none());
}

#[test]
fn objc_get_class_list_and_nsvalue_pointer_set_pruning() {
    let cls_base = objc_allocate_class_pair(
        (&raw const OBJC_CLASS_NSOBJECT) as *const ObjcClass,
        c"TestMidiBase_Snoize".as_ptr(),
        0,
    );
    assert!(!cls_base.is_null());
    objc_register_class_pair(cls_base);

    let cls_sub = objc_allocate_class_pair(
        cls_base as *const ObjcClass,
        c"TestMidiSub_Snoize".as_ptr(),
        0,
    );
    assert!(!cls_sub.is_null());
    objc_register_class_pair(cls_sub);

    let cls_base = cls_base as *const c_void;
    let cls_sub = cls_sub as *const c_void;

    // objc_getClassList returns registered classes (retry loop handles parallel registrations)
    let mut total = crate::objc_extra::objc_get_class_list(core::ptr::null_mut(), 0);
    assert!(total >= 2);
    let mut buf: Vec<*const c_void>;
    loop {
        buf = vec![core::ptr::null::<c_void>(); total as usize];
        let filled = crate::objc_extra::objc_get_class_list(buf.as_mut_ptr(), total);
        if filled <= total {
            buf.truncate(filled as usize);
            break;
        }
        total = filled;
    }
    assert!(buf.contains(&cls_base));
    assert!(buf.contains(&cls_sub));

    // +[Class superclass] returns cls_base for cls_sub (not metaclass superclass)
    let got_super = msg_send0(cls_sub as *mut c_void, c"superclass");
    assert_eq!(got_super as *const c_void, cls_base);

    // NSValue valueWithPointer: / pointerValue + NSSet equality pruning
    let v_base_1 = msg_send1(
        (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void,
        sel_register_name(c"valueWithPointer:".as_ptr()),
        cls_base as *mut c_void,
    );
    let v_base_2 = msg_send1(
        (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void,
        sel_register_name(c"valueWithPointer:".as_ptr()),
        cls_base as *mut c_void,
    );
    let v_sub = msg_send1(
        (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void,
        sel_register_name(c"valueWithPointer:".as_ptr()),
        cls_sub as *mut c_void,
    );
    assert_ne!(v_base_1, v_base_2);
    assert_eq!(msg_send0(v_base_1, c"pointerValue") as *const c_void, cls_base);
    assert_eq!(
        msg_send1(v_base_1, sel_register_name(c"isEqual:".as_ptr()), v_base_2) as usize,
        1
    );
    assert_eq!(
        msg_send1(v_base_1, sel_register_name(c"isEqual:".as_ptr()), v_sub) as usize,
        0
    );

    let set1 = msg_send0((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void, c"set");
    msg_send1(set1, sel_register_name(c"addObject:".as_ptr()), v_base_1);
    msg_send1(set1, sel_register_name(c"addObject:".as_ptr()), v_sub);
    let set2 = msg_send1(
        objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void),
        sel_register_name(c"initWithSet:".as_ptr()),
        set1,
    );
    assert_eq!(
        msg_send1(set2, sel_register_name(c"containsObject:".as_ptr()), v_base_2) as usize,
        1
    );
    msg_send1(set2, sel_register_name(c"removeObject:".as_ptr()), v_base_2);
    assert_eq!(
        msg_send1(set2, sel_register_name(c"containsObject:".as_ptr()), v_base_1) as usize,
        0
    );
    assert_eq!(
        msg_send1(set2, sel_register_name(c"containsObject:".as_ptr()), v_sub) as usize,
        1
    );

    // cf_dictionary_add_value retains value across CFRelease (SnoizeMIDI initialMIDISetup)
    let outer = cf::cf_dictionary_create_mutable(
        core::ptr::null(),
        0,
        core::ptr::null(),
        core::ptr::null(),
    );
    let inner = cf::cf_dictionary_create_mutable(
        core::ptr::null(),
        0,
        core::ptr::null(),
        core::ptr::null(),
    );
    let k = cf::create_cf_string_from_str("k");
    let v = cf::create_cf_string_from_str("v");
    cf::cf_dictionary_set_value(inner, k, v);
    cf::cf_dictionary_add_value(outer, cls_sub, inner);
    cf::cf_release(inner);
    let got_inner = cf::cf_dictionary_get_value(outer, cls_sub);
    assert_eq!(got_inner, inner as *const c_void);
    assert_eq!(cf::cf_dictionary_get_count(got_inner), 1);
    cf::cf_release(outer);
}

#[test]
fn objc_opt_self_invokes_initialize_superclass_first_once() {
    static ORDER: std::sync::Mutex<Vec<&'static str>> = std::sync::Mutex::new(Vec::new());
    extern "C" fn base_init(_self: *mut c_void, _sel: *const c_char) {
        ORDER.lock().unwrap().push("base");
    }
    extern "C" fn sub_init(_self: *mut c_void, _sel: *const c_char) {
        ORDER.lock().unwrap().push("sub");
    }
    ORDER.lock().unwrap().clear();

    let base = objc_allocate_class_pair(
        (&raw const OBJC_CLASS_NSOBJECT) as *const ObjcClass,
        c"TestInitBase_OptSelf".as_ptr(),
        0,
    );
    assert!(!base.is_null());
    let base_meta = unsafe { (*(base as *const ObjcClass)).isa as *mut c_void };
    objc_class_add_method(
        base_meta,
        sel_register_name(c"initialize".as_ptr()),
        base_init as *const () as *const c_void,
        c"v@:".as_ptr(),
    );
    objc_register_class_pair(base);

    let sub = objc_allocate_class_pair(
        base as *const ObjcClass,
        c"TestInitSub_OptSelf".as_ptr(),
        0,
    );
    assert!(!sub.is_null());
    let sub_meta = unsafe { (*(sub as *const ObjcClass)).isa as *mut c_void };
    objc_class_add_method(
        sub_meta,
        sel_register_name(c"initialize".as_ptr()),
        sub_init as *const () as *const c_void,
        c"v@:".as_ptr(),
    );
    objc_register_class_pair(sub);

    assert_eq!(objc_opt_self(sub), sub);
    assert_eq!(*ORDER.lock().unwrap(), vec!["base", "sub"]);
    // Subsequent calls must not re-invoke +initialize
    assert_eq!(objc_opt_self(sub), sub);
    assert_eq!(objc_opt_self(base), base);
    assert_eq!(*ORDER.lock().unwrap(), vec!["base", "sub"]);
}

#[test]
fn nsrunning_application_current_application_and_properties() {
    let cls = (&raw const OBJC_CLASS_NSRUNNINGAPPLICATION) as *mut c_void;
    let cur = msg_send0(cls, c"currentApplication");
    assert!(!cur.is_null());
    assert_eq!(
        msg_send1(cur, sel_register_name(c"isKindOfClass:".as_ptr()), cls) as usize,
        1
    );

    let pid = unsafe { crate::getpid() };
    assert_eq!(msg_send0(cur, c"processIdentifier") as usize as i32, pid);
    assert_eq!(
        msg_send1(
            cur,
            sel_register_name(c"activateWithOptions:".as_ptr()),
            1usize as *mut c_void
        ) as usize,
        1
    );
    assert_eq!(msg_send0(cur, c"isFinishedLaunching") as usize, 1);
    assert_eq!(msg_send0(cur, c"isTerminated") as usize, 0);

    let name_obj = msg_send0(cur, c"localizedName");
    let name = cf::read_cf_string(name_obj).expect("localizedName must return NSString");
    assert!(!name.is_empty());
    assert_ne!(name, "Built-in Display");

    assert_eq!(
        msg_send1(
            cls,
            sel_register_name(c"runningApplicationWithProcessIdentifier:".as_ptr()),
            pid as usize as *mut c_void
        ),
        cur
    );
    assert!(
        msg_send1(
            cls,
            sel_register_name(c"runningApplicationWithProcessIdentifier:".as_ptr()),
            (-1i32) as usize as *mut c_void
        )
        .is_null()
    );

    let app = (&raw const NSAPP_SINGLETON) as *mut c_void;
    assert_eq!(
        msg_send1(
            app,
            sel_register_name(c"setActivationPolicy:".as_ptr()),
            0usize as *mut c_void
        ) as usize,
        1
    );
}

#[test]
fn nsstatus_bar_system_status_bar_and_status_item_button() {
    let sb_cls = (&raw const OBJC_CLASS_NSSTATUSBAR) as *mut c_void;
    let si_cls = (&raw const OBJC_CLASS_NSSTATUSITEM) as *mut c_void;
    let btn_cls = (&raw const OBJC_CLASS_NSBUTTON) as *mut c_void;

    let sb = msg_send0(sb_cls, c"systemStatusBar");
    assert!(!sb.is_null());
    assert_eq!(
        msg_send1(sb, sel_register_name(c"isKindOfClass:".as_ptr()), sb_cls) as usize,
        1
    );

    let item_fn: extern "C" fn(*mut c_void, *const c_char, f64) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let item = item_fn(
        sb,
        sel_register_name(c"statusItemWithLength:".as_ptr()),
        -1.0,
    );
    assert!(!item.is_null());
    assert_eq!(
        msg_send1(item, sel_register_name(c"isKindOfClass:".as_ptr()), si_cls) as usize,
        1
    );

    let btn = msg_send0(item, c"button");
    assert!(!btn.is_null());
    assert_eq!(
        msg_send1(btn, sel_register_name(c"isKindOfClass:".as_ptr()), btn_cls) as usize,
        1
    );
    assert_eq!(msg_send0(item, c"button"), btn);

    msg_send1(item, sel_register_name(c"setVisible:".as_ptr()), 0usize as *mut c_void);
    assert_eq!(msg_send0(item, c"isVisible") as usize, 0);
    msg_send1(item, sel_register_name(c"setVisible:".as_ptr()), 1usize as *mut c_void);
    assert_eq!(msg_send0(item, c"isVisible") as usize, 1);

    msg_send1(sb, sel_register_name(c"removeStatusItem:".as_ptr()), item);
    assert_eq!(msg_send0(item, c"isVisible") as usize, 0);
}

#[test]
fn nsdata_init_with_bytes_no_copy_deallocator_copies_and_invokes_block() {
    #[repr(C)]
    struct BlockDesc {
        reserved: usize,
        size: usize,
    }
    unsafe impl Sync for BlockDesc {}

    #[repr(C)]
    struct DeallocBlock {
        isa: *const c_void,
        flags: i32,
        reserved: i32,
        invoke: extern "C" fn(*mut DeallocBlock, *mut c_void, usize),
        descriptor: *const BlockDesc,
        called_ptr: *mut usize,
        called_len: *mut usize,
    }

    static DESC: BlockDesc = BlockDesc {
        reserved: 0,
        size: core::mem::size_of::<DeallocBlock>(),
    };

    extern "C" fn on_dealloc(blk: *mut DeallocBlock, ptr: *mut c_void, len: usize) {
        unsafe {
            *(*blk).called_ptr = ptr as usize;
            *(*blk).called_len = len;
        }
    }

    let payload = b"lux-tray-icon-bytes";
    let mut called_ptr = 0usize;
    let mut called_len = 0usize;
    let mut blk = DeallocBlock {
        isa: (&raw const NS_CONCRETE_STACK_BLOCK) as *const c_void,
        flags: 0,
        reserved: 0,
        invoke: on_dealloc,
        descriptor: &raw const DESC,
        called_ptr: &raw mut called_ptr,
        called_len: &raw mut called_len,
    };

    let raw_data = objc_alloc((&raw const OBJC_CLASS_NSDATA) as *mut c_void);
    let init_fn: extern "C" fn(*mut c_void, *const c_char, *const u8, usize, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    let data = init_fn(
        raw_data,
        sel_register_name(c"initWithBytesNoCopy:length:deallocator:".as_ptr()),
        payload.as_ptr(),
        payload.len(),
        (&raw mut blk) as *mut c_void,
    );
    assert!(!data.is_null());
    assert_eq!(called_ptr, payload.as_ptr() as usize);
    assert_eq!(called_len, payload.len());
    assert_eq!(cf::read_cf_data_bytes(data).as_deref(), Some(&payload[..]));
    cf::cf_release(data);
}

#[test]
fn mouse_down_view_cleared_on_window_hide_close_and_dealloc() {
    let win = objc_alloc((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void);
    let cv = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
    let sub = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
    assert!(!win.is_null() && !cv.is_null() && !sub.is_null());

    msg_send1(win, sel_register_name(c"setContentView:".as_ptr()), cv);
    msg_send1(cv, sel_register_name(c"addSubview:".as_ptr()), sub);
    WINDOW_VISIBLE.lock().insert(win as usize, true);

    MOUSE_DOWN_VIEW.store(sub as usize, Ordering::Release);
    assert_eq!(live_mouse_down_view(), Some(sub as usize));

    // Hiding the owning window via orderOut: clears MOUSE_DOWN_VIEW
    msg_send1(
        win,
        sel_register_name(c"orderOut:".as_ptr()),
        core::ptr::null_mut(),
    );
    assert_eq!(MOUSE_DOWN_VIEW.load(Ordering::Acquire), 0);
    assert_eq!(live_mouse_down_view(), None);

    // Re-show and detach subview via removeFromSuperview
    WINDOW_VISIBLE.lock().insert(win as usize, true);
    MOUSE_DOWN_VIEW.store(sub as usize, Ordering::Release);
    assert_eq!(live_mouse_down_view(), Some(sub as usize));
    msg_send0(sub, c"removeFromSuperview");
    assert_eq!(MOUSE_DOWN_VIEW.load(Ordering::Acquire), 0);
    assert_eq!(live_mouse_down_view(), None);

    // Re-attach and dealloc content view
    msg_send1(cv, sel_register_name(c"addSubview:".as_ptr()), sub);
    MOUSE_DOWN_VIEW.store(cv as usize, Ordering::Release);
    assert_eq!(live_mouse_down_view(), Some(cv as usize));
    cleanup_deallocated_objc_object(cv as usize);
    assert_eq!(MOUSE_DOWN_VIEW.load(Ordering::Acquire), 0);
    assert_eq!(live_mouse_down_view(), None);

    // Lazily clear if window visibility flips to false directly
    let cv2 = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
    assert!(!cv2.is_null());
    msg_send1(win, sel_register_name(c"setContentView:".as_ptr()), cv2);
    WINDOW_VISIBLE.lock().insert(win as usize, true);
    MOUSE_DOWN_VIEW.store(cv2 as usize, Ordering::Release);
    assert_eq!(live_mouse_down_view(), Some(cv2 as usize));
    WINDOW_VISIBLE.lock().insert(win as usize, false);
    assert_eq!(live_mouse_down_view(), None);
    assert_eq!(MOUSE_DOWN_VIEW.load(Ordering::Acquire), 0);

    cleanup_deallocated_objc_object(sub as usize);
    cleanup_deallocated_objc_object(cv2 as usize);
    cleanup_deallocated_objc_object(win as usize);
}
