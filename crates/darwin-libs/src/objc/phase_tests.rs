use super::*;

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
