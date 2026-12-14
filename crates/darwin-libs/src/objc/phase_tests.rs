use super::*;

fn msg_send3(
    obj: *mut c_void,
    sel: *const c_char,
    a1: *mut c_void,
    a2: usize,
    a3: usize,
) -> *mut c_void {
    let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, usize, usize) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    f(obj, sel, a1, a2, a3)
}

#[test]
fn phase1_table_cell_view_mount_layout_and_generic_subview_paint() {
    let tv = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSTABLEVIEW) as *mut c_void);
    let cell = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
    let tf = objc_alloc((&raw const OBJC_CLASS_NSTEXTFIELD) as *mut c_void);
    let btn = objc_alloc((&raw const OBJC_CLASS_NSBUTTON) as *mut c_void);

    let title_str = cf::create_cf_string_from_str("Live Cell Label");
    let _ = msg_send1(tf, sel_register_name(c"setStringValue:".as_ptr()), title_str);
    let btn_str = cf::create_cf_string_from_str("Go");
    let _ = msg_send1(btn, sel_register_name(c"setTitle:".as_ptr()), btn_str);
    NIB_VIEW_META.lock().entry(btn as usize).and_modify(|m| {
        m.kind = crate::nib::NibViewKind::Button;
        m.bordered = true;
    });
    WINDOW_FRAMES.lock().insert(
        tf as usize,
        darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 4.0, y: 2.0 },
            size: darwin_gui::coregraphics::CGSize { width: 120.0, height: 20.0 },
        },
    );
    WINDOW_FRAMES.lock().insert(
        btn as usize,
        darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 130.0, y: 2.0 },
            size: darwin_gui::coregraphics::CGSize { width: 48.0, height: 20.0 },
        },
    );

    let _ = msg_send1(cell, sel_register_name(c"addSubview:".as_ptr()), tf);
    let _ = msg_send1(cell, sel_register_name(c"addSubview:".as_ptr()), btn);
    let _ = msg_send1(cell, sel_register_name(c"setObjectValue:".as_ptr()), title_str);
    assert_eq!(msg_send0(cell, c"objectValue"), title_str);

    let _ = msg_send1(cell, sel_register_name(c"setBackgroundStyle:".as_ptr()), 1usize as *mut c_void);
    assert_eq!(msg_send0(cell, c"backgroundStyle") as isize, 1);

    let row_view = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSTABLEROWVIEW) as *mut c_void);
    let _ = msg_send1(row_view, sel_register_name(c"setSelected:".as_ptr()), 1usize as *mut c_void);
    assert_eq!(msg_send0(row_view, c"isSelected") as usize, 1);
    assert_eq!(msg_send0(row_view, c"interiorBackgroundStyle") as isize, 1);
    let _ = msg_send1(row_view, sel_register_name(c"setGroupRowStyle:".as_ptr()), 1usize as *mut c_void);
    assert_eq!(msg_send0(row_view, c"isGroupRowStyle") as usize, 1);

    // Paint the cell generically into a 200x32 BGRA buffer and verify non-zero pixels are drawn.
    let w = 200usize;
    let h = 32usize;
    let mut pixels = vec![0u8; w * h * 4];
    let painted = renderer::widgets::paint_table_cell_view(
        &mut pixels,
        w,
        h,
        cell as usize,
        0,
        0,
        200,
        24,
        false,
        core::ptr::null_mut(),
        core::ptr::null_mut(),
    );
    assert!(painted);
    assert!(pixels.iter().any(|&b| b != 0));
    let _ = msg_send0(tv, c"dealloc");
}

#[test]
fn phase1_scroll_view_and_view_geometry_hit_test_and_tag() {
    let sv = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSSCROLLVIEW) as *mut c_void);
    let doc = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
    let child = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);

    WINDOW_FRAMES.lock().insert(
        sv as usize,
        darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
            size: darwin_gui::coregraphics::CGSize { width: 400.0, height: 300.0 },
        },
    );
    WINDOW_FRAMES.lock().insert(
        doc as usize,
        darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
            size: darwin_gui::coregraphics::CGSize { width: 400.0, height: 800.0 },
        },
    );
    WINDOW_FRAMES.lock().insert(
        child as usize,
        darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 20.0, y: 30.0 },
            size: darwin_gui::coregraphics::CGSize { width: 100.0, height: 50.0 },
        },
    );

    let _ = msg_send1(sv, sel_register_name(c"setDocumentView:".as_ptr()), doc);
    assert_eq!(msg_send0(sv, c"documentView"), doc);
    let clip = msg_send0(sv, c"contentView");
    assert!(!clip.is_null());
    assert_ne!(clip, doc);

    // scrollToPoint: updates documentVisibleRect origin
    objc_scroll_to_point(
        clip,
        sel_register_name(c"scrollToPoint:".as_ptr()),
        darwin_gui::coregraphics::CGPoint { x: 10.0, y: 45.0 },
    );
    let mut vis = darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
        size: darwin_gui::coregraphics::CGSize { width: 0.0, height: 0.0 },
    };
    objc_msg_send_stret(
        (&raw mut vis) as *mut c_void,
        sv,
        sel_register_name(c"documentVisibleRect".as_ptr()),
        0,
        0,
        0,
        vis,
    );
    assert!((vis.origin.x - 10.0).abs() < 1e-6);
    assert!((vis.origin.y - 45.0).abs() < 1e-6);

    // viewWithTag: recursive lookup
    let _ = msg_send1(doc, sel_register_name(c"addSubview:".as_ptr()), child);
    let _ = msg_send1(child, sel_register_name(c"setTag:".as_ptr()), 777usize as *mut c_void);
    assert_eq!(
        msg_send1(sv, sel_register_name(c"viewWithTag:".as_ptr()), 777usize as *mut c_void),
        child
    );

    // hitTest: finds deepest subview containing point
    let hit = objc_view_hit_test(
        doc,
        sel_register_name(c"hitTest:".as_ptr()),
        darwin_gui::coregraphics::CGPoint { x: 40.0, y: 50.0 },
    );
    assert_eq!(hit, child);
    let miss = objc_view_hit_test(
        doc,
        sel_register_name(c"hitTest:".as_ptr()),
        darwin_gui::coregraphics::CGPoint { x: 500.0, y: 50.0 },
    );
    assert!(miss.is_null());
}

#[test]
fn phase2_nscontrol_numeric_values_and_convenience_constructors() {
    let btn_cls = (&raw const OBJC_CLASS_NSBUTTON) as *mut c_void;
    let tf_cls = (&raw const OBJC_CLASS_NSTEXTFIELD) as *mut c_void;

    let btn = msg_send3(
        btn_cls,
        sel_register_name(c"buttonWithTitle:target:action:".as_ptr()),
        cf::create_cf_string_from_str("Apply"),
        0x1000,
        0x2000,
    );
    assert!(!btn.is_null());
    assert_eq!(cf::read_cf_string(msg_send0(btn, c"title")).as_deref(), Some("Apply"));

    let cb = msg_send3(
        btn_cls,
        sel_register_name(c"checkboxWithTitle:target:action:".as_ptr()),
        cf::create_cf_string_from_str("Auto-Load"),
        0,
        0,
    );
    assert!(!cb.is_null());
    assert_eq!(cf::read_cf_string(msg_send0(cb, c"title")).as_deref(), Some("Auto-Load"));

    let lbl = msg_send1(
        tf_cls,
        sel_register_name(c"labelWithString:".as_ptr()),
        cf::create_cf_string_from_str("Status"),
    );
    assert_eq!(cf::read_cf_string(msg_send0(lbl, c"stringValue")).as_deref(), Some("Status"));

    let field = msg_send1(
        tf_cls,
        sel_register_name(c"textFieldWithString:".as_ptr()),
        cf::create_cf_string_from_str("12.5"),
    );
    assert!((objc_number_double_value(field, sel_register_name(c"doubleValue".as_ptr())) - 12.5).abs() < 1e-6);

    objc_control_set_double_value(field, sel_register_name(c"setDoubleValue:".as_ptr()), 42.25);
    assert!((objc_number_double_value(field, sel_register_name(c"doubleValue".as_ptr())) - 42.25).abs() < 1e-6);
    assert!((objc_number_float_value(field, sel_register_name(c"floatValue".as_ptr())) - 42.25f32).abs() < 1e-4);

    let _ = msg_send1(field, sel_register_name(c"setIntegerValue:".as_ptr()), 99usize as *mut c_void);
    assert_eq!(msg_send0(field, c"integerValue") as isize, 99);
}

#[test]
fn phase2_array_controller_sort_and_user_defaults_typed_accessors() {
    let ac = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSARRAYCONTROLLER) as *mut c_void);
    let make_row = |name: &str| {
        let d = cf::cf_dictionary_create_mutable(
            core::ptr::null(),
            0,
            core::ptr::null(),
            core::ptr::null(),
        );
        cf::cf_dictionary_set_value(
            d,
            cf::create_cf_string_from_str("name"),
            cf::create_cf_string_from_str(name),
        );
        d
    };
    let r1 = make_row("Charlie");
    let r2 = make_row("Alpha");
    let r3 = make_row("Bravo");
    let _ = msg_send1(ac, sel_register_name(c"addObject:".as_ptr()), r1);
    let _ = msg_send1(ac, sel_register_name(c"addObject:".as_ptr()), r2);
    let _ = msg_send1(ac, sel_register_name(c"addObject:".as_ptr()), r3);

    let sd = msg_send2(
        (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void,
        sel_register_name(c"sortDescriptorWithKey:ascending:".as_ptr()),
        cf::create_cf_string_from_str("name"),
        1usize as *mut c_void,
    );
    let sd_arr = cf::cf_array_create(core::ptr::null(), &raw const sd as *const *const c_void, 1, core::ptr::null());
    let _ = msg_send1(ac, sel_register_name(c"setSortDescriptors:".as_ptr()), sd_arr);

    let arranged = msg_send0(ac, c"arrangedObjects");
    assert_eq!(cf::cf_array_get_count(arranged), 3);
    assert_eq!(cf::cf_array_get_value_at_index(arranged, 0) as *mut c_void, r2);
    assert_eq!(cf::cf_array_get_value_at_index(arranged, 1) as *mut c_void, r3);
    assert_eq!(cf::cf_array_get_value_at_index(arranged, 2) as *mut c_void, r1);

    // NSUserDefaults typed accessors
    let ud = (&raw const NSUSERDEFAULTS_SINGLETON) as *mut c_void;
    let k_dbl = cf::create_cf_string_from_str("phase2_test_dbl");
    objc_defaults_set_double_for_key(ud, sel_register_name(c"setDouble:forKey:".as_ptr()), 3.5, k_dbl);
    let got_d = objc_defaults_double_for_key(ud, sel_register_name(c"doubleForKey:".as_ptr()), k_dbl);
    assert!((got_d - 3.5).abs() < 1e-6);

    let k_url = cf::create_cf_string_from_str("phase2_test_url");
    let _ = msg_send2(
        ud,
        sel_register_name(c"setObject:forKey:".as_ptr()),
        cf::create_cf_string_from_str("/tmp/test.qlab5"),
        k_url,
    );
    let u = msg_send1(ud, sel_register_name(c"URLForKey:".as_ptr()), k_url);
    assert!(!u.is_null());
}

#[test]
fn phase2_nserror_pasteboard_document_bezier_and_nsimage_focus() {
    // NSError
    let ui = cf::cf_dictionary_create_mutable(core::ptr::null(), 0, core::ptr::null(), core::ptr::null());
    cf::cf_dictionary_set_value(
        ui,
        cf::create_cf_string_from_str("NSLocalizedDescription"),
        cf::create_cf_string_from_str("Disk full"),
    );
    let err = msg_send3(
        (&raw const crate::objc_extra::OBJC_CLASS_NSERROR) as *mut c_void,
        sel_register_name(c"errorWithDomain:code:userInfo:".as_ptr()),
        cf::create_cf_string_from_str("NSPOSIXErrorDomain"),
        28,
        ui as usize,
    );
    assert_eq!(cf::read_cf_string(msg_send0(err, c"domain")).as_deref(), Some("NSPOSIXErrorDomain"));
    assert_eq!(msg_send0(err, c"code") as isize, 28);
    assert_eq!(cf::read_cf_string(msg_send0(err, c"localizedDescription")).as_deref(), Some("Disk full"));
    assert_eq!(msg_send0(err, c"userInfo"), ui);

    // NSPasteboard
    let pb = (&raw const NSPASTEBOARD_GENERAL_SINGLETON) as *mut c_void;
    let _ = msg_send0(pb, c"clearContents");
    let ty = cf::create_cf_string_from_str("public.utf8-plain-text");
    let _ = msg_send2(
        pb,
        sel_register_name(c"setString:forType:".as_ptr()),
        cf::create_cf_string_from_str("hello macrun"),
        ty,
    );
    let got = msg_send1(pb, sel_register_name(c"stringForType:".as_ptr()), ty);
    assert_eq!(cf::read_cf_string(got).as_deref(), Some("hello macrun"));

    // NSDocument file I/O
    let doc = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSDOCUMENT) as *mut c_void);
    let payload = b"macrun-doc-payload";
    let data = cf::cf_data_create(core::ptr::null(), payload.as_ptr(), payload.len() as isize);
    let ftype = cf::create_cf_string_from_str("public.data");
    assert_eq!(
        msg_send3(doc, sel_register_name(c"readFromData:ofType:error:".as_ptr()), data, ftype as usize, 0) as usize,
        1
    );
    let _ = msg_send1(doc, sel_register_name(c"updateChangeCount:".as_ptr()), 0usize as *mut c_void);
    assert_eq!(msg_send0(doc, c"isDocumentEdited") as usize, 1);

    let tmp_path = std::env::temp_dir().join(format!("macrun_phase2_doc_{}.bin", std::process::id()));
    let tmp_url = msg_send1(
        (&raw const OBJC_CLASS_NSURL) as *mut c_void,
        sel_register_name(c"fileURLWithPath:".as_ptr()),
        cf::create_cf_string_from_str(tmp_path.to_str().unwrap()),
    );
    assert_eq!(
        msg_send3(doc, sel_register_name(c"writeToURL:ofType:error:".as_ptr()), tmp_url, ftype as usize, 0) as usize,
        1
    );
    assert_eq!(msg_send0(doc, c"isDocumentEdited") as usize, 0);
    assert_eq!(std::fs::read(&tmp_path).unwrap(), payload);
    let _ = std::fs::remove_file(&tmp_path);

    // NSImage lockFocus / NSBezierPath / unlockFocus / TIFFRepresentation / SF Symbol
    let img = objc_alloc((&raw const OBJC_CLASS_NSIMAGE) as *mut c_void);
    IMAGE_SIZES.lock().insert(img as usize, darwin_gui::coregraphics::CGSize { width: 24.0, height: 24.0 });
    let _ = msg_send0(img, c"lockFocus");
    let path = msg_send0((&raw const crate::objc_extra::OBJC_CLASS_NSBEZIERPATH) as *mut c_void, c"bezierPath");
    objc_bezier_move_to(path, sel_register_name(c"moveToPoint:".as_ptr()), darwin_gui::coregraphics::CGPoint { x: 2.0, y: 2.0 });
    objc_bezier_line_to(path, sel_register_name(c"lineToPoint:".as_ptr()), darwin_gui::coregraphics::CGPoint { x: 20.0, y: 20.0 });
    let _ = msg_send0(path, c"stroke");
    let _ = msg_send0(img, c"unlockFocus");
    let tiff = msg_send0(img, c"TIFFRepresentation");
    assert!(!tiff.is_null());
    assert!(cf::cf_data_get_length(tiff) > 16);

    let sym = msg_send2(
        (&raw const OBJC_CLASS_NSIMAGE) as *mut c_void,
        sel_register_name(c"imageWithSystemSymbolName:accessibilityDescription:".as_ptr()),
        cf::create_cf_string_from_str("gearshape"),
        core::ptr::null_mut(),
    );
    assert!(!sym.is_null());
}

#[test]
fn phase3_calayer_tree_compositor_and_basic_animation() {
    let root = objc_alloc((&raw const OBJC_CLASS_CALAYER) as *mut c_void);
    let sub1 = objc_alloc((&raw const OBJC_CLASS_CALAYER) as *mut c_void);
    let sub2 = objc_alloc((&raw const OBJC_CLASS_CALAYER) as *mut c_void);

    let _ = msg_send1(root, sel_register_name(c"addSublayer:".as_ptr()), sub1);
    let _ = msg_send2(root, sel_register_name(c"insertSublayer:atIndex:".as_ptr()), sub2, core::ptr::null_mut());
    assert_eq!(msg_send0(sub2, c"superlayer"), root);
    let subs = msg_send0(root, c"sublayers");
    assert_eq!(cf::cf_array_get_count(subs), 2);
    assert_eq!(cf::cf_array_get_value_at_index(subs, 0) as *mut c_void, sub2);
    assert_eq!(cf::cf_array_get_value_at_index(subs, 1) as *mut c_void, sub1);

    // Configure background + geometry and composite into an offscreen CGBitmapContext
    {
        let mut g = CA_LAYERS.lock();
        let r = g.entry(root as usize).or_default();
        r.bounds = darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
            size: darwin_gui::coregraphics::CGSize { width: 64.0, height: 64.0 },
        };
        r.position = darwin_gui::coregraphics::CGPoint { x: 32.0, y: 32.0 };
        r.bg_rgba = Some([0x40, 0x80, 0xC0, 0xFF]);

        let c = g.entry(sub1 as usize).or_default();
        c.bounds = darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
            size: darwin_gui::coregraphics::CGSize { width: 20.0, height: 20.0 },
        };
        c.position = darwin_gui::coregraphics::CGPoint { x: 20.0, y: 20.0 };
        c.bg_rgba = Some([0xFF, 0x30, 0x30, 0xFF]);
    }
    let mut buf = vec![0u8; 64 * 64 * 4];
    let ctx = darwin_gui::coregraphics::cg_bitmap_context_create(
        buf.as_mut_ptr() as *mut c_void,
        64,
        64,
        8,
        64 * 4,
        core::ptr::null(),
        0x2006,
    );
    composite_calayer_tree(root as usize, ctx, 0.0, 0.0, 1.0, 0);
    darwin_gui::coregraphics::cg_context_release(ctx);
    assert!(buf.iter().any(|&b| b != 0));

    // CABasicAnimation 60 Hz interpolation
    let anim = msg_send1(
        (&raw const crate::objc_extra::OBJC_CLASS_CABASICANIMATION) as *mut c_void,
        sel_register_name(c"animationWithKeyPath:".as_ptr()),
        cf::create_cf_string_from_str("opacity"),
    );
    let v0 = 0.0f64;
    let v1 = 1.0f64;
    let n0 = cf::cf_number_create(core::ptr::null(), 6, (&raw const v0) as *const c_void);
    let n1 = cf::cf_number_create(core::ptr::null(), 6, (&raw const v1) as *const c_void);
    let _ = msg_send1(anim, sel_register_name(c"setFromValue:".as_ptr()), n0);
    let _ = msg_send1(anim, sel_register_name(c"setToValue:".as_ptr()), n1);
    objc_ca_anim_set_duration(anim, sel_register_name(c"setDuration:".as_ptr()), 2.0);
    let _ = msg_send2(
        sub1,
        sel_register_name(c"addAnimation:forKey:".as_ptr()),
        anim,
        cf::create_cf_string_from_str("fade"),
    );
    let start_t = CA_ANIMATIONS.lock().get(&(anim as usize)).unwrap().start_time;
    assert!(step_layer_animations(start_t + 1.0) >= 1);
    let mid_op = objc_calayer_opacity(sub1, sel_register_name(c"opacity".as_ptr()));
    assert!((mid_op - 0.5).abs() < 0.05);
    let _ = step_layer_animations(start_t + 2.5);
    let end_op = objc_calayer_opacity(sub1, sel_register_name(c"opacity".as_ptr()));
    assert!((end_op - 1.0).abs() < 0.05);

    let _ = msg_send0(sub2, c"removeFromSuperlayer");
    assert!(msg_send0(sub2, c"superlayer").is_null());
}

#[test]
fn phase3_cglayer_radial_gradient_and_ctframesetter_multiline() {
    use darwin_gui::coregraphics::*;
    use darwin_gui::coretext::*;
    let _ = crate::LibSystemResolver::new();

    // Radial gradient + CGLayer offscreen caching
    let mut pixels = vec![0u8; 64 * 64 * 4];
    let ctx = cg_bitmap_context_create(
        pixels.as_mut_ptr() as *mut c_void,
        64,
        64,
        8,
        64 * 4,
        core::ptr::null(),
        0x2006,
    );
    let comps: [f64; 8] = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 1.0];
    let locs: [f64; 2] = [0.0, 1.0];
    let grad = cg_gradient_create_with_color_components(core::ptr::null(), comps.as_ptr(), locs.as_ptr(), 2);
    cg_context_draw_radial_gradient(
        ctx,
        grad,
        CGPoint { x: 32.0, y: 32.0 },
        2.0,
        CGPoint { x: 32.0, y: 32.0 },
        28.0,
        3,
    );
    assert!(pixels.iter().any(|&b| b != 0));

    let layer = cg_layer_create_with_context(ctx, CGSize { width: 24.0, height: 24.0 }, core::ptr::null());
    assert!(!layer.is_null());
    let lctx = cg_layer_get_context(layer);
    cg_context_set_rgb_fill_color(lctx, 0.2, 0.9, 0.3, 1.0);
    cg_context_fill_rect(
        lctx,
        CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize { width: 24.0, height: 24.0 },
        },
    );
    cg_context_draw_layer_at_point(ctx, CGPoint { x: 4.0, y: 4.0 }, layer);
    cg_layer_release(layer);
    cg_context_release(ctx);

    // Multi-line CTFramesetter + CTFrameDraw
    let cf_str = cf::create_cf_string_from_str("Hello world from macrun multi-line CoreText framesetter layout");
    let fs = ct_framesetter_create_with_attr_str(cf_str);
    assert!(!fs.is_null());
    let mut fit = CFRangeCt { location: 0, length: 0 };
    let sz = ct_framesetter_suggest_frame_size(
        fs,
        CFRangeCt { location: 0, length: 0 },
        core::ptr::null(),
        CGSize { width: 120.0, height: 400.0 },
        &raw mut fit,
    );
    assert!(sz.height > 20.0);

    let path = cg_path_create_with_rect(
        CGRect {
            origin: CGPoint { x: 0.0, y: 0.0 },
            size: CGSize { width: 120.0, height: 200.0 },
        },
        core::ptr::null(),
    );
    let frame = ct_framesetter_create_frame(fs, CFRangeCt { location: 0, length: 0 }, path, core::ptr::null());
    assert!(!frame.is_null());
    let mut origins = [CGPoint { x: 0.0, y: 0.0 }; 4];
    ct_frame_get_line_origins(frame, CFRangeCt { location: 0, length: 4 }, origins.as_mut_ptr());
    assert!(origins[0].y > origins[1].y);

    let mut text_buf = vec![0u8; 160 * 200 * 4];
    let tctx = cg_bitmap_context_create(
        text_buf.as_mut_ptr() as *mut c_void,
        160,
        200,
        8,
        160 * 4,
        core::ptr::null(),
        0x2006,
    );
    cg_context_set_rgb_fill_color(tctx, 1.0, 1.0, 1.0, 1.0);
    ct_frame_draw(frame, tctx);
    cg_context_release(tctx);
    assert!(text_buf.iter().any(|&b| b != 0));
}

#[test]
fn phase4_audiounit_pull_callback_and_metal_drawable_pipeline() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    // 1. AudioUnit real-time pull callback thread
    static RENDER_TICKS: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn test_au_render_cb(
        _ref_con: *mut c_void,
        _flags: *mut u32,
        _ts: *const c_void,
        _bus: u32,
        _frames: u32,
        _abl: *mut c_void,
    ) -> i32 {
        RENDER_TICKS.fetch_add(1, Ordering::AcqRel);
        0
    }
    let dummy_desc = [0u32; 5];
    let comp = darwin_gui::audio_hw::audio_component_find_next(
        core::ptr::null_mut(),
        dummy_desc.as_ptr() as *const c_void,
    );
    assert!(!comp.is_null());
    let mut unit: *mut c_void = core::ptr::null_mut();
    assert_eq!(darwin_gui::audio_hw::audio_component_instance_new(comp, &raw mut unit), 0);
    assert!(!unit.is_null());

    #[repr(C)]
    struct Cb {
        proc: usize,
        ref_con: usize,
    }
    let cb = Cb {
        proc: test_au_render_cb as *const () as usize,
        ref_con: 0,
    };
    assert_eq!(
        darwin_gui::audio_hw::audio_unit_set_property(
            unit,
            23, // kAudioUnitProperty_SetRenderCallback
            0,
            0,
            (&raw const cb) as *const c_void,
            core::mem::size_of::<Cb>() as u32,
        ),
        0
    );
    RENDER_TICKS.store(0, Ordering::Release);
    assert_eq!(darwin_gui::audio_hw::audio_output_unit_start(unit), 0);
    std::thread::sleep(std::time::Duration::from_millis(45));
    assert_eq!(darwin_gui::audio_hw::audio_output_unit_stop(unit), 0);
    assert!(RENDER_TICKS.load(Ordering::Acquire) >= 1);
    assert_eq!(darwin_gui::audio_hw::audio_component_instance_dispose(unit), 0);

    // 2. Metal -> Vulkan CAMetalLayer + MTLCommandBuffer drawable presentation
    let dev = create_vulkan_mtl_device("Test Vulkan GPU");
    let queue = msg_send0(dev, c"newCommandQueue");
    let layer = objc_alloc((&raw const OBJC_CLASS_CALAYER) as *mut c_void);
    let _ = msg_send1(layer, sel_register_name(c"setDevice:".as_ptr()), dev);
    assert_eq!(msg_send0(layer, c"device"), dev);
    let _ = msg_send1(layer, sel_register_name(c"setPixelFormat:".as_ptr()), 80usize as *mut c_void);
    assert_eq!(msg_send0(layer, c"pixelFormat") as usize, 80);
    objc_metal_set_drawable_size(
        layer,
        sel_register_name(c"setDrawableSize:".as_ptr()),
        darwin_gui::coregraphics::CGSize { width: 64.0, height: 64.0 },
    );

    let drawable = msg_send0(layer, c"nextDrawable");
    assert!(!drawable.is_null());
    assert_eq!(msg_send0(drawable, c"layer"), layer);
    assert!(!msg_send0(drawable, c"texture").is_null());

    let cmd_buf = msg_send0(queue, c"commandBuffer");
    assert!(!cmd_buf.is_null());
    let enc = msg_send1(
        cmd_buf,
        sel_register_name(c"renderCommandEncoderWithDescriptor:".as_ptr()),
        core::ptr::null_mut(),
    );
    assert!(!enc.is_null());
    let _ = msg_send0(enc, c"endEncoding");
    let _ = msg_send1(cmd_buf, sel_register_name(c"presentDrawable:".as_ptr()), drawable);
    let _ = msg_send0(cmd_buf, c"commit");
    let _ = msg_send0(cmd_buf, c"waitUntilCompleted");
    assert_eq!(msg_send0(cmd_buf, c"status") as usize, 4);
    assert_ne!(
        CA_LAYERS.lock().get(&(layer as usize)).map(|s| s.contents_cgimage).unwrap_or(0),
        0
    );
}

#[test]
fn phase5_fsevents_inotify_kqueue_vnode_and_desktop_integration() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    // 1. inotify-backed FSEvents live directory watcher
    let tmp_dir = std::env::temp_dir().join(format!("macrun_phase5_fsev_{}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp_dir);
    static FSEV_HITS: AtomicUsize = AtomicUsize::new(0);
    extern "C" fn test_fsev_cb(
        _stream: *mut c_void,
        _info: *mut c_void,
        num_events: usize,
        _paths: *mut c_void,
        _flags: *const u32,
        _ids: *const u64,
    ) {
        FSEV_HITS.fetch_add(num_events, Ordering::AcqRel);
    }
    FSEV_HITS.store(0, Ordering::Release);
    let path_cf = cf::create_cf_string_from_str(tmp_dir.to_str().unwrap()) as *const c_void;
    let paths_arr = cf::cf_array_create(core::ptr::null(), &raw const path_cf, 1, core::ptr::null());
    let stream = cf::fsevents::fs_event_stream_create(
        core::ptr::null(),
        test_fsev_cb as *const c_void,
        core::ptr::null(),
        paths_arr,
        u64::MAX,
        0.05,
        0,
    );
    assert!(!stream.is_null());
    assert_eq!(cf::fsevents::fs_event_stream_start(stream), 1);
    std::thread::sleep(std::time::Duration::from_millis(20));
    let touched = tmp_dir.join("hello.txt");
    std::fs::write(&touched, b"changed").unwrap();
    for _ in 0..20 {
        if FSEV_HITS.load(Ordering::Acquire) > 0 {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    assert!(FSEV_HITS.load(Ordering::Acquire) >= 1);
    cf::fsevents::fs_event_stream_stop(stream);
    cf::fsevents::fs_event_stream_release(stream);

    // 2. kqueue EVFILT_VNODE live file write notification
    use std::os::fd::AsRawFd;
    let kq = crate::sys::kqueue::darwin_kqueue();
    assert!(kq >= 0);
    let f = std::fs::OpenOptions::new().read(true).write(true).open(&touched).unwrap();
    let ch = crate::sys::kqueue::DarwinKevent64 {
        ident: f.as_raw_fd() as u64,
        filter: crate::sys::kqueue::EVFILT_VNODE,
        flags: 0x0001 | 0x0004, // EV_ADD | EV_ENABLE
        fflags: 0x0002,         // NOTE_WRITE
        data: 0,
        udata: 0xBEEF,
        ext: [0; 2],
    };
    let rc = crate::sys::kqueue::darwin_kevent64(
        kq,
        &raw const ch,
        1,
        core::ptr::null_mut(),
        0,
        0,
        core::ptr::null(),
    );
    assert_eq!(rc, 0);
    std::fs::write(&touched, b"updated-vnode").unwrap();
    let mut out = crate::sys::kqueue::DarwinKevent64::default();
    let ts = darwin_abi::stat::Timespec { tv_sec: 0, tv_nsec: 200_000_000 };
    let got = crate::sys::kqueue::darwin_kevent64(
        kq,
        core::ptr::null(),
        0,
        &raw mut out,
        1,
        0,
        &raw const ts,
    );
    assert_eq!(got, 1);
    assert_eq!(out.filter, crate::sys::kqueue::EVFILT_VNODE);
    assert_ne!(out.fflags & 0x0002, 0);
    assert_eq!(out.udata, 0xBEEF);
    crate::sys::kqueue::on_fd_closed(kq);
    let _ = std::fs::remove_dir_all(&tmp_dir);

    // 3. UserNotifications + NSWorkspace
    let ws = msg_send0((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void, c"sharedWorkspace");
    let apps = msg_send0(ws, c"runningApplications");
    assert_eq!(cf::cf_array_get_count(apps), 1);
    assert!(!msg_send0(ws, c"frontmostApplication").is_null());
    let icon = msg_send1(
        ws,
        sel_register_name(c"iconForFile:".as_ptr()),
        cf::create_cf_string_from_str("/tmp/test.txt"),
    );
    assert!(!icon.is_null());

    let center = msg_send0((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void, c"currentNotificationCenter");
    assert!(!center.is_null());
    let content = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    let _ = msg_send1(
        content,
        sel_register_name(c"setBody:".as_ptr()),
        cf::create_cf_string_from_str("Cue finished"),
    );
    assert_eq!(
        cf::read_cf_string(msg_send0(content, c"body")).as_deref(),
        Some("Cue finished")
    );
    let req = msg_send3(
        (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void,
        sel_register_name(c"requestWithIdentifier:content:trigger:".as_ptr()),
        cf::create_cf_string_from_str("req-1"),
        content as usize,
        0,
    );
    assert!(!req.is_null());
    let _ = msg_send2(
        center,
        sel_register_name(c"addNotificationRequest:withCompletionHandler:".as_ptr()),
        req,
        core::ptr::null_mut(),
    );
}

#[test]
fn appkit_core_ext_color_window_table_popup_tab_responder_and_vc() {
    // NSColor components & blending
    let c1 = alloc_ns_color([1.0, 0.0, 0.0, 1.0]);
    let c2 = alloc_ns_color([0.0, 0.0, 1.0, 0.5]);
    assert!((objc_color_red_component(c1, sel_register_name(c"redComponent".as_ptr())) - 1.0).abs() < 1e-6);
    let mid = objc_color_blended_with_fraction(
        c1,
        sel_register_name(c"blendedColorWithFraction:ofColor:".as_ptr()),
        0.5,
        c2,
    );
    assert!((objc_color_red_component(mid, sel_register_name(c"redComponent".as_ptr())) - 0.5).abs() < 1e-6);
    assert!((objc_color_blue_component(mid, sel_register_name(c"blueComponent".as_ptr())) - 0.5).abs() < 1e-6);
    assert!((objc_color_alpha_component(mid, sel_register_name(c"alphaComponent".as_ptr())) - 0.75).abs() < 1e-6);

    // NSWindow child windows & min/max size
    let parent = objc_alloc((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void);
    let child = objc_alloc((&raw const OBJC_CLASS_NSWINDOW) as *mut c_void);
    let _ = msg_send2(
        parent,
        sel_register_name(c"addChildWindow:ordered:".as_ptr()),
        child,
        1usize as *mut c_void,
    );
    assert_eq!(msg_send0(child, c"parentWindow"), parent);
    assert_eq!(cf::cf_array_get_count(msg_send0(parent, c"childWindows")), 1);
    objc_window_set_min_size(
        parent,
        sel_register_name(c"setMinSize:".as_ptr()),
        darwin_gui::coregraphics::CGSize { width: 320.0, height: 240.0 },
    );
    let mins = objc_window_min_size(parent, sel_register_name(c"minSize".as_ptr()));
    assert!((mins.width - 320.0).abs() < 1e-6);

    // NSTableView addTableColumn: / tableColumnWithIdentifier: / rectOfRow: / rowAtPoint:
    let tv = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSTABLEVIEW) as *mut c_void);
    let col = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    let cid = cf::create_cf_string_from_str("nameCol");
    let _ = msg_send1(col, sel_register_name(c"setIdentifier:".as_ptr()), cid);
    let _ = msg_send1(tv, sel_register_name(c"addTableColumn:".as_ptr()), col);
    assert_eq!(msg_send1(tv, sel_register_name(c"tableColumnWithIdentifier:".as_ptr()), cid), col);
    assert_eq!(msg_send0(tv, c"outlineTableColumn"), col);
    TABLE_ROW_COUNT.lock().insert(tv as usize, 5);
    assert_eq!(
        objc_table_row_at_point(
            tv,
            sel_register_name(c"rowAtPoint:".as_ptr()),
            darwin_gui::coregraphics::CGPoint { x: 10.0, y: 50.0 }
        ),
        2
    );
    let mut row_rect = darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
        size: darwin_gui::coregraphics::CGSize { width: 0.0, height: 0.0 },
    };
    objc_msg_send_stret(
        (&raw mut row_rect) as *mut c_void,
        tv,
        sel_register_name(c"rectOfRow:".as_ptr()),
        2,
        0,
        0,
        row_rect,
    );
    assert!((row_rect.origin.y - 48.0).abs() < 1e-6);

    // NSPopUpButton insert/remove/itemTitles
    let pop = objc_alloc((&raw const OBJC_CLASS_NSPOPUPBUTTON) as *mut c_void);
    let _ = msg_send2(
        pop,
        sel_register_name(c"insertItemWithTitle:atIndex:".as_ptr()),
        cf::create_cf_string_from_str("Second"),
        core::ptr::null_mut(),
    );
    let _ = msg_send2(
        pop,
        sel_register_name(c"insertItemWithTitle:atIndex:".as_ptr()),
        cf::create_cf_string_from_str("First"),
        core::ptr::null_mut(),
    );
    assert_eq!(cf::cf_array_get_count(msg_send0(pop, c"itemTitles")), 2);
    assert_eq!(
        cf::read_cf_string(msg_send1(
            pop,
            sel_register_name(c"itemTitleAtIndex:".as_ptr()),
            core::ptr::null_mut()
        ))
        .as_deref(),
        Some("First")
    );

    // NSResponder & NSViewController & NSSplitView
    let r1 = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
    let r2 = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void);
    let _ = msg_send1(r1, sel_register_name(c"setNextResponder:".as_ptr()), r2);
    assert_eq!(msg_send0(r1, c"nextResponder"), r2);
    let vc1 = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    let vc2 = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    let _ = msg_send1(vc1, sel_register_name(c"addChildViewController:".as_ptr()), vc2);
    assert_eq!(cf::cf_array_get_count(msg_send0(vc1, c"childViewControllers")), 1);
    let _ = msg_send1(r2, sel_register_name(c"setHidden:".as_ptr()), 1usize as *mut c_void);
    assert_eq!(
        msg_send1(r1, sel_register_name(c"isSubviewCollapsed:".as_ptr()), r2) as usize,
        1
    );
}
