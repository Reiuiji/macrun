use crate::objc::*;

pub(in crate::objc) fn send_drag_dest_op(view: usize, sel_cstr: &CStr, drag_info: usize) -> usize {
    if view == 0 || drag_info == 0 {
        return 0;
    }
    let sel = sel_register_name(sel_cstr.as_ptr());
    let imp = resolve_macho_imp(view as *mut c_void, sel);
    if imp == 0 {
        return 0;
    }
    let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> usize =
        unsafe { core::mem::transmute(imp) };
    f(view as *mut c_void, sel, drag_info as *mut c_void)
}

pub(in crate::objc) fn send_drag_ended(
    source_view: usize,
    session_obj: usize,
    screen_pt: darwin_gui::coregraphics::CGPoint,
    final_op: usize,
) {
    if source_view == 0 || session_obj == 0 {
        return;
    }
    let sel = sel_register_name(c"draggingSession:endedAtPoint:operation:".as_ptr());
    let imp = resolve_macho_imp(source_view as *mut c_void, sel);
    if imp == 0 {
        return;
    }
    let f: extern "C" fn(
        *mut c_void,
        *const c_char,
        *mut c_void,
        darwin_gui::coregraphics::CGPoint,
        usize,
    ) = unsafe { core::mem::transmute(imp) };
    f(
        source_view as *mut c_void,
        sel,
        session_obj as *mut c_void,
        screen_pt,
        final_op,
    );
}

pub(in crate::objc) fn start_drag_session(source_view: usize, pasteboard: usize, start_win: usize) -> *mut c_void {
    let session_obj = objc_alloc((&raw const OBJC_CLASS_NSDRAGGINGSESSION) as *mut c_void);
    let pb = if pasteboard != 0 {
        pasteboard
    } else {
        (&raw const NSPASTEBOARD_DRAG_SINGLETON) as usize
    };
    let mask_sel =
        sel_register_name(c"draggingSession:sourceOperationMaskForDraggingContext:".as_ptr());
    let mask_imp = if source_view != 0 {
        resolve_macho_imp(source_view as *mut c_void, mask_sel)
    } else {
        0
    };
    let source_op_mask = if mask_imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, usize) -> usize =
            unsafe { core::mem::transmute(mask_imp) };
        f(source_view as *mut c_void, mask_sel, session_obj, 1)
    } else {
        0xffff_ffffusize
    };

    let cur_ev = CURRENT_EVENT.load(Ordering::Acquire);
    let start_loc = if is_ns_event(cur_ev as *mut c_void) {
        unsafe { (*(cur_ev as *const NsEventObj)).location_in_window }
    } else {
        darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 }
    };
    let start_screen = *LAST_SCREEN_MOUSE.lock().unwrap();
    let seq = NEXT_DRAG_SEQ.fetch_add(1, Ordering::Relaxed);

    *ACTIVE_DRAG.lock().unwrap() = Some(ActiveDragState {
        source_view,
        session_obj: session_obj as usize,
        pasteboard: pb,
        source_op_mask,
        current_dest_view: 0,
        current_dest_win: start_win,
        last_op: 0,
        location_in_window: start_loc,
        last_screen_pt: start_screen,
        sequence_number: seq,
    });
    if {
        static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
    } {
        eprintln!(
            "[macrun-gui] drag start(source=0x{source_view:x}, op_mask=0x{source_op_mask:x}, session=0x{:x})",
            session_obj as usize
        );
    }
    session_obj
}

pub(in crate::objc) fn handle_drag_mouse_move(nswin: usize, x: i32, y: i32, mods: usize) {
    let frame = window_frame_or_default(nswin);
    let cocoa_y = (frame.size.height - y as f64).max(0.0);
    let loc = darwin_gui::coregraphics::CGPoint {
        x: x as f64,
        y: cocoa_y,
    };
    let screen_pt = darwin_gui::coregraphics::CGPoint {
        x: frame.origin.x + x as f64,
        y: frame.origin.y + cocoa_y,
    };
    *LAST_SCREEN_MOUSE.lock().unwrap() = screen_pt;
    CURRENT_MODIFIER_FLAGS.store(mods, Ordering::Relaxed);
    let ev_ptr = alloc_ns_event(NsEventObj {
        isa: &raw const OBJC_CLASS_NSEVENT,
        event_type: 6,
        window: nswin as *mut c_void,
        location_in_window: loc,
        button_number: 0,
        click_count: 1,
        modifier_flags: mods,
        key_code: 0,
        chars_cf: empty_cf_string(),
        delta_y: 0.0,
        timestamp: event_timestamp_secs(),
    });
    CURRENT_EVENT.store(ev_ptr as usize, Ordering::Release);

    let dest_view = view_for_window(nswin).unwrap_or(0);
    let (session_obj, old_dest_view) = {
        let mut g = ACTIVE_DRAG.lock().unwrap();
        let Some(ref mut st) = *g else {
            return;
        };
        st.location_in_window = loc;
        st.last_screen_pt = screen_pt;
        st.current_dest_win = nswin;
        (st.session_obj, st.current_dest_view)
    };

    if dest_view != old_dest_view {
        if old_dest_view != 0 {
            send_drag_dest_op(old_dest_view, c"draggingExited:", session_obj);
        }
        let op = if dest_view != 0 {
            send_drag_dest_op(dest_view, c"draggingEntered:", session_obj)
        } else {
            0
        };
        if let Some(ref mut st) = *ACTIVE_DRAG.lock().unwrap() {
            st.current_dest_view = dest_view;
            st.last_op = op;
        }
    } else if dest_view != 0 {
        let op = send_drag_dest_op(dest_view, c"draggingUpdated:", session_obj);
        if let Some(ref mut st) = *ACTIVE_DRAG.lock().unwrap() {
            st.last_op = op;
        }
    }
    mark_window_dirty(nswin);
}

pub(in crate::objc) fn finish_active_drag(nswin_opt: Option<(usize, i32, i32, usize)>, cancelled: bool) {
    if !cancelled {
        if let Some((nswin, x, y, mods)) = nswin_opt {
            let frame = window_frame_or_default(nswin);
            let cocoa_y = (frame.size.height - y as f64).max(0.0);
            let loc = darwin_gui::coregraphics::CGPoint {
                x: x as f64,
                y: cocoa_y,
            };
            let screen_pt = darwin_gui::coregraphics::CGPoint {
                x: frame.origin.x + x as f64,
                y: frame.origin.y + cocoa_y,
            };
            *LAST_SCREEN_MOUSE.lock().unwrap() = screen_pt;
            CURRENT_MODIFIER_FLAGS.store(mods, Ordering::Relaxed);
            let ev_ptr = alloc_ns_event(NsEventObj {
                isa: &raw const OBJC_CLASS_NSEVENT,
                event_type: 2,
                window: nswin as *mut c_void,
                location_in_window: loc,
                button_number: 0,
                click_count: 1,
                modifier_flags: mods,
                key_code: 0,
                chars_cf: empty_cf_string(),
                delta_y: 0.0,
                timestamp: event_timestamp_secs(),
            });
            CURRENT_EVENT.store(ev_ptr as usize, Ordering::Release);
            if let Some(ref mut st) = *ACTIVE_DRAG.lock().unwrap() {
                st.location_in_window = loc;
                st.last_screen_pt = screen_pt;
                st.current_dest_win = nswin;
            }
        }
    }

    let snap = ACTIVE_DRAG.lock().unwrap().clone();
    let Some(st) = snap else {
        return;
    };
    let dest_win = nswin_opt.map(|(w, _, _, _)| w).unwrap_or(st.current_dest_win);
    let dest_view = if !cancelled && dest_win != 0 {
        view_for_window(dest_win).unwrap_or(st.current_dest_view)
    } else {
        st.current_dest_view
    };

    let final_op = if !cancelled && dest_view != 0 {
        let op = if dest_view != st.current_dest_view {
            if st.current_dest_view != 0 {
                send_drag_dest_op(st.current_dest_view, c"draggingExited:", st.session_obj);
            }
            send_drag_dest_op(dest_view, c"draggingEntered:", st.session_obj)
        } else {
            send_drag_dest_op(dest_view, c"draggingUpdated:", st.session_obj)
        };
        if let Some(ref mut cur) = *ACTIVE_DRAG.lock().unwrap() {
            cur.current_dest_view = dest_view;
            cur.last_op = op;
        }
        if op != 0 {
            let ok = send_drag_dest_op(dest_view, c"performDragOperation:", st.session_obj);
            if (ok & 0xff) != 0 { op } else { 0 }
        } else {
            0
        }
    } else {
        if st.current_dest_view != 0 {
            send_drag_dest_op(st.current_dest_view, c"draggingExited:", st.session_obj);
        }
        0
    };

    let end_pt = ACTIVE_DRAG
        .lock()
        .unwrap()
        .as_ref()
        .map(|cur| cur.last_screen_pt)
        .unwrap_or(st.last_screen_pt);
    // Clear ACTIVE_DRAG before notifying the drag source so endedAtPoint: can exit any modal loop cleanly.
    *ACTIVE_DRAG.lock().unwrap() = None;

    if {
        static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
    } {
        eprintln!(
            "[macrun-gui] drag finish(cancelled={cancelled}, dest=0x{dest_view:x}, final_op=0x{final_op:x})"
        );
    }
    send_drag_ended(st.source_view, st.session_obj, end_pt, final_op);
    if dest_win != 0 {
        mark_window_dirty(dest_win);
    }
    let kw = KEY_WINDOW.load(Ordering::Acquire);
    if kw != 0 && kw != dest_win {
        mark_window_dirty(kw);
    }
}

pub(in crate::objc) fn dispatch_external_file_drop(
    nswin: usize,
    x: i32,
    y: i32,
    paths: Vec<String>,
) {
    if paths.is_empty() || nswin == 0 {
        return;
    }
    let frame = window_frame_or_default(nswin);
    let cocoa_y = (frame.size.height - y as f64).max(0.0);
    let loc = darwin_gui::coregraphics::CGPoint {
        x: x as f64,
        y: cocoa_y,
    };
    let screen_pt = darwin_gui::coregraphics::CGPoint {
        x: frame.origin.x + x as f64,
        y: frame.origin.y + cocoa_y,
    };
    *LAST_SCREEN_MOUSE.lock().unwrap() = screen_pt;

    let session_obj = objc_alloc((&raw const OBJC_CLASS_NSDRAGGINGSESSION) as *mut c_void);
    let seq = NEXT_DRAG_SEQ.fetch_add(1, Ordering::Relaxed);
    *DRAG_DROP_FILES.lock().unwrap() = paths;

    let root_view = view_for_window(nswin).unwrap_or(0);
    let mut target_view = root_view;
    let perform_sel = sel_register_name(c"performDragOperation:".as_ptr());
    let mut cur = root_view;
    for _ in 0..24 {
        if cur == 0 || !is_valid_ptr(cur) {
            break;
        }
        if resolve_macho_imp(cur as *mut c_void, perform_sel) != 0 {
            target_view = cur;
            break;
        }
        cur = VIEW_TO_SUPER.lock().get(&cur).copied().unwrap_or(0);
    }

    *ACTIVE_DRAG.lock().unwrap() = Some(ActiveDragState {
        source_view: 0,
        session_obj: session_obj as usize,
        pasteboard: (&raw const NSPASTEBOARD_DRAG_SINGLETON) as usize,
        source_op_mask: 1, // NSDragOperationCopy
        current_dest_view: target_view,
        current_dest_win: nswin,
        last_op: 0,
        location_in_window: loc,
        last_screen_pt: screen_pt,
        sequence_number: seq,
    });

    let mut entered_op = 0usize;
    let mut performed = false;
    if target_view != 0 {
        let op = send_drag_dest_op(target_view, c"draggingEntered:", session_obj as usize);
        entered_op = op;
        if let Some(ref mut st) = *ACTIVE_DRAG.lock().unwrap() {
            st.last_op = op;
        }
        if op != 0 {
            let prep_sel = sel_register_name(c"prepareForDragOperation:".as_ptr());
            let should_perform = if resolve_macho_imp(target_view as *mut c_void, prep_sel) != 0 {
                (send_drag_dest_op(target_view, c"prepareForDragOperation:", session_obj as usize)
                    & 0xff)
                    != 0
            } else {
                true
            };
            if should_perform {
                let ok =
                    send_drag_dest_op(target_view, c"performDragOperation:", session_obj as usize);
                if (ok & 0xff) != 0 {
                    performed = true;
                    let conclude_sel = sel_register_name(c"concludeDragOperation:".as_ptr());
                    if resolve_macho_imp(target_view as *mut c_void, conclude_sel) != 0 {
                        let _ = send_drag_dest_op(
                            target_view,
                            c"concludeDragOperation:",
                            session_obj as usize,
                        );
                    }
                }
            }
        }
    }

    if {
        static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
    } {
        eprintln!(
            "[macrun-gui] external file drop(win=0x{nswin:x}, view=0x{target_view:x}, pos=({x},{y}), cocoa_y={cocoa_y:.1}, entered_op=0x{entered_op:x}, performed={performed})"
        );
    }

    *ACTIVE_DRAG.lock().unwrap() = None;
    DRAG_DROP_FILES.lock().unwrap().clear();
    mark_window_dirty(nswin);
}
