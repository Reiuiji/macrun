use crate::objc::*;
use super::MsgArgs;

#[allow(unused_variables)]
pub(super) fn dispatch(args: &MsgArgs, handled: &mut bool) -> *mut c_void {
    let MsgArgs {
        self_obj,
        sel,
        sname,
        a1,
        a2,
        a3,
        a4,
        xmm0,
        xmm1,
        xmm2,
        xmm3,
        stack_rect,
    } = *args;
    match sname {
        "imageNamed:" => {
            let name = cf::read_cf_string(a1).unwrap_or_default();
            let img = objc_alloc((&raw const OBJC_CLASS_NSIMAGE) as *mut c_void);
            if !img.is_null() && !name.is_empty() {
                NSIMAGE_NAMES.lock()
                    .insert(img as usize, name.clone());
                if let Some(ci) = lookup_car_image(&name) {
                    let scale = if ci.scale >= 100 {
                        (ci.scale as f64) / 100.0
                    } else {
                        (ci.scale.max(1)) as f64
                    };
                    IMAGE_SIZES.lock().insert(
                        img as usize,
                        darwin_gui::coregraphics::CGSize {
                            width: (ci.width as f64) / scale,
                            height: (ci.height as f64) / scale,
                        },
                    );
                }
            }
            img
        }
        "setPosition:ofDividerAtIndex:" => {
            let pos = if xmm0.is_finite() { xmm0 } else { 0.0 };
            let idx = a1 as isize;
            let sv = self_obj as usize;
            let is_vert = NIB_VIEW_META.lock().get(&sv)
                .is_some_and(|m| m.is_vertical);
            let sv_size = WINDOW_FRAMES.lock().get(&sv).copied()
                .map(|r| r.size);
            let max_dim = sv_size
                .map(|sz| if is_vert { sz.width } else { sz.height })
                .unwrap_or(pos.max(0.0));
            let pos = constrain_split_divider_pos(self_obj, pos, idx, max_dim);
            SPLIT_DIVIDER_POS.lock()
                .insert((sv, idx), pos);
            let visible: Vec<usize> = {
                let kids = VIEW_SUBVIEWS.lock().get(&sv).cloned()
                    .unwrap_or_default();
                let hid = VIEW_HIDDEN.lock();
                kids.into_iter()
                    .filter(|k| !hid.get(k).copied().unwrap_or(false))
                    .collect()
            };
            if let Some(sz) = sv_size {
                if idx >= 0 && (idx as usize) + 1 < visible.len() && sz.width > 1.0 && sz.height > 1.0 {
                    let i = idx as usize;
                    let c0 = visible[i];
                    let c1 = visible[i + 1];
                    let p = pos.clamp(0.0, if is_vert { sz.width } else { sz.height });
                    let mut resized = Vec::new();
                    {
                        let mut g = WINDOW_FRAMES.lock();
                        let map = &mut *g;
                        let r0 = map.get(&c0).copied().unwrap_or_default();
                        let r1 = map.get(&c1).copied().unwrap_or_default();
                        if is_vert {
                            let nr0 = darwin_gui::coregraphics::CGRect {
                                origin: darwin_gui::coregraphics::CGPoint { x: r0.origin.x, y: 0.0 },
                                size: darwin_gui::coregraphics::CGSize {
                                    width: (p - r0.origin.x).max(0.0),
                                    height: sz.height,
                                },
                            };
                            let end1 = (r1.origin.x + r1.size.width).max(sz.width);
                            let x1 = (p + 1.0).min(sz.width);
                            let nr1 = darwin_gui::coregraphics::CGRect {
                                origin: darwin_gui::coregraphics::CGPoint { x: x1, y: 0.0 },
                                size: darwin_gui::coregraphics::CGSize {
                                    width: (end1 - x1).max(0.0),
                                    height: sz.height,
                                },
                            };
                            map.insert(c0, nr0);
                            map.insert(c1, nr1);
                            resized.push((c0, r0.size, nr0.size));
                            resized.push((c1, r1.size, nr1.size));
                        } else {
                            let nr0 = darwin_gui::coregraphics::CGRect {
                                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: r0.origin.y },
                                size: darwin_gui::coregraphics::CGSize {
                                    width: sz.width,
                                    height: (p - r0.origin.y).max(0.0),
                                },
                            };
                            let y1 = (p + 1.0).min(sz.height);
                            let nr1 = darwin_gui::coregraphics::CGRect {
                                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: y1 },
                                size: darwin_gui::coregraphics::CGSize {
                                    width: sz.width,
                                    height: (sz.height - y1).max(0.0),
                                },
                            };
                            map.insert(c0, nr0);
                            map.insert(c1, nr1);
                            resized.push((c0, r0.size, nr0.size));
                            resized.push((c1, r1.size, nr1.size));
                        }
                    }
                    for (ch, osz, nsz) in resized {
                        propagate_view_resize(ch, osz, nsz);
                    }
                    notify_split_view_did_resize(self_obj);
                    post_ns_notification("NSSplitViewDidResizeSubviewsNotification", self_obj);
                }
            }
            if let Some(win) = VIEW_TO_WINDOW.lock().get(&sv).copied()
            {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "setBordered:" => {
            let b = (a1 as usize & 0xff) != 0;
            if let Some(meta) = NIB_VIEW_META.lock().get_mut(&(self_obj as usize))
            {
                meta.bordered = b;
            }
            core::ptr::null_mut()
        }
        "initWithNibName:bundle:" => {
            if let Some(nib_name) = cf::read_cf_string(a1) {
                if appkit_trace() {
                    eprintln!("[macrun-appkit] initWithNibName: {nib_name:?} (vc=0x{:x})", self_obj as usize);
                }
                VIEW_CTRL_NIBS.lock()
                    .insert(self_obj as usize, nib_name);
            }
            self_obj
        }
        "nibName" => {
            if let Some(name) = VIEW_CTRL_NIBS.lock().get(&(self_obj as usize)).cloned()
            {
                cf::create_cf_string_from_str(&name)
            } else {
                core::ptr::null_mut()
            }
        }
        "loadView" => {
            ensure_view_controller_loaded(self_obj);
            core::ptr::null_mut()
        }
        "isViewLoaded" => {
            let loaded = VIEW_CTRL_VIEWS.lock().get(&(self_obj as usize)).copied()
                .unwrap_or(0)
                != 0;
            (if loaded { 1usize } else { 0usize }) as *mut c_void
        }
        "initWithWindowNibName:" => {
            if let Some(nib_name) = cf::read_cf_string(a1) {
                if appkit_trace() {
                    eprintln!("[macrun-appkit] initWithWindowNibName: {nib_name:?} (ctrl=0x{:x})", self_obj as usize);
                }
                WINDOW_CTRL_NIBS.lock()
                    .insert(self_obj as usize, nib_name);
            }
            self_obj
        }
        "initWithWindowNibName:owner:" => {
            if let Some(nib_name) = cf::read_cf_string(a1) {
                WINDOW_CTRL_NIBS.lock()
                    .insert(self_obj as usize, nib_name);
            }
            if a2 != 0 {
                WINDOW_CTRL_OWNERS.lock()
                    .insert(self_obj as usize, a2);
            }
            self_obj
        }
        "sharedDocumentController" => {
            let existing = SHARED_DOC_CONTROLLER.load(Ordering::Acquire);
            if existing != 0 {
                return existing as *mut c_void;
            }
            let inst = msg_send0(objc_alloc(self_obj), c"init");
            if !inst.is_null() {
                let _ = SHARED_DOC_CONTROLLER.compare_exchange(
                    0,
                    inst as usize,
                    Ordering::AcqRel,
                    Ordering::Acquire,
                );
            }
            SHARED_DOC_CONTROLLER.load(Ordering::Acquire) as *mut c_void
        }
        "documents" => {
            let docs: Vec<*const c_void> = OPEN_DOCUMENTS
                .lock()
                .unwrap()
                .iter()
                .map(|&p| p as *const c_void)
                .collect();
            cf::cf_array_create(
                core::ptr::null(),
                if docs.is_empty() { core::ptr::null() } else { docs.as_ptr() },
                docs.len() as isize,
                core::ptr::null(),
            ) as *mut c_void
        }
        "currentDocument" => {
            OPEN_DOCUMENTS
                .lock()
                .unwrap()
                .first()
                .copied()
                .unwrap_or(0) as *mut c_void
        }
        "addDocument:" => {
            if !a1.is_null() {
                let mut docs = OPEN_DOCUMENTS.lock().unwrap();
                if !docs.contains(&(a1 as usize)) {
                    docs.push(a1 as usize);
                }
            }
            core::ptr::null_mut()
        }
        "removeDocument:" => {
            if !a1.is_null() {
                OPEN_DOCUMENTS.lock().unwrap().retain(|&p| p != a1 as usize);
            }
            core::ptr::null_mut()
        }
        "defaultType" => {
            let (ty, _) = default_document_type_and_class();
            let s = ty.as_deref().unwrap_or("Document");
            cf::create_cf_string_from_str(s) as *mut c_void
        }
        "documentClassForType:" => {
            let (_, cls_name) = default_document_type_and_class();
            if let Some(name) = cls_name {
                if let Ok(c) = CString::new(name) {
                    return objc_look_up_class(c.as_ptr()) as *mut c_void;
                }
            }
            core::ptr::null_mut()
        }
        "makeUntitledDocumentOfType:error:" => {
            let cls = msg_send1(self_obj, sel_register_name(c"documentClassForType:".as_ptr()), a1);
            if cls.is_null() {
                return core::ptr::null_mut();
            }
            let raw = objc_alloc(cls);
            if raw.is_null() {
                return core::ptr::null_mut();
            }
            let init_sel = sel_register_name(c"initWithType:error:".as_ptr());
            let doc = msg_send2(raw, init_sel, a1, a2 as *mut c_void);
            if doc.is_null() { raw } else { doc }
        }
        "openUntitledDocumentAndDisplay:error:" => {
            if std::env::var_os("MACRUN_TRACE_OUTLINE").is_some() {
                eprintln!("[macrun-outline] openUntitledDocumentAndDisplay self=0x{:x} display={}", self_obj as usize, !a1.is_null());
            }
            let default_ty = msg_send0(self_obj, c"defaultType");
            let doc = msg_send2(
                self_obj,
                sel_register_name(c"makeUntitledDocumentOfType:error:".as_ptr()),
                default_ty,
                a2 as *mut c_void,
            );
            if !doc.is_null() {
                msg_send1(self_obj, sel_register_name(c"addDocument:".as_ptr()), doc);
                if !a1.is_null() {
                    msg_send0(doc, c"makeWindowControllers");
                    msg_send0(doc, c"showWindows");
                }
            }
            doc
        }
        "newDocument:" => {
            msg_send2(
                self_obj,
                sel_register_name(c"openUntitledDocumentAndDisplay:error:".as_ptr()),
                1usize as *mut c_void,
                core::ptr::null_mut(),
            );
            core::ptr::null_mut()
        }
        "initWithType:error:" => {
            let sel = sel_register_name(c"init".as_ptr());
            if resolve_macho_imp(self_obj, sel) != 0 {
                msg_send0(self_obj, c"init")
            } else {
                self_obj
            }
        }
        "addWindowController:" => {
            if !a1.is_null() {
                let mut map = DOC_WINDOW_CONTROLLERS.lock();
                let list = map.entry(self_obj as usize).or_default();
                if !list.contains(&(a1 as usize)) {
                    list.push(a1 as usize);
                }
                drop(map);
                msg_send1(a1, sel_register_name(c"setDocument:".as_ptr()), self_obj);
            }
            core::ptr::null_mut()
        }
        "windowControllers" => {
            let wcs: Vec<*const c_void> = DOC_WINDOW_CONTROLLERS.lock().get(&(self_obj as usize))
                .map(|v| v.iter().map(|&p| p as *const c_void).collect())
                .unwrap_or_default();
            cf::cf_array_create(
                core::ptr::null(),
                if wcs.is_empty() { core::ptr::null() } else { wcs.as_ptr() },
                wcs.len() as isize,
                core::ptr::null(),
            ) as *mut c_void
        }
        "setDocument:" => {
            WINDOW_CTRL_DOCS.lock()
                .insert(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "document" => {
            WINDOW_CTRL_DOCS.lock().get(&(self_obj as usize)).copied()
                .unwrap_or(0) as *mut c_void
        }
        "makeWindowControllers" => {
            let sel = sel_register_name(c"windowNibName".as_ptr());
            if resolve_macho_imp(self_obj, sel) != 0 {
                let nib = msg_send0(self_obj, c"windowNibName");
                if !nib.is_null() {
                    let wc_cls = objc_look_up_class(c"NSWindowController".as_ptr()) as *mut c_void;
                    let wc_cls = if wc_cls.is_null() {
                        (&raw const OBJC_CLASS_NSOBJECT) as *mut c_void
                    } else {
                        wc_cls
                    };
                    let wc = msg_send2(
                        objc_alloc(wc_cls),
                        sel_register_name(c"initWithWindowNibName:owner:".as_ptr()),
                        nib,
                        self_obj,
                    );
                    if !wc.is_null() {
                        msg_send1(self_obj, sel_register_name(c"addWindowController:".as_ptr()), wc);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "showWindows" => {
            let wcs: Vec<usize> = DOC_WINDOW_CONTROLLERS.lock().get(&(self_obj as usize)).cloned()
                .unwrap_or_default();
            for wc in wcs {
                msg_send1(wc as *mut c_void, sel_register_name(c"showWindow:".as_ptr()), self_obj);
            }
            core::ptr::null_mut()
        }
        "performSelector:withObject:afterDelay:"
        | "performSelector:withObject:afterDelay:inModes:" => {
            if !self_obj.is_null() && !a1.is_null() {
                let delay = if xmm0.is_finite() && xmm0 > 0.0 {
                    xmm0.min(3600.0)
                } else {
                    0.0
                };
                DELAYED_PERFORMS.lock().unwrap().push(DelayedPerform {
                    target: self_obj as usize,
                    sel: a1 as usize,
                    obj: a2,
                    fire_at: std::time::Instant::now() + std::time::Duration::from_secs_f64(delay),
                });
                cf::cf_run_loop_wake_up(cf::cf_run_loop_get_main());
            }
            core::ptr::null_mut()
        }
        "cancelPreviousPerformRequestsWithTarget:selector:object:" => {
            let tgt = a1 as usize;
            let sel_ptr = a2;
            let obj_ptr = a3;
            DELAYED_PERFORMS
                .lock()
                .unwrap()
                .retain(|d| !(d.target == tgt && d.sel == sel_ptr && (obj_ptr == 0 || d.obj == obj_ptr)));
            core::ptr::null_mut()
        }
        "cancelPreviousPerformRequestsWithTarget:" => {
            let tgt = a1 as usize;
            DELAYED_PERFORMS.lock().unwrap().retain(|d| d.target != tgt);
            core::ptr::null_mut()
        }
        "setWindow:" => {
            WINDOW_CTRL_WINDOWS.lock()
                .insert(self_obj as usize, a1 as usize);
            if !a1.is_null() {
                WINDOW_TO_CTRL.lock()
                    .insert(a1 as usize, self_obj as usize);
            }
            core::ptr::null_mut()
        }
        "setWindowController:" => {
            WINDOW_TO_CTRL.lock()
                .insert(self_obj as usize, a1 as usize);
            core::ptr::null_mut()
        }
        "windowController" => WINDOW_TO_CTRL.lock().get(&(self_obj as usize)).copied()
            .unwrap_or(0) as *mut c_void,
        "loadWindow" => {
            ensure_window_controller_loaded(self_obj);
            core::ptr::null_mut()
        }
        "showWindow:" => {
            let win = ensure_window_controller_loaded(self_obj);
            if !win.is_null() {
                msg_send1(
                    win,
                    sel_register_name(c"makeKeyAndOrderFront:".as_ptr()),
                    a1,
                );
            }
            core::ptr::null_mut()
        }
        "loadNibNamed:owner:topLevelObjects:" => {
            if let Some(nib_name) = cf::read_cf_string(a1) {
                let res_dir = main_bundle_root().join("Contents/Resources");
                let owner = a2 as *mut c_void;
                let (_, top_objs) = load_main_nib_with_top_level(&res_dir, &nib_name, owner);
                if a3 != 0 && is_valid_ptr(a3) {
                    let ptrs: Vec<*const c_void> =
                        top_objs.iter().map(|&p| p as *const c_void).collect();
                    let arr = cf::cf_array_create(
                        core::ptr::null(),
                        ptrs.as_ptr(),
                        ptrs.len() as isize,
                        core::ptr::null(),
                    );
                    unsafe { *(a3 as *mut *mut c_void) = arr };
                }
                1usize as *mut c_void
            } else {
                core::ptr::null_mut()
            }
        }
        "window" => {
            if is_ns_event(self_obj) {
                unsafe { (*(self_obj as *const NsEventObj)).window }
            } else {
                let from_view = VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied();
                if let Some(w) = from_view {
                    w as *mut c_void
                } else {
                    ensure_window_controller_loaded(self_obj)
                }
            }
        }
        "type" => {
            if is_ns_event(self_obj) {
                unsafe { (*(self_obj as *const NsEventObj)).event_type as *mut c_void }
            } else {
                core::ptr::null_mut()
            }
        }
        "buttonNumber" => {
            if is_ns_event(self_obj) {
                unsafe { (*(self_obj as *const NsEventObj)).button_number as usize as *mut c_void }
            } else {
                core::ptr::null_mut()
            }
        }
        "clickCount" => {
            if is_ns_event(self_obj) {
                unsafe { (*(self_obj as *const NsEventObj)).click_count as usize as *mut c_void }
            } else {
                1usize as *mut c_void
            }
        }
        "modifierFlags" => {
            if is_ns_event(self_obj) {
                unsafe { (*(self_obj as *const NsEventObj)).modifier_flags as *mut c_void }
            } else {
                CURRENT_MODIFIER_FLAGS.load(Ordering::Relaxed) as *mut c_void
            }
        }
        "pressedMouseButtons" => {
            CURRENT_PRESSED_BUTTONS.load(Ordering::Relaxed) as *mut c_void
        }
        "keyCode" => {
            if is_ns_event(self_obj) {
                unsafe { ((*(self_obj as *const NsEventObj)).key_code as usize) as *mut c_void }
            } else {
                core::ptr::null_mut()
            }
        }
        "characters" | "charactersIgnoringModifiers" => {
            if is_ns_event(self_obj) {
                unsafe { (*(self_obj as *const NsEventObj)).chars_cf }
            } else {
                empty_cf_string()
            }
        }
        "hasPreciseScrollingDeltas" | "isARepeat" | "subtype" => core::ptr::null_mut(),
        "currentEvent" => CURRENT_EVENT.load(Ordering::Acquire) as *mut c_void,
        "pasteboardWithName:" => {
            let name = cf::read_cf_string(a1).unwrap_or_default();
            if name.to_ascii_lowercase().contains("drag") {
                (&raw const NSPASTEBOARD_DRAG_SINGLETON) as *mut c_void
            } else {
                (&raw const NSPASTEBOARD_GENERAL_SINGLETON) as *mut c_void
            }
        }
        "generalPasteboard" => (&raw const NSPASTEBOARD_GENERAL_SINGLETON) as *mut c_void,
        "clearContents" => {
            let cnt = darwin_gui::pasteboard::clipboard_clear();
            (cnt as usize) as *mut c_void
        }
        "changeCount" => {
            let cnt = darwin_gui::pasteboard::clipboard_change_count();
            (cnt as usize) as *mut c_void
        }
        "setString:forType:" => {
            let s = cf::read_cf_string(a1).unwrap_or_default();
            let ty = cf::read_cf_string(a2 as *const c_void)
                .unwrap_or_else(|| "public.utf8-plain-text".to_string());
            let ok = darwin_gui::pasteboard::clipboard_set_data(&ty, s.as_bytes());
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "stringForType:" => {
            let ty = cf::read_cf_string(a1)
                .unwrap_or_else(|| "public.utf8-plain-text".to_string());
            if let Some(bytes) = darwin_gui::pasteboard::clipboard_get_data(&ty) {
                let s = String::from_utf8_lossy(&bytes);
                cf::create_cf_string_from_str(&s)
            } else {
                core::ptr::null_mut()
            }
        }
        "setData:forType:" => {
            let ty = cf::read_cf_string(a2 as *const c_void)
                .unwrap_or_else(|| "public.data".to_string());
            let len = if a1.is_null() { 0 } else { cf::cf_data_get_length(a1).max(0) as usize };
            let ptr = if a1.is_null() { core::ptr::null() } else { cf::cf_data_get_byte_ptr(a1) };
            let bytes = if len > 0 && !ptr.is_null() {
                unsafe { core::slice::from_raw_parts(ptr, len) }
            } else {
                &[]
            };
            let ok = darwin_gui::pasteboard::clipboard_set_data(&ty, bytes);
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "dataForType:" => {
            let ty = cf::read_cf_string(a1).unwrap_or_else(|| "public.data".to_string());
            if let Some(bytes) = darwin_gui::pasteboard::clipboard_get_data(&ty) {
                cf::cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize)
            } else {
                core::ptr::null_mut()
            }
        }
        "types" => {
            let tys = darwin_gui::pasteboard::clipboard_types();
            let ptrs: Vec<*const c_void> = tys
                .iter()
                .map(|t| cf::create_cf_string_from_str(t) as *const c_void)
                .collect();
            cf::cf_array_create(
                core::ptr::null(),
                ptrs.as_ptr(),
                ptrs.len() as isize,
                core::ptr::null(),
            )
        }
        "writeObjects:" => {
            if !a1.is_null() {
                let n = cf::cf_array_get_count(a1);
                for i in 0..n {
                    let obj = cf::cf_array_get_value_at_index(a1, i);
                    if let Some(s) = cf::read_cf_string(obj) {
                        darwin_gui::pasteboard::clipboard_set_data("public.utf8-plain-text", s.as_bytes());
                    }
                }
            }
            1usize as *mut c_void
        }
        "readObjectsForClasses:options:" => {
            if let Some(bytes) = darwin_gui::pasteboard::clipboard_get_data("public.utf8-plain-text") {
                let s = String::from_utf8_lossy(&bytes);
                let cf_s = cf::create_cf_string_from_str(&s) as *const c_void;
                cf::cf_array_create(core::ptr::null(), &raw const cf_s, 1, core::ptr::null())
            } else {
                cf::cf_array_create(core::ptr::null(), core::ptr::null(), 0, core::ptr::null())
            }
        }
        "errorWithDomain:code:userInfo:" | "initWithDomain:code:userInfo:" => {
            create_ns_error(
                self_obj,
                sname == "errorWithDomain:code:userInfo:",
                a1,
                a2 as isize,
                a3 as *const c_void,
            )
        }
        "domain" => {
            let d = NS_ERRORS
                .lock()
                .get(&(self_obj as usize))
                .map(|e| e.domain.clone())
                .unwrap_or_default();
            cf::create_cf_string_from_str(&d)
        }
        "code" => {
            let c = NS_ERRORS
                .lock()
                .get(&(self_obj as usize))
                .map(|e| e.code)
                .unwrap_or(0);
            (c as usize) as *mut c_void
        }
        "localizedDescription" => {
            let s = ns_error_localized_description(self_obj as usize);
            cf::create_cf_string_from_str(&s)
        }
        "initWithContentsOfURL:ofType:error:" => {
            let ok = ns_document_read_from_url(self_obj, a1, a2 as *const c_void, a3);
            if ok {
                self_obj
            } else {
                core::ptr::null_mut()
            }
        }
        "readFromURL:ofType:error:" => {
            let ok = ns_document_read_from_url(self_obj, a1, a2 as *const c_void, a3);
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "readFromData:ofType:error:" => {
            let ok = ns_document_read_from_data(self_obj as usize, a1, a2 as *const c_void);
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "writeToURL:ofType:error:" => {
            let ok = ns_document_write_to_url(self_obj, a1, a2 as *const c_void, a3);
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "dataOfType:error:" => {
            let bytes = NS_DOCUMENTS
                .lock()
                .get(&(self_obj as usize))
                .map(|s| s.raw_data.clone())
                .unwrap_or_default();
            cf::cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize)
        }
        "fileURL" => NS_DOCUMENTS
            .lock()
            .get(&(self_obj as usize))
            .map(|s| s.file_url as *mut c_void)
            .unwrap_or(core::ptr::null_mut()),
        "setFileURL:" => {
            NS_DOCUMENTS
                .lock()
                .entry(self_obj as usize)
                .or_default()
                .file_url = a1 as usize;
            core::ptr::null_mut()
        }
        "fileType" => {
            let ft = NS_DOCUMENTS
                .lock()
                .get(&(self_obj as usize))
                .map(|s| s.file_type.clone())
                .unwrap_or_default();
            if ft.is_empty() {
                core::ptr::null_mut()
            } else {
                cf::create_cf_string_from_str(&ft)
            }
        }
        "setFileType:" => {
            if let Some(ft) = cf::read_cf_string(a1) {
                NS_DOCUMENTS
                    .lock()
                    .entry(self_obj as usize)
                    .or_default()
                    .file_type = ft;
            }
            core::ptr::null_mut()
        }
        "isDocumentEdited" => {
            let edited = NS_DOCUMENTS
                .lock()
                .get(&(self_obj as usize))
                .is_some_and(|s| s.change_count != 0);
            (if edited { 1usize } else { 0usize }) as *mut c_void
        }
        "updateChangeCount:" => {
            let mut g = NS_DOCUMENTS.lock();
            let st = g.entry(self_obj as usize).or_default();
            match a1 as usize {
                0 => st.change_count += 1, // NSChangeDone
                1 => st.change_count -= 1, // NSChangeUndone
                2 => st.change_count = 0,  // NSChangeCleared
                4 => st.change_count = 0,  // NSChangeReadOtherContents
                5 => st.change_count += 1, // NSChangeAutosaved / Redone
                _ => st.change_count += 1,
            }
            core::ptr::null_mut()
        }
        "pasteboardItems" => {
            cf::cf_array_create(core::ptr::null(), core::ptr::null(), 0, core::ptr::null())
        }
        "initWithPasteboardWriter:" => self_obj,
        "initWithSize:" => {
            if !self_obj.is_null() && xmm0.is_finite() && xmm1.is_finite() && xmm0 > 0.0 && xmm1 > 0.0 {
                IMAGE_SIZES.lock().insert(
                    self_obj as usize,
                    darwin_gui::coregraphics::CGSize {
                        width: xmm0,
                        height: xmm1,
                    },
                );
            }
            self_obj
        }
        "setDraggingFrame:contents:" | "registerForDraggedTypes:" | "unregisterDraggedTypes" => {
            core::ptr::null_mut()
        }
        "initWithCGImage:size:" => {
            if !a1.is_null() {
                NSIMAGE_CGIMAGES.lock()
                    .insert(self_obj as usize, a1 as usize);
            }
            let w = darwin_gui::coregraphics::cg_image_get_width(a1);
            let h = darwin_gui::coregraphics::cg_image_get_height(a1);
            if w > 0 && h > 0 {
                IMAGE_SIZES.lock()
                    .insert(
                        self_obj as usize,
                        darwin_gui::coregraphics::CGSize {
                            width: w as f64,
                            height: h as f64,
                        },
                    );
            }
            self_obj
        }
        "initWithCGImage:" => {
            if !a1.is_null() {
                NSIMAGE_CGIMAGES.lock().insert(self_obj as usize, a1 as usize);
                let w = darwin_gui::coregraphics::cg_image_get_width(a1);
                let h = darwin_gui::coregraphics::cg_image_get_height(a1);
                if w > 0 && h > 0 {
                    IMAGE_SIZES.lock().insert(
                        self_obj as usize,
                        darwin_gui::coregraphics::CGSize {
                            width: w as f64,
                            height: h as f64,
                        },
                    );
                }
            }
            self_obj
        }
        "initByReferencingFile:" => {
            if let Some(path) = cf::read_cf_string(a1 as *const c_void) {
                let hp = darwin_sys::vfs::translate_path_str(&path);
                if let Ok(bytes) = std::fs::read(&hp) {
                    if let Some((w, h, bgra)) = crate::host_bridges::decode_image_bytes(&bytes) {
                        let cg = darwin_gui::coregraphics::cg_image_create_from_bgra(w, h, &bgra);
                        if !cg.is_null() {
                            NSIMAGE_CGIMAGES.lock().insert(self_obj as usize, cg as usize);
                            IMAGE_SIZES.lock().insert(
                                self_obj as usize,
                                darwin_gui::coregraphics::CGSize {
                                    width: w as f64,
                                    height: h as f64,
                                },
                            );
                        }
                    }
                }
            }
            self_obj
        }
        "setSize:" => {
            let w = if xmm0.is_finite() { xmm0 } else { 0.0 };
            let h = if xmm1.is_finite() { xmm1 } else { 0.0 };
            if w > 0.0 && h > 0.0 {
                IMAGE_SIZES.lock().insert(
                    self_obj as usize,
                    darwin_gui::coregraphics::CGSize { width: w, height: h },
                );
            }
            core::ptr::null_mut()
        }
        "addRepresentation:" => {
            if !a1.is_null() {
                let cg_opt = NSIMAGE_CGIMAGES.lock().get(&(a1 as usize)).copied();
                if let Some(cg) = cg_opt {
                    NSIMAGE_CGIMAGES.lock().insert(self_obj as usize, cg);
                }
                let sz_opt = IMAGE_SIZES.lock().get(&(a1 as usize)).copied();
                if let Some(sz) = sz_opt {
                    IMAGE_SIZES.lock().entry(self_obj as usize).or_insert(sz);
                }
            }
            core::ptr::null_mut()
        }
        "initWithImage:hotSpot:" => self_obj,
        "initWithIconRef:" => {
            if a1.is_null() {
                return core::ptr::null_mut();
            }
            IMAGE_SIZES.lock()
                .insert(
                    self_obj as usize,
                    darwin_gui::coregraphics::CGSize {
                        width: 32.0,
                        height: 32.0,
                    },
                );
            self_obj
        }
        "fontName" => darwin_gui::coretext::ct_font_copy_postscript_name(self_obj),
        "familyName" => darwin_gui::coretext::ct_font_copy_family_name(self_obj),
        "displayName" => darwin_gui::coretext::ct_font_copy_full_name(self_obj),
        "fontDescriptor" => darwin_gui::coretext::ct_font_copy_font_descriptor(self_obj),
        "screenFont" | "printerFont" => self_obj,
        "isFixedPitch" => {
            usize::from(darwin_gui::coretext::nsfont_is_fixed_pitch(self_obj)) as *mut c_void
        }
        "numberOfGlyphs" => 256usize as *mut c_void,
        "sharedFontManager" => (&raw const NSFONTMANAGER_SINGLETON) as *mut c_void,
        "availableFontFamilies" | "availableFonts" => {
            darwin_gui::coretext::ct_font_manager_copy_available_families()
        }
        "availableMembersOfFontFamily:" => {
            cf::cf_array_create(core::ptr::null(), core::ptr::null(), 0, core::ptr::null())
        }
        "convertFont:toHaveTrait:"
        | "convertFont:toNotHaveTrait:"
        | "convertFont:toSize:" => a1,
        "convertWeight:ofFont:" => a2 as *mut c_void,
        "traitsOfFont:" => {
            (darwin_gui::coretext::ct_font_get_symbolic_traits(a1) as usize) as *mut c_void
        }
        "fontWithName:matrix:" => {
            ensure_nsfont_class();
            darwin_gui::coretext::ct_font_create_with_name(a1, 13.0, core::ptr::null())
        }
        "fontWithDescriptor:textTransform:" => {
            ensure_nsfont_class();
            darwin_gui::coretext::ct_font_create_with_font_descriptor(a1, 0.0, core::ptr::null())
        }
        "draggingSourceOperationMask" => ACTIVE_DRAG
            .lock()
            .unwrap()
            .as_ref()
            .map(|d| d.source_op_mask)
            .unwrap_or(0) as *mut c_void,
        "draggingPasteboard" => ACTIVE_DRAG
            .lock()
            .unwrap()
            .as_ref()
            .map(|d| d.pasteboard)
            .unwrap_or((&raw const NSPASTEBOARD_DRAG_SINGLETON) as usize)
            as *mut c_void,
        "draggingSource" => ACTIVE_DRAG
            .lock()
            .unwrap()
            .as_ref()
            .map(|d| d.source_view)
            .unwrap_or(0) as *mut c_void,
        "draggingDestinationWindow" => ACTIVE_DRAG
            .lock()
            .unwrap()
            .as_ref()
            .map(|d| d.current_dest_win)
            .unwrap_or(0) as *mut c_void,
        "draggingSequenceNumber" => ACTIVE_DRAG
            .lock()
            .unwrap()
            .as_ref()
            .map(|d| d.sequence_number)
            .unwrap_or(0) as *mut c_void,
        "beginDraggingSessionWithItems:event:source:" => {
            let src = if a3 != 0 { a3 } else { self_obj as usize };
            let start_win = VIEW_TO_WINDOW.lock().get(&src).copied()
                .unwrap_or_else(|| KEY_WINDOW.load(Ordering::Acquire));
            start_drag_session(
                src,
                (&raw const NSPASTEBOARD_DRAG_SINGLETON) as usize,
                start_win,
            )
        }
        "dragImage:at:offset:event:pasteboard:source:slideBack:" => {
            let is_view = VIEW_TO_WINDOW.with(|m| m.contains_key(&(self_obj as usize)));
            let (start_win, fallback_src) = if is_view {
                let w = VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied()
                    .unwrap_or(0);
                (w, self_obj as usize)
            } else {
                let w = self_obj as usize;
                (w, view_for_window(w).unwrap_or(0))
            };
            let src = if a4 != 0 { a4 } else { fallback_src };
            let pb = if a3 != 0 {
                a3
            } else {
                (&raw const NSPASTEBOARD_DRAG_SINGLETON) as usize
            };
            let _session = start_drag_session(src, pb, start_win);
            while ACTIVE_DRAG.lock().unwrap().is_some() && !APP_STOPPED.load(Ordering::Acquire) {
                let xcnt = pump_x11_events();
                let fired = cf::pump_main_runloop();
                flush_dirty_layers();
                if xcnt == 0 && fired == 0 {
                    std::thread::sleep(std::time::Duration::from_millis(8));
                }
            }
            if ACTIVE_DRAG.lock().unwrap().is_some() {
                finish_active_drag(None, true);
            }
            core::ptr::null_mut()
        }
        "setHidden:" => {
            let hide = (a1 as usize & 0xff) != 0;
            if is_ns_menu_item(self_obj) {
                menubar::set_item_hidden(self_obj as usize, hide);
            } else {
                VIEW_HIDDEN.lock()
                    .insert(self_obj as usize, hide);
                sync_subtree_gl_hidden(self_obj as usize);
                if let Some(win) = VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied()
                {
                    mark_window_dirty(win);
                }
            }
            core::ptr::null_mut()
        }
        "isHidden" => {
            if is_ns_menu_item(self_obj) {
                (if menubar::item_hidden(self_obj as usize) {
                    1usize
                } else {
                    0usize
                }) as *mut c_void
            } else {
                let hidden = VIEW_HIDDEN.lock().get(&(self_obj as usize)).copied()
                    .unwrap_or(false);
                (if hidden { 1usize } else { 0usize }) as *mut c_void
            }
        }
        "isHiddenOrHasHiddenAncestor" => {
            let hidden = is_view_or_ancestor_hidden(self_obj as usize);
            (if hidden { 1usize } else { 0usize }) as *mut c_void
        }
        "arrowCursor" | "IBeamCursor" | "pointingHandCursor" | "crosshairCursor"
        | "closedHandCursor" | "openHandCursor" | "resizeLeftRightCursor"
        | "resizeUpDownCursor" | "currentCursor" => {
            (&raw const NSCURSOR_SINGLETON) as *mut c_void
        }
        "contentView" => {
            let is_scroll = objc_opt_is_kind_of_class(
                self_obj as *const c_void,
                (&raw const crate::objc_extra::OBJC_CLASS_NSSCROLLVIEW) as *const c_void,
            ) != 0
                || SCROLL_CLIP_VIEWS.with(|m| m.contains_key(&(self_obj as usize)))
                || SCROLL_DOCUMENT_VIEWS.with(|m| m.contains_key(&(self_obj as usize)))
                || NIB_VIEW_META
                    .lock()
                    .get(&(self_obj as usize))
                    .is_some_and(|m| m.class_name.contains("ScrollView"));
            if is_scroll {
                return ensure_scroll_clip_view(self_obj as usize) as *mut c_void;
            }
            let mut created = false;
            let view = {
                let mut guard = WINDOW_VIEWS.lock();
                let map = &mut *guard;
                *map.entry(self_obj as usize).or_insert_with(|| {
                    created = true;
                    objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void) as usize
                })
            };
            if created && view != 0 {
                let win_frame_opt = WINDOW_FRAMES.lock().get(&(self_obj as usize)).copied();
                if let Some(wf) = win_frame_opt {
                    WINDOW_FRAMES.lock()
                        .insert(
                            view,
                            darwin_gui::coregraphics::CGRect {
                                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                                size: wf.size,
                            },
                        );
                }
                VIEW_TO_WINDOW.lock()
                    .insert(view, self_obj as usize);
            }
            view as *mut c_void
        }
        "beginSheet:completionHandler:" | "beginCriticalSheet:completionHandler:" => {
            if !a1.is_null() {
                if let (Some(swid), Some(pwid)) = (
                    win_id_for_window(a1 as usize),
                    win_id_for_window(self_obj as usize),
                ) {
                    darwin_gui::x11_backend::set_transient_for(swid, pwid);
                }
                WINDOW_VISIBLE.lock()
                    .insert(a1 as usize, true);
                if let Some(wid) = win_id_for_window(a1 as usize) {
                    darwin_gui::x11_backend::show_window(wid);
                }
                if window_can_become_key(a1 as usize) {
                    set_key_window(a1 as usize);
                }
                mark_window_dirty(a1 as usize);
            }
            core::ptr::null_mut()
        }
        "endSheet:" | "endSheet:returnCode:" => {
            if !a1.is_null() {
                WINDOW_VISIBLE.lock()
                    .insert(a1 as usize, false);
                if let Some(wid) = win_id_for_window(a1 as usize) {
                    darwin_gui::x11_backend::hide_window(wid);
                }
                if KEY_WINDOW.load(Ordering::Acquire) == a1 as usize {
                    set_key_window(self_obj as usize);
                }
            }
            core::ptr::null_mut()
        }
        "beginModalSessionForWindow:" => {
            if a1.is_null() {
                return core::ptr::null_mut();
            }
            let session_id = NEXT_MODAL_SESSION.fetch_add(1, Ordering::Relaxed);
            MODAL_SESSIONS.lock().unwrap().push((session_id, a1 as usize));
            MODAL_STOPPED.store(false, Ordering::Release);
            attach_transient_parent_if_dialog(a1 as usize);
            WINDOW_VISIBLE.lock()
                .insert(a1 as usize, true);
            if let Some(wid) = win_id_for_window(a1 as usize) {
                darwin_gui::x11_backend::show_window(wid);
            }
            set_key_window(a1 as usize);
            mark_window_dirty(a1 as usize);
            session_id as *mut c_void
        }
        "setMessageText:" | "setInformativeText:" | "addButtonWithTitle:" => {
            if is_class_named_obj(self_obj, "NSAlert") {
                let t = cf::read_cf_string(a1).unwrap_or_default();
                let mut g = NS_ALERTS.lock();
                let e = g.entry(self_obj as usize).or_default();
                if sname == "setMessageText:" {
                    e.0 = t;
                } else if sname == "setInformativeText:" {
                    e.1 = t;
                } else {
                    e.2.push(t);
                }
            }
            core::ptr::null_mut()
        }
        "messageText" | "informativeText" => {
            if is_class_named_obj(self_obj, "NSAlert") {
                let g = NS_ALERTS.lock();
                let e = g.get(&(self_obj as usize));
                let s = e.map(|e| if sname == "messageText" { e.0.clone() } else { e.1.clone() }).unwrap_or_default();
                return cf::create_cf_string_from_str(&s);
            }
            empty_cf_string()
        }
        "openPanel" | "savePanel" => {
            let is_save = sname == "savePanel";
            let cls = if is_save {
                (&raw const OBJC_CLASS_NSSAVEPANEL) as *mut c_void
            } else {
                (&raw const OBJC_CLASS_NSOPENPANEL) as *mut c_void
            };
            let obj = objc_alloc(cls);
            FILE_PANELS.lock()
                .insert(
                    obj as usize,
                    FilePanelState {
                        is_save,
                        can_choose_files: true,
                        can_choose_dirs: false,
                        allows_multiple: false,
                        title: if is_save { "Save".into() } else { "Open".into() },
                        name_field: String::new(),
                        initial_dir: String::new(),
                        filters: Vec::new(),
                        urls: Vec::new(),
                    },
                );
            obj
        }
        "setCanChooseFiles:" => {
            if ensure_file_panel_state(self_obj) {
                if let Some(st) = FILE_PANELS.lock().get_mut(&(self_obj as usize)) {
                    st.can_choose_files = (a1 as usize & 0xff) != 0;
                }
            }
            core::ptr::null_mut()
        }
        "canChooseFiles" => {
            let v = if ensure_file_panel_state(self_obj) {
                FILE_PANELS
                    .lock()
                    .get(&(self_obj as usize))
                    .map(|s| s.can_choose_files)
                    .unwrap_or(true)
            } else {
                true
            };
            (if v { 1usize } else { 0usize }) as *mut c_void
        }
        "setCanChooseDirectories:" => {
            if ensure_file_panel_state(self_obj) {
                if let Some(st) = FILE_PANELS.lock().get_mut(&(self_obj as usize)) {
                    st.can_choose_dirs = (a1 as usize & 0xff) != 0;
                }
            }
            core::ptr::null_mut()
        }
        "canChooseDirectories" => {
            let v = if ensure_file_panel_state(self_obj) {
                FILE_PANELS
                    .lock()
                    .get(&(self_obj as usize))
                    .map(|s| s.can_choose_dirs)
                    .unwrap_or(false)
            } else {
                false
            };
            (if v { 1usize } else { 0usize }) as *mut c_void
        }
        "setAllowsMultipleSelection:" => {
            if ensure_file_panel_state(self_obj) {
                if let Some(st) = FILE_PANELS.lock().get_mut(&(self_obj as usize)) {
                    st.allows_multiple = (a1 as usize & 0xff) != 0;
                }
            }
            core::ptr::null_mut()
        }
        "allowsMultipleSelection" => {
            let v = if ensure_file_panel_state(self_obj) {
                FILE_PANELS
                    .lock()
                    .get(&(self_obj as usize))
                    .map(|s| s.allows_multiple)
                    .unwrap_or(false)
            } else {
                false
            };
            (if v { 1usize } else { 0usize }) as *mut c_void
        }
        "directoryURL" => {
            let dir = if ensure_file_panel_state(self_obj) {
                FILE_PANELS
                    .lock()
                    .get(&(self_obj as usize))
                    .map(|s| s.initial_dir.clone())
                    .unwrap_or_default()
            } else {
                String::new()
            };
            if dir.is_empty() {
                core::ptr::null_mut()
            } else {
                let nsurl_cls = (&raw const OBJC_CLASS_NSURL) as *mut c_void;
                msg_send1(
                    nsurl_cls,
                    sel_register_name(c"fileURLWithPath:".as_ptr()),
                    cf::create_cf_string_from_str(&dir),
                )
            }
        }
        "setDirectoryURL:" => {
            if ensure_file_panel_state(self_obj) {
                if let Some(path) = url_to_host_path(a1) {
                    if let Some(st) = FILE_PANELS.lock().get_mut(&(self_obj as usize)) {
                        st.initial_dir = path;
                    }
                }
            }
            core::ptr::null_mut()
        }
        "setNameFieldStringValue:" => {
            if ensure_file_panel_state(self_obj) {
                if let Some(st) = FILE_PANELS.lock().get_mut(&(self_obj as usize)) {
                    st.name_field = cf::read_cf_string(a1).unwrap_or_default();
                }
            }
            core::ptr::null_mut()
        }
        "setMessage:" => {
            if ensure_file_panel_state(self_obj) {
                if let Some(msg) = cf::read_cf_string(a1) {
                    if !msg.is_empty() {
                        if let Some(st) = FILE_PANELS.lock().get_mut(&(self_obj as usize)) {
                            if st.title.is_empty() || st.title == "Open" || st.title == "Save" {
                                st.title = msg;
                            }
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "setAllowedFileTypes:" | "setAllowedContentTypes:" | "setPrompt:" => {
            core::ptr::null_mut()
        }
        "URLs" => {
            let paths = if ensure_file_panel_state(self_obj) {
                FILE_PANELS.lock().get(&(self_obj as usize)).map(|st| st.urls.clone())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let nsurl_cls = (&raw const OBJC_CLASS_NSURL) as *mut c_void;
            let sel_fu = sel_register_name(c"fileURLWithPath:".as_ptr());
            let mut url_ptrs: Vec<*const c_void> = Vec::with_capacity(paths.len());
            for path in paths {
                let s_cf = cf::create_cf_string_from_str(&path);
                let u = msg_send1(nsurl_cls, sel_fu, s_cf);
                if !u.is_null() {
                    url_ptrs.push(u as *const c_void);
                }
            }
            cf::cf_array_create(core::ptr::null(), url_ptrs.as_ptr(), url_ptrs.len() as isize, core::ptr::null())
        }
        "URL" => {
            if let Some(u) = super::foundation_ext_real::url_from_components(self_obj) {
                return u;
            }
            let first = if ensure_file_panel_state(self_obj) {
                FILE_PANELS.lock().get(&(self_obj as usize)).and_then(|st| st.urls.first().cloned())
            } else {
                None
            };
            if let Some(path) = first {
                let nsurl_cls = (&raw const OBJC_CLASS_NSURL) as *mut c_void;
                let sel_fu = sel_register_name(c"fileURLWithPath:".as_ptr());
                msg_send1(nsurl_cls, sel_fu, cf::create_cf_string_from_str(&path))
            } else {
                core::ptr::null_mut()
            }
        }
        "runModal" | "beginSheetModalForWindow:completionHandler:" | "beginWithCompletionHandler:" => {
            if is_class_named_obj(self_obj, "NSAlert") {
                let (msg, info, btns) = NS_ALERTS.lock().get(&(self_obj as usize)).cloned()
                    .unwrap_or_default();
                eprintln!("[macrun] NSAlert: {msg:?} — {info:?} buttons={btns:?}");
                const NS_ALERT_FIRST_BUTTON_RETURN: usize = 1000;
                if sname == "beginSheetModalForWindow:completionHandler:" && a2 != 0 {
                    #[repr(C)]
                    struct Blk { _isa: *const c_void, _f: i32, _r: i32, invoke: usize }
                    let b = a2 as *const Blk;
                    let inv = unsafe { (*b).invoke };
                    if inv != 0 {
                        let f: extern "C" fn(*mut c_void, isize) = unsafe { core::mem::transmute(inv) };
                        f(a2 as *mut c_void, NS_ALERT_FIRST_BUTTON_RETURN as isize);
                    }
                    return core::ptr::null_mut();
                }
                return NS_ALERT_FIRST_BUTTON_RETURN as *mut c_void;
            }
            if ensure_file_panel_state(self_obj) {
                let panel_opt = FILE_PANELS.lock().get(&(self_obj as usize)).cloned();
                if let Some(st) = panel_opt {
                    let is_async = sname == "beginSheetModalForWindow:completionHandler:"
                        || sname == "beginWithCompletionHandler:";
                    if !is_async {
                        let chosen = run_linux_file_panel(&st);
                        let resp: isize = if chosen.is_empty() { 0 } else { 1 }; // NSModalResponseCancel=0, OK=1
                        if let Some(st_mut) = FILE_PANELS.lock().get_mut(&(self_obj as usize)) {
                            st_mut.urls = chosen;
                        }
                        return (resp as usize) as *mut c_void;
                    }
                    let raw_blk = if sname == "beginSheetModalForWindow:completionHandler:" {
                        a2
                    } else {
                        a1 as usize
                    };
                    let copied_blk = if raw_blk != 0 && is_valid_ptr(raw_blk) {
                        crate::dispatch::block_copy(raw_blk as *mut c_void) as usize
                    } else {
                        0
                    };
                    let panel_ptr = self_obj as usize;
                    objc_retain(self_obj);
                    struct FilePanelCompletionCtx {
                        panel_ptr: usize,
                        blk: usize,
                        resp: isize,
                    }
                    extern "C" fn invoke_file_panel_completion(raw: *mut c_void) {
                        if raw.is_null() {
                            return;
                        }
                        let ctx = unsafe { Box::from_raw(raw as *mut FilePanelCompletionCtx) };
                        if ctx.blk != 0 && is_valid_ptr(ctx.blk) {
                            let inv = unsafe { *((ctx.blk + 16) as *const usize) };
                            if inv != 0 {
                                let f: extern "C" fn(*mut c_void, isize) =
                                    unsafe { core::mem::transmute(inv) };
                                f(ctx.blk as *mut c_void, ctx.resp);
                            }
                            crate::dispatch::block_release(ctx.blk as *mut c_void);
                        }
                        objc_release(ctx.panel_ptr as *mut c_void);
                    }
                    std::thread::spawn(move || {
                        let chosen = run_linux_file_panel(&st);
                        let resp: isize = if chosen.is_empty() { 0 } else { 1 };
                        if let Some(st_mut) = FILE_PANELS.lock().get_mut(&panel_ptr) {
                            st_mut.urls = chosen;
                        }
                        let ctx = Box::new(FilePanelCompletionCtx {
                            panel_ptr,
                            blk: copied_blk,
                            resp,
                        });
                        crate::dispatch::dispatch_async_f(
                            (&raw const crate::dispatch::DISPATCH_MAIN_Q) as *mut c_void,
                            Box::into_raw(ctx) as *mut c_void,
                            invoke_file_panel_completion,
                        );
                    });
                    return core::ptr::null_mut();
                }
            }
            core::ptr::null_mut()
        }
        "runModalSession:" => {
            let xcnt = pump_x11_events();
            let fired = cf::pump_main_runloop();
            flush_dirty_layers();
            if MODAL_STOPPED.swap(false, Ordering::AcqRel) {
                return MODAL_STOP_CODE.load(Ordering::Acquire) as usize as *mut c_void;
            }
            if xcnt == 0 && fired == 0 {
                std::thread::sleep(std::time::Duration::from_millis(16));
            }
            (-1002isize) as usize as *mut c_void // NSModalResponseContinue
        }
        "endModalSession:" => {
            let sid = a1 as usize;
            MODAL_SESSIONS.lock().unwrap().retain(|&(s, _)| s != sid);
            core::ptr::null_mut()
        }
        "stopModal" => {
            MODAL_STOP_CODE.store(-1000, Ordering::Release);
            MODAL_STOPPED.store(true, Ordering::Release);
            core::ptr::null_mut()
        }
        "stopModalWithCode:" => {
            MODAL_STOP_CODE.store(a1 as isize, Ordering::Release);
            MODAL_STOPPED.store(true, Ordering::Release);
            core::ptr::null_mut()
        }
        "modalWindow" => MODAL_SESSIONS
            .lock()
            .unwrap()
            .last()
            .map(|&(_, w)| w as *mut c_void)
            .unwrap_or(core::ptr::null_mut()),
        "isActive" | "acceptsFirstResponder" | "acceptsFirstMouse:" => 1usize as *mut c_void,
        "canBecomeKeyWindow" | "canBecomeMainWindow" => {
            let mask = window_style_mask(self_obj as usize);
            let ok = (mask & menubar::NS_WINDOW_STYLE_MASK_NONACTIVATING_PANEL) == 0
                && (mask & menubar::NS_WINDOW_STYLE_MASK_TITLED) != 0;
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }
        "isKeyWindow" => {
            let kw = KEY_WINDOW.load(Ordering::Acquire);
            let vis = WINDOW_VISIBLE.lock().get(&(self_obj as usize)).copied()
                .unwrap_or(false);
            (if kw == self_obj as usize || (kw == 0 && vis) {
                1usize
            } else {
                0usize
            }) as *mut c_void
        }
        "isMainWindow" => {
            let kw = KEY_WINDOW.load(Ordering::Acquire);
            let vis = WINDOW_VISIBLE.lock().get(&(self_obj as usize)).copied()
                .unwrap_or(false);
            let res = kw == self_obj as usize || (kw == 0 && vis);
            if std::env::var_os("MACRUN_TRACE_MENUS").is_some() {
                eprintln!(
                    "[macrun-menus] isMainWindow self={:#x} kw={:#x} vis={} -> {}",
                    self_obj as usize, kw, vis, res
                );
            }
            (if res { 1usize } else { 0usize }) as *mut c_void
        }
        "keyWindow" | "mainWindow" => KEY_WINDOW.load(Ordering::Acquire) as *mut c_void,
        "setShouldCascadeWindows:" => core::ptr::null_mut(),
        "makeKeyWindow" | "makeMainWindow" => {
            if WINDOW_IDS.with(|m| m.contains_key(&(self_obj as usize)))
            {
                set_key_window(self_obj as usize);
            }
            core::ptr::null_mut()
        }
        _ => {
            *handled = false;
            core::ptr::null_mut()
        }
    }
}

pub(super) const SELECTORS: &[&str] = &[
    "imageNamed:",
    "setPosition:ofDividerAtIndex:",
    "setBordered:",
    "initWithNibName:bundle:",
    "nibName",
    "loadView",
    "isViewLoaded",
    "initWithWindowNibName:",
    "initWithWindowNibName:owner:",
    "sharedDocumentController",
    "documents",
    "currentDocument",
    "addDocument:",
    "removeDocument:",
    "defaultType",
    "documentClassForType:",
    "makeUntitledDocumentOfType:error:",
    "openUntitledDocumentAndDisplay:error:",
    "newDocument:",
    "initWithType:error:",
    "addWindowController:",
    "windowControllers",
    "setDocument:",
    "document",
    "makeWindowControllers",
    "showWindows",
    "performSelector:withObject:afterDelay:",
    "performSelector:withObject:afterDelay:inModes:",
    "cancelPreviousPerformRequestsWithTarget:selector:object:",
    "cancelPreviousPerformRequestsWithTarget:",
    "setWindow:",
    "setWindowController:",
    "windowController",
    "loadWindow",
    "showWindow:",
    "loadNibNamed:owner:topLevelObjects:",
    "window",
    "type",
    "buttonNumber",
    "clickCount",
    "modifierFlags",
    "pressedMouseButtons",
    "keyCode",
    "characters",
    "charactersIgnoringModifiers",
    "hasPreciseScrollingDeltas",
    "isARepeat",
    "subtype",
    "currentEvent",
    "pasteboardWithName:",
    "generalPasteboard",
    "clearContents",
    "changeCount",
    "setString:forType:",
    "stringForType:",
    "setData:forType:",
    "dataForType:",
    "types",
    "writeObjects:",
    "readObjectsForClasses:options:",
    "errorWithDomain:code:userInfo:",
    "initWithDomain:code:userInfo:",
    "domain",
    "code",
    "localizedDescription",
    "initWithContentsOfURL:ofType:error:",
    "readFromURL:ofType:error:",
    "readFromData:ofType:error:",
    "writeToURL:ofType:error:",
    "dataOfType:error:",
    "fileURL",
    "setFileURL:",
    "fileType",
    "setFileType:",
    "isDocumentEdited",
    "updateChangeCount:",
    "pasteboardItems",
    "initWithPasteboardWriter:",
    "initWithSize:",
    "setDraggingFrame:contents:",
    "registerForDraggedTypes:",
    "unregisterDraggedTypes",
    "initWithCGImage:size:",
    "initWithCGImage:",
    "initByReferencingFile:",
    "setSize:",
    "addRepresentation:",
    "initWithImage:hotSpot:",
    "initWithIconRef:",
    "fontName",
    "familyName",
    "displayName",
    "fontDescriptor",
    "screenFont",
    "printerFont",
    "isFixedPitch",
    "numberOfGlyphs",
    "sharedFontManager",
    "availableFontFamilies",
    "availableFonts",
    "availableMembersOfFontFamily:",
    "convertFont:toHaveTrait:",
    "convertFont:toNotHaveTrait:",
    "convertFont:toSize:",
    "convertWeight:ofFont:",
    "traitsOfFont:",
    "fontWithName:matrix:",
    "fontWithDescriptor:textTransform:",
    "draggingSourceOperationMask",
    "draggingPasteboard",
    "draggingSource",
    "draggingDestinationWindow",
    "draggingSequenceNumber",
    "beginDraggingSessionWithItems:event:source:",
    "dragImage:at:offset:event:pasteboard:source:slideBack:",
    "setHidden:",
    "isHidden",
    "isHiddenOrHasHiddenAncestor",
    "arrowCursor",
    "IBeamCursor",
    "pointingHandCursor",
    "crosshairCursor",
    "closedHandCursor",
    "openHandCursor",
    "resizeLeftRightCursor",
    "resizeUpDownCursor",
    "currentCursor",
    "contentView",
    "beginSheet:completionHandler:",
    "beginCriticalSheet:completionHandler:",
    "endSheet:",
    "endSheet:returnCode:",
    "beginModalSessionForWindow:",
    "setMessageText:",
    "setInformativeText:",
    "addButtonWithTitle:",
    "messageText",
    "informativeText",
    "openPanel",
    "savePanel",
    "setCanChooseFiles:",
    "canChooseFiles",
    "setCanChooseDirectories:",
    "canChooseDirectories",
    "setAllowsMultipleSelection:",
    "allowsMultipleSelection",
    "directoryURL",
    "setDirectoryURL:",
    "setNameFieldStringValue:",
    "setAllowedFileTypes:",
    "setAllowedContentTypes:",
    "setPrompt:",
    "setMessage:",
    "URLs",
    "URL",
    "runModal",
    "beginSheetModalForWindow:completionHandler:",
    "beginWithCompletionHandler:",
    "runModalSession:",
    "endModalSession:",
    "stopModal",
    "stopModalWithCode:",
    "modalWindow",
    "isActive",
    "acceptsFirstResponder",
    "acceptsFirstMouse:",
    "canBecomeKeyWindow",
    "canBecomeMainWindow",
    "isKeyWindow",
    "isMainWindow",
    "keyWindow",
    "mainWindow",
    "makeKeyWindow",
    "makeMainWindow",
    "setShouldCascadeWindows:",
];
