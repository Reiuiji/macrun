use crate::objc::*;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(in crate::objc) enum InspectorField {
    Number,
    Duration,
    PreWait,
    PostWait,
    Name,
    Notes,
}

/// Active Cue Inspector field being edited: `(nswin, live_tv, cue_ptr, field, buffer)`.
pub(in crate::objc) static INSPECTOR_ACTIVE_TAB: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
pub(in crate::objc) static INSPECTOR_ACTIVE_FIELD: Mutex<Option<(usize, usize, usize, InspectorField, String)>> =
    Mutex::new(None);

pub(in crate::objc) fn parse_cue_time_secs(s: &str) -> Option<f64> {
    let t = s.trim();
    if t.is_empty() {
        return Some(0.0);
    }
    if let Some((m, rest)) = t.split_once(':') {
        let mins: f64 = m.trim().parse().ok()?;
        let secs: f64 = rest.trim().parse().ok()?;
        Some(mins * 60.0 + secs)
    } else {
        t.parse::<f64>().ok()
    }
}

pub(in crate::objc) fn commit_inspector_field_to_cue(live_tv: usize, cue_ptr: usize, field: InspectorField, val: &str) {
    if cue_ptr == 0 || !is_valid_ptr(cue_ptr) {
        return;
    }
    match field {
        InspectorField::Name | InspectorField::Number | InspectorField::Notes => {
            let sel_cstr = match field {
                InspectorField::Name => c"setName:",
                InspectorField::Number => c"setNumber:",
                _ => c"setNotes:",
            };
            let sel = sel_register_name(sel_cstr.as_ptr());
            let imp = resolve_macho_imp(cue_ptr as *mut c_void, sel);
            if imp != 0 {
                let ns = cf::create_cf_string_from_str(val);
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                    unsafe { core::mem::transmute(imp) };
                f(cue_ptr as *mut c_void, sel, ns);
            }
        }
        InspectorField::Duration | InspectorField::PreWait | InspectorField::PostWait => {
            if let Some(secs) = parse_cue_time_secs(val) {
                let sel_cstr = match field {
                    InspectorField::Duration => c"setDuration:",
                    InspectorField::PreWait => c"setPreWait:",
                    _ => c"setPostWait:",
                };
                let sel = sel_register_name(sel_cstr.as_ptr());
                let imp = resolve_macho_imp(cue_ptr as *mut c_void, sel);
                if imp != 0 {
                    let f: extern "C" fn(*mut c_void, *const c_char, f64) =
                        unsafe { core::mem::transmute(imp) };
                    f(cue_ptr as *mut c_void, sel, secs.max(0.0));
                }
            }
        }
    }
    if live_tv != 0 {
        let _ = reload_outline_view_rows(live_tv);
    }
}

pub(in crate::objc) fn attach_file_target_to_cue(live_tv: usize, cue_ptr: usize, q_type: &str) {
    if cue_ptr == 0 || !is_valid_ptr(cue_ptr) {
        return;
    }
    let home = std::env::var("HOME").unwrap_or_default();
    let (initial_dir, filters) = match q_type {
        "Audio" => (
            format!("{home}/Music"),
            vec![
                (
                    "Audio Files".to_string(),
                    "*.wav *.aif *.aiff *.mp3 *.flac *.m4a *.aac *.ogg *.opus *.caf".to_string(),
                ),
                ("All Files".to_string(), "*".to_string()),
            ],
        ),
        "Video" => (
            format!("{home}/Videos"),
            vec![
                (
                    "Video & Image Files".to_string(),
                    "*.mp4 *.mov *.webm *.mkv *.m4v *.avi *.png *.jpg *.jpeg *.webp *.tif *.tiff".to_string(),
                ),
                ("All Files".to_string(), "*".to_string()),
            ],
        ),
        "MIDI File" => (
            home.clone(),
            vec![
                ("MIDI Files".to_string(), "*.mid *.midi *.smf".to_string()),
                ("All Files".to_string(), "*".to_string()),
            ],
        ),
        _ => (home.clone(), vec![("All Files".to_string(), "*".to_string())]),
    };
    let st = FilePanelState {
        is_save: false,
        title: format!("Choose {} Target File", if q_type.is_empty() { "Cue" } else { q_type }),
        name_field: String::new(),
        initial_dir,
        filters,
        can_choose_files: true,
        can_choose_dirs: false,
        allows_multiple: false,
        urls: Vec::new(),
    };
    let trace = std::env::var("MACRUN_TRACE_GUI").is_ok();
    let chosen = run_linux_file_panel(&st);
    let Some(raw_path) = chosen.into_iter().next() else {
        return;
    };
    let path = crate::video_player::normalize_host_media_path(&raw_path);
    if path.is_empty() {
        return;
    }
    if trace {
        eprintln!("[macrun-gui] attach_file_target: chosen={path:?} cue=0x{cue_ptr:x}");
    }
    let nsurl_cls = (&raw const OBJC_CLASS_NSURL) as *mut c_void;
    let url = msg_send1(
        nsurl_cls,
        sel_register_name(c"fileURLWithPath:".as_ptr()),
        cf::create_cf_string_from_str(&path),
    );
    if url.is_null() {
        return;
    }
    // Create F53Alias via +[F53Alias aliasWithURL:] and attach via -[Cue setFileTarget:]
    let alias_cls = objc_look_up_class(c"F53Alias".as_ptr()) as *mut c_void;
    let alias_obj = if !alias_cls.is_null() {
        let awu_sel = sel_register_name(c"aliasWithURL:".as_ptr());
        let awu_imp = resolve_macho_imp(alias_cls, awu_sel);
        if awu_imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
                unsafe { core::mem::transmute(awu_imp) };
            f(alias_cls, awu_sel, url)
        } else {
            core::ptr::null_mut()
        }
    } else {
        core::ptr::null_mut()
    };
    if trace {
        eprintln!("[macrun-gui] attach_file_target: alias=0x{:x} url=0x{:x}", alias_obj as usize, url as usize);
    }
    let target_arg = if !alias_obj.is_null() { alias_obj } else { url };
    let sft_sel = sel_register_name(c"setFileTarget:".as_ptr());
    let sft_imp = resolve_macho_imp(cue_ptr as *mut c_void, sft_sel);
    if sft_imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
            unsafe { core::mem::transmute(sft_imp) };
        f(cue_ptr as *mut c_void, sft_sel, target_arg);
    }
    CUE_TARGET_PATHS.lock()
        .insert(cue_ptr, path.clone());
    if trace {
        eprintln!("[macrun-gui] attached file target {path:?} -> cue=0x{cue_ptr:x} (alias=0x{:x})", alias_obj as usize);
    }
    if live_tv != 0 {
        let _ = reload_outline_view_rows(live_tv);
    }
}

pub(in crate::objc) fn active_selected_cue_ptr(live_tv: usize) -> usize {
    let rows = OUTLINE_ROW_ITEMS.lock().get(&live_tv).cloned()
        .unwrap_or_default();
    if rows.is_empty() {
        return 0;
    }
    let sr = TABLE_SELECTED_ROW.lock().get(&live_tv).copied()
        .unwrap_or((rows.len() - 1) as isize);
    rows.get(sr.max(0) as usize).or_else(|| rows.last()).copied().unwrap_or(0)
}

/// Render QLab's Basics Cue Inspector panel inside `InspectorContainerView` when a cue is selected.
pub(in crate::objc) fn draw_qlab_cue_inspector(
    pixels: &mut [u8],
    w: usize,
    h: usize,
    irx: i32,
    iry: i32,
    irw: i32,
    irh: i32,
    cue: &OutlineRowDisplay,
) {
    if irw < 260 || irh < 90 {
        return;
    }
    let active_tab = INSPECTOR_ACTIVE_TAB.load(Ordering::Relaxed).min(3);
    // Tab bar (Basics | Triggers | Mode | Timeline) with centered labels
    let tab_h = 26;
    fill_rect_bgra(pixels, w, h, irx, iry, irw, tab_h, [0x26, 0x24, 0x24, 0xFF]);
    fill_rect_bgra(pixels, w, h, irx, iry + tab_h, irw, 1, [0x44, 0x40, 0x40, 0xFF]);
    let tabs = ["Basics", "Triggers", "Mode", "Timeline"];
    let mut tx = irx + 6;
    for (idx, tab) in tabs.iter().enumerate() {
        let tw = 66;
        if idx == active_tab {
            fill_rect_bgra(pixels, w, h, tx, iry + 2, tw, tab_h - 2, [0x36, 0x33, 0x33, 0xFF]);
            stroke_rect_bgra(pixels, w, h, tx, iry + 2, tw, tab_h - 1, [0x4E, 0x4A, 0x4A, 0xFF]);
        }
        let tcol = if idx == active_tab { [0xF2, 0xF2, 0xF5, 0xFF] } else { [0xA4, 0xA0, 0xA0, 0xFF] };
        let lw = darwin_gui::coretext::measure_text_px(12.0, tab);
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, tx + (tw - lw) / 2, iry + 17, 12.0, tcol, tab);
        tx += tw + 4;
    }

    let body_y = iry + tab_h + 10;
    if body_y + 24 >= iry + irh {
        return;
    }
    let lbl_col = [0xAE, 0xAA, 0xAA, 0xFF];
    let val_col = [0xEC, 0xEC, 0xF0, 0xFF];
    let box_fill = [0x1D, 0x1B, 0x1B, 0xFF];
    let box_bdr = [0x4C, 0x48, 0x48, 0xFF];
    let active_edit = INSPECTOR_ACTIVE_FIELD.lock().unwrap().clone();
    let focus_bdr = [0xFF, 0x84, 0x0A, 0xFF]; // macOS #0A84FF in BGRA
    let box_h = 22;

    if active_tab == 1 {
        // Triggers tab
        let items = [
            ("Hotkey Trigger:", "None"),
            ("MIDI Trigger:", "Disabled"),
            ("Wall Clock Trigger:", "Disabled"),
            ("Second Trigger:", "Does nothing"),
        ];
        for (i, (k, v)) in items.iter().enumerate() {
            let fy = body_y + (i as i32) * 28;
            if fy + 22 > iry + irh - 4 { break; }
            let lw = darwin_gui::coretext::measure_text_px(11.5, k);
            darwin_gui::coretext::draw_text_bgra(pixels, w, h, (irx + 150 - lw).max(irx + 8), fy + 15, 11.5, lbl_col, k);
            fill_rect_bgra(pixels, w, h, irx + 158, fy, 180, box_h, box_fill);
            stroke_rect_bgra(pixels, w, h, irx + 158, fy, 180, box_h, box_bdr);
            darwin_gui::coretext::draw_text_bgra(pixels, w, h, irx + 166, fy + 15, 11.5, val_col, v);
        }
        return;
    } else if active_tab == 2 {
        // Mode tab
        let qt = if cue.q_type.is_empty() { "Cue" } else { cue.q_type.as_str() };
        let hdr = format!("{qt} Mode — Cue {}", cue.number);
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, irx + 16, body_y + 15, 12.5, val_col, &hdr);
        let opts = if cue.is_group {
            ["List (playlist)", "Timeline — Start all children simultaneously", "Start first child and enter into group", "Start random child"]
        } else {
            ["Standard playback", "Loop infinitely", "Fade and stop others", "Hold at end"]
        };
        for (i, opt) in opts.iter().enumerate() {
            let fy = body_y + 28 + (i as i32) * 24;
            if fy + 18 > iry + irh - 4 { break; }
            fill_rect_bgra(pixels, w, h, irx + 18, fy + 3, 12, 12, if i == 0 { [0xFF, 0x84, 0x0A, 0xFF] } else { box_fill });
            stroke_rect_bgra(pixels, w, h, irx + 18, fy + 3, 12, 12, box_bdr);
            darwin_gui::coretext::draw_text_bgra(pixels, w, h, irx + 38, fy + 14, 11.5, val_col, opt);
        }
        return;
    } else if active_tab == 3 {
        // Timeline tab
        let hdr = format!("Timeline — Cue {} ({})", cue.number, if cue.name.is_empty() { "Untitled" } else { cue.name.as_str() });
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, irx + 16, body_y + 15, 12.0, val_col, &hdr);
        let bar_y = body_y + 30;
        let bar_w = (irw - 32).max(120);
        fill_rect_bgra(pixels, w, h, irx + 16, bar_y, bar_w, 34, box_fill);
        stroke_rect_bgra(pixels, w, h, irx + 16, bar_y, bar_w, 34, box_bdr);
        let seg_w = (bar_w / 3).max(40);
        fill_rect_bgra(pixels, w, h, irx + 18, bar_y + 4, seg_w - 4, 26, [0x60, 0x42, 0x26, 0xFF]);
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, irx + 24, bar_y + 21, 11.0, val_col, &format!("Pre {}", cue.pre_wait));
        fill_rect_bgra(pixels, w, h, irx + 18 + seg_w, bar_y + 4, seg_w - 4, 26, [0x38, 0x7A, 0x38, 0xFF]);
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, irx + 24 + seg_w, bar_y + 21, 11.0, val_col, &format!("Action {}", cue.duration));
        fill_rect_bgra(pixels, w, h, irx + 18 + seg_w * 2, bar_y + 4, (bar_w - seg_w * 2 - 4).max(30), 26, [0x70, 0x36, 0x6A, 0xFF]);
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, irx + 24 + seg_w * 2, bar_y + 21, 11.0, val_col, &format!("Post {}", cue.post_wait));
        return;
    }

    // Tab 0: Basics
    let bx = irx + 78;
    let bw = 120;
    let continue_lbl = match cue.continue_mode {
        1 => "Auto-continue  v",
        2 => "Auto-follow    v",
        _ => "Do not continue v",
    };
    let left_fields: [(&str, Option<InspectorField>, &str); 5] = [
        ("Number:", Some(InspectorField::Number), cue.number.as_str()),
        ("Duration:", Some(InspectorField::Duration), cue.duration.as_str()),
        ("Pre-Wait:", Some(InspectorField::PreWait), cue.pre_wait.as_str()),
        ("Post-Wait:", Some(InspectorField::PostWait), cue.post_wait.as_str()),
        ("Continue:", None, continue_lbl),
    ];
    for (i, (label, fld, val)) in left_fields.iter().enumerate() {
        let fy = body_y + (i as i32) * 26;
        if fy + box_h > iry + irh - 4 {
            break;
        }
        let is_foc = fld.is_some() && active_edit.as_ref().is_some_and(|(_, _, _, f, _)| Some(*f) == *fld);
        let disp = if is_foc {
            active_edit.as_ref().map(|(_, _, _, _, b)| b.as_str()).unwrap_or(*val)
        } else {
            *val
        };
        let lw = darwin_gui::coretext::measure_text_px(11.5, label);
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, (bx - 8 - lw).max(irx + 4), fy + 15, 11.5, lbl_col, label);
        let bg = if fld.is_none() { [0x34, 0x31, 0x31, 0xFF] } else { box_fill };
        fill_rect_bgra(pixels, w, h, bx, fy, bw, box_h, bg);
        stroke_rect_bgra(pixels, w, h, bx, fy, bw, box_h, if is_foc { focus_bdr } else { box_bdr });
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, bx + 8, fy + 15, 11.5, val_col, disp);
        if is_foc {
            let tw = darwin_gui::coretext::measure_text_px(11.5, disp);
            let cx = (bx + 8 + tw).min(bx + bw - 4);
            fill_rect_bgra(pixels, w, h, cx, fy + 4, 1, box_h - 8, [0xF4, 0xF4, 0xF8, 0xFF]);
        }
    }

    // Middle column: Name, Target, Notes
    let mx = irx + 216;
    let mw = (irw - 398).max(160);
    let mbox_x = mx + 46;
    let mbox_w = mw - 46;
    if mx + mw < irx + irw - 40 {
        let name_foc = active_edit.as_ref().is_some_and(|(_, _, _, f, _)| *f == InspectorField::Name);
        let nlw = darwin_gui::coretext::measure_text_px(11.5, "Name:");
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, (mbox_x - 8 - nlw).max(mx), body_y + 15, 11.5, lbl_col, "Name:");
        fill_rect_bgra(pixels, w, h, mbox_x, body_y, mbox_w, box_h, box_fill);
        stroke_rect_bgra(pixels, w, h, mbox_x, body_y, mbox_w, box_h, if name_foc { focus_bdr } else { box_bdr });
        let nm = if name_foc {
            active_edit.as_ref().map(|(_, _, _, _, b)| b.as_str()).unwrap_or("")
        } else if cue.name.is_empty() {
            if cue.is_group { "(Untitled Group Cue)" } else { "(Untitled Cue)" }
        } else {
            cue.name.as_str()
        };
        darwin_gui::coretext::draw_text_bgra(pixels, w, h, mbox_x + 8, body_y + 15, 11.5, val_col, nm);
        if name_foc {
            let tw = darwin_gui::coretext::measure_text_px(11.5, nm);
            let cx = (mbox_x + 8 + tw).min(mbox_x + mbox_w - 4);
            fill_rect_bgra(pixels, w, h, cx, body_y + 4, 1, box_h - 8, [0xF4, 0xF4, 0xF8, 0xFF]);
        }

        let ty = body_y + 26;
        if ty + 18 < iry + irh - 4 {
            let tlw = darwin_gui::coretext::measure_text_px(11.5, "Target:");
            darwin_gui::coretext::draw_text_bgra(pixels, w, h, (mbox_x - 8 - tlw).max(mx), ty + 15, 11.5, lbl_col, "Target:");
            if cue.has_file_targets || matches!(cue.q_type.as_str(), "Video" | "Audio" | "MIDI File") {
                let btn_w = 96;
                let path_w = (mbox_w - btn_w - 6).max(60);
                fill_rect_bgra(pixels, w, h, mbox_x, ty, path_w, box_h, box_fill);
                stroke_rect_bgra(pixels, w, h, mbox_x, ty, path_w, box_h, box_bdr);
                let tgt = if cue.target.is_empty() { "(no file target)" } else { cue.target.as_str() };
                let tcol = if cue.target.is_empty() { lbl_col } else { val_col };
                darwin_gui::coretext::draw_text_bgra(pixels, w, h, mbox_x + 8, ty + 15, 11.5, tcol, tgt);
                let cbx = mbox_x + path_w + 6;
                fill_rect_bgra(pixels, w, h, cbx, ty, btn_w, box_h, [0x4A, 0x44, 0x44, 0xFF]);
                stroke_rect_bgra(pixels, w, h, cbx, ty, btn_w, box_h, [0x6A, 0x64, 0x64, 0xFF]);
                let blw = darwin_gui::coretext::measure_text_px(11.0, "Choose File...");
                darwin_gui::coretext::draw_text_bgra(
                    pixels, w, h, cbx + ((btn_w - blw) / 2).max(4), ty + 15, 11.0, val_col, "Choose File...",
                );
            } else {
                let tgt = if cue.target.is_empty() { "(not applicable)" } else { cue.target.as_str() };
                darwin_gui::coretext::draw_text_bgra(pixels, w, h, mbox_x + 2, ty + 15, 11.5, lbl_col, tgt);
            }
        }

        let ny = body_y + 52;
        let nh = (iry + irh - ny - 10).min(78);
        if nh >= 22 {
            let notes_foc = active_edit.as_ref().is_some_and(|(_, _, _, f, _)| *f == InspectorField::Notes);
            let nolw = darwin_gui::coretext::measure_text_px(11.5, "Notes:");
            darwin_gui::coretext::draw_text_bgra(pixels, w, h, (mbox_x - 8 - nolw).max(mx), ny + 15, 11.5, lbl_col, "Notes:");
            fill_rect_bgra(pixels, w, h, mbox_x, ny, mbox_w, nh, box_fill);
            stroke_rect_bgra(pixels, w, h, mbox_x, ny, mbox_w, nh, if notes_foc { focus_bdr } else { box_bdr });
            let nb = if notes_foc {
                active_edit.as_ref().map(|(_, _, _, _, b)| b.as_str()).unwrap_or("")
            } else {
                cue.notes.as_str()
            };
            if !nb.is_empty() {
                darwin_gui::coretext::draw_text_bgra(pixels, w, h, mbox_x + 8, ny + 16, 11.5, val_col, nb);
            }
            if notes_foc {
                let tw = darwin_gui::coretext::measure_text_px(11.5, nb);
                let cx = (mbox_x + 8 + tw).min(mbox_x + mbox_w - 4);
                fill_rect_bgra(pixels, w, h, cx, ny + 4, 1, 14, [0xF4, 0xF4, 0xF8, 0xFF]);
            }
        }
    }

    // Right column: right-aligned labels + live checkboxes
    let cbx = irx + irw - 28;
    if cbx - 120 >= mx + mw + 8 {
        let checks = [
            ("Color:", false),
            ("Flagged:", cue.flagged),
            ("Auto-load:", cue.auto_load),
            ("Armed:", cue.armed),
            ("Skip if disarmed:", false),
        ];
        for (i, (label, checked)) in checks.iter().enumerate() {
            let cy = body_y + (i as i32) * 24;
            if cy + 16 > iry + irh - 4 {
                break;
            }
            let lw = darwin_gui::coretext::measure_text_px(11.5, label);
            darwin_gui::coretext::draw_text_bgra(pixels, w, h, cbx - 8 - lw, cy + 13, 11.5, lbl_col, label);
            fill_rect_bgra(pixels, w, h, cbx, cy + 2, 13, 13, if *checked { [0xFF, 0x84, 0x0A, 0xFF] } else { box_fill });
            stroke_rect_bgra(pixels, w, h, cbx, cy + 2, 13, 13, if *checked { [0xFF, 0x9F, 0x38, 0xFF] } else { box_bdr });
            if *checked {
                fill_rect_bgra(pixels, w, h, cbx + 3, cy + 8, 2, 3, [0xFF, 0xFF, 0xFF, 0xFF]);
                fill_rect_bgra(pixels, w, h, cbx + 5, cy + 10, 2, 2, [0xFF, 0xFF, 0xFF, 0xFF]);
                fill_rect_bgra(pixels, w, h, cbx + 7, cy + 7, 2, 3, [0xFF, 0xFF, 0xFF, 0xFF]);
                fill_rect_bgra(pixels, w, h, cbx + 9, cy + 5, 2, 3, [0xFF, 0xFF, 0xFF, 0xFF]);
            }
        }
    }
}
