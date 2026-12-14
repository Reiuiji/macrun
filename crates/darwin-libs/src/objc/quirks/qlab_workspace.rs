//! QLab-specific workspace CueList overlay painting and fallback Cue Inspector interaction hooks.

use crate::objc::*;

pub(in crate::objc) fn paint_qlab_workspace_overlay(
    pixels: &mut [u8],
    w: usize,
    h: usize,
    nswin: usize,
    controls: &[NibControlEntry],
    has_cue_list: bool,
) {
    if !has_cue_list && controls.iter().any(|c| c.class_name == "SettingsListView") {
        fill_rect_bgra(pixels, w, h, 0, (h as i32) - 38, w as i32, 1, [0x4E, 0x4A, 0x4A, 0xFF]);
    }
    if has_cue_list && std::env::var_os("MACRUN_DISABLE_QLAB_QUIRKS").is_none() {
        let live_outline = active_cue_list_outline();
        if let Some((live_tv, rows)) = live_outline {
            let has_live_cells = TABLE_CACHED_CELL_VIEWS
                .lock()
                .keys()
                .any(|&(tv, _, _)| tv == live_tv);
            if has_live_cells {
                return;
            }
            let list_top = controls
                .iter()
                .find(|c| c.class_name == "CueListOutlineView")
                .map(|c| (h as f64 - (c.y + c.h)).round() as i32)
                .or_else(|| {
                    controls
                        .iter()
                        .find(|c| c.class_name == "CueListHeaderView")
                        .map(|c| (h as f64 - c.y).round() as i32)
                })
                .unwrap_or(185);
            let split_y = WORKSPACE_SPLIT_Y.lock().get(&nswin).copied()
                .unwrap_or_else(|| ((h as i32) * 55 / 100).clamp(list_top + 60, (h as i32 - 120).max(list_top + 60)));
            let list_h = (split_y - list_top).max(48);
            fill_rect_bgra(pixels, w, h, 0, list_top, w as i32, list_h, [0x24, 0x22, 0x22, 0xFF]);

            let sel_row = TABLE_SELECTED_ROW.lock().get(&live_tv).copied()
                .filter(|&r| r >= 0 && (r as usize) < rows.len())
                .unwrap_or((rows.len() - 1) as isize) as usize;

            let row_h = 24;
            let mut row_y = list_top;
            let mut row_idx = 0usize;
            while row_y + 4 < list_top + list_h {
                let rh_clip = (list_top + list_h - row_y).min(row_h);
                let is_sel = row_idx < rows.len() && row_idx == sel_row;
                let rcol = if is_sel {
                    [0x86, 0x2E, 0x82, 0xFF] // QLab purple selection #822E86 (BGRA)
                } else if row_idx % 2 == 0 {
                    [0x26, 0x24, 0x24, 0xFF]
                } else {
                    [0x2E, 0x2B, 0x2B, 0xFF]
                };
                fill_rect_bgra(pixels, w, h, 0, row_y, w as i32, rh_clip, rcol);
                if let Some(orow) = rows.get(row_idx) {
                    if rh_clip >= 16 {
                        let tcol = if is_sel { [0xFF, 0xFF, 0xFF, 0xFF] } else { [0xDC, 0xDC, 0xE0, 0xFF] };
                        let dim_col = if is_sel { [0xF0, 0xE8, 0xF0, 0xFF] } else { [0x88, 0x84, 0x84, 0xFF] };
                        if is_sel {
                            // White playhead triangle at far left of selected row
                            fill_rect_bgra(pixels, w, h, 2, row_y + 6, 4, 12, [0xFF, 0xFF, 0xFF, 0xFF]);
                        }
                        let row_icon_key = if !orow.q_type.is_empty() {
                            match orow.q_type.as_str() {
                                "MIDI File" => "midi-file",
                                "GoTo" => "goto",
                                other => other,
                            }
                        } else if orow.is_group {
                            "Group"
                        } else {
                            ""
                        };
                        if !row_icon_key.is_empty() {
                            if let Some(img) = lookup_car_image(row_icon_key) {
                                let iw = (img.width as i32 / if img.scale >= 200 { 2 } else { 1 }).clamp(12, 16);
                                let ih = (img.height as i32 / if img.scale >= 200 { 2 } else { 1 }).clamp(12, 16);
                                darwin_gui::coregraphics::blit_bgra_scaled_alpha(
                                    pixels,
                                    w,
                                    h,
                                    36 - iw / 2,
                                    row_y + (rh_clip - ih) / 2,
                                    iw,
                                    ih,
                                    &img.bgra,
                                    img.width,
                                    img.height,
                                );
                            } else {
                                draw_cue_toolbar_icon(pixels, w, h, 36, row_y + 12, tcol, orow.q_type.as_str());
                            }
                        }
                        if orow.is_group {
                            stroke_rect_bgra(pixels, w, h, 130, row_y + 2, 348, rh_clip - 4, [0x38, 0xA8, 0x38, 0xFF]);
                        }
                        darwin_gui::coretext::draw_text_bgra(pixels, w, h, 68, row_y + 17, 12.5, tcol, &orow.number);
                        let nm = if orow.name.is_empty() {
                            if orow.is_group { "(Untitled Group Cue)" } else { "(Untitled Cue)" }
                        } else {
                            orow.name.as_str()
                        };
                        darwin_gui::coretext::draw_text_bgra(pixels, w, h, 140, row_y + 17, 12.5, tcol, nm);
                        if !orow.target.is_empty() {
                            let tgt_disp: String = if orow.target.chars().count() > 9 {
                                let mut t: String = orow.target.chars().take(8).collect();
                                t.push('…');
                                t
                            } else {
                                orow.target.clone()
                            };
                            darwin_gui::coretext::draw_text_bgra(pixels, w, h, 490, row_y + 17, 11.5, dim_col, &tgt_disp);
                        }
                        darwin_gui::coretext::draw_text_bgra(pixels, w, h, 558, row_y + 17, 12.0, dim_col, &orow.pre_wait);
                        darwin_gui::coretext::draw_text_bgra(pixels, w, h, 656, row_y + 17, 12.0, tcol, &orow.duration);
                        darwin_gui::coretext::draw_text_bgra(pixels, w, h, 754, row_y + 17, 12.0, dim_col, &orow.post_wait);
                    }
                }
                row_y += row_h;
                row_idx += 1;
            }

            // Redraw split-view divider handle on top
            let dragging = *ACTIVE_SPLIT_DRAG.lock().unwrap() == Some(nswin);
            fill_rect_bgra(pixels, w, h, 0, split_y, w as i32, 5, [0x22, 0x20, 0x20, 0xFF]);
            if dragging {
                fill_rect_bgra(pixels, w, h, 0, split_y + 1, w as i32, 2, [0xFF, 0x84, 0x0A, 0xFF]);
            }
            fill_rect_bgra(
                pixels,
                w,
                h,
                (w as i32) / 2 - 8,
                split_y + 1,
                16,
                3,
                if dragging { [0xFF, 0xFF, 0xFF, 0xFF] } else { [0xCC, 0xC8, 0xC8, 0xFF] },
            );

            // Fallback Rust Inspector is active whenever QLab's InspectorContainerView still only shows "No Cue Selected".
            let guest_has_inspector = !controls.iter().any(|c| c.title == "No Cue Selected")
                && controls.iter().any(|c| c.class_name == "InspectorContainerView");
            if !guest_has_inspector {
                let iry = split_y + 5;
                let irh = ((h as i32) - 34 - iry).max(48);
                fill_rect_bgra(pixels, w, h, 0, iry, w as i32, irh, [0x2A, 0x27, 0x27, 0xFF]);
                if let Some(sel_cue) = rows.get(sel_row) {
                    draw_qlab_cue_inspector(pixels, w, h, 0, iry, w as i32, irh, sel_cue);
                }
            }
        }
    }

}

pub(in crate::objc) fn try_handle_qlab_workspace_left_click(
    nswin: usize,
    frame: darwin_gui::coregraphics::CGRect,
    x: i32,
    y: i32,
) -> bool {
    let hit_split = WORKSPACE_SPLIT_Y.lock().get(&nswin).copied()
        .is_some_and(|sy| y >= sy - 5 && y <= sy + 4);
    if hit_split {
        *ACTIVE_SPLIT_DRAG.lock().unwrap() = Some(nswin);
        mark_window_dirty(nswin);
        return true;
    }
    // When the fallback Rust Cue Inspector is rendered (guest InspectorController has not populated pane views),
    // handle clicks on Inspector tabs, 'Choose File...' target picker, fields, Continue mode, and checkboxes.
    let guest_has_insp = {
        let ctrls = collect_live_controls_for_window(nswin, frame.size.width, frame.size.height);
        !ctrls.iter().any(|c| c.title == "No Cue Selected")
            && ctrls.iter().any(|c| c.class_name == "InspectorContainerView")
    };
    if !guest_has_insp {
        if let Some((live_tv, rows)) = active_cue_list_outline() {
            let split_y = WORKSPACE_SPLIT_Y.lock().get(&nswin).copied()
                .unwrap_or_else(|| ((frame.size.height as i32) * 55 / 100).clamp(180, (frame.size.height as i32 - 120).max(200)));
            let iry = split_y + 5;
            let body_y = iry + 26 + 10;
            let irw = frame.size.width as i32;
            let irh = ((frame.size.height as i32) - 34 - iry).max(48);
            let mx = 216;
            let mw = (irw - 398).max(160);
            if y >= iry && y <= iry + 26 {
                let mut tx = 6;
                for tidx in 0..4usize {
                    if x >= tx && x <= tx + 66 {
                        INSPECTOR_ACTIVE_TAB.store(tidx, Ordering::Relaxed);
                        *INSPECTOR_ACTIVE_FIELD.lock().unwrap() = None;
                        mark_window_dirty(nswin);
                        break;
                    }
                    tx += 70;
                }
                return true;
            }
            let active_tab = INSPECTOR_ACTIVE_TAB.load(Ordering::Relaxed).min(3);
            let sr_tmp = TABLE_SELECTED_ROW.lock().get(&live_tv).copied()
                .filter(|&r| r >= 0 && (r as usize) < rows.len())
                .unwrap_or((rows.len() - 1) as isize) as usize;
            let cue_ptr_tmp = active_selected_cue_ptr(live_tv);
            if active_tab == 0 && cue_ptr_tmp != 0 && is_valid_ptr(cue_ptr_tmp) {
                // Target 'Choose File...' button (Audio / Video / MIDI File cues)
                let row_ref = rows.get(sr_tmp);
                let supports_file = row_ref.is_some_and(|r| {
                    r.has_file_targets || matches!(r.q_type.as_str(), "Video" | "Audio" | "MIDI File")
                });
                let ty = body_y + 26;
                let mbox_x = mx + 46;
                let mbox_w = mw - 46;
                if supports_file && y >= ty && y <= ty + 24 && x >= mbox_x && x <= mbox_x + mbox_w {
                    let qt = row_ref.map(|r| r.q_type.clone()).unwrap_or_default();
                    attach_file_target_to_cue(live_tv, cue_ptr_tmp, &qt);
                    mark_window_dirty(nswin);
                    return true;
                }
                // Continue mode popup
                if y >= body_y + 104 && y <= body_y + 128 && x >= 78 && x <= 198 {
                    let next_mode = (row_ref.map(|c| c.continue_mode).unwrap_or(0) + 1) % 3;
                    let sel = sel_register_name(c"setContinueMode:".as_ptr());
                    let imp = resolve_macho_imp(cue_ptr_tmp as *mut c_void, sel);
                    if imp != 0 {
                        let f: extern "C" fn(*mut c_void, *const c_char, usize) =
                            unsafe { core::mem::transmute(imp) };
                        f(cue_ptr_tmp as *mut c_void, sel, next_mode);
                    }
                    let _ = reload_outline_view_rows(live_tv);
                    mark_window_dirty(nswin);
                    return true;
                }
                // Checkboxes (Flagged, Auto-load, Armed)
                let cbx = irw - 28;
                if x >= cbx - 6 && x <= cbx + 18 {
                    let mut handled_cb = false;
                    if y >= body_y + 24 && y <= body_y + 44 {
                        let nv = !row_ref.map(|c| c.flagged).unwrap_or(false);
                        let sel = sel_register_name(c"setFlagged:".as_ptr());
                        let imp = resolve_macho_imp(cue_ptr_tmp as *mut c_void, sel);
                        if imp != 0 {
                            let f: extern "C" fn(*mut c_void, *const c_char, u8) = unsafe { core::mem::transmute(imp) };
                            f(cue_ptr_tmp as *mut c_void, sel, nv as u8);
                        }
                        handled_cb = true;
                    } else if y >= body_y + 48 && y <= body_y + 68 {
                        let nv = !row_ref.map(|c| c.auto_load).unwrap_or(false);
                        let sel = sel_register_name(c"setAutoLoad:".as_ptr());
                        let imp = resolve_macho_imp(cue_ptr_tmp as *mut c_void, sel);
                        if imp != 0 {
                            let f: extern "C" fn(*mut c_void, *const c_char, u8) = unsafe { core::mem::transmute(imp) };
                            f(cue_ptr_tmp as *mut c_void, sel, nv as u8);
                        }
                        handled_cb = true;
                    } else if y >= body_y + 72 && y <= body_y + 92 {
                        let nv = !row_ref.map(|c| c.armed).unwrap_or(true);
                        let sel = sel_register_name(c"setArmed:".as_ptr());
                        let imp = resolve_macho_imp(cue_ptr_tmp as *mut c_void, sel);
                        if imp != 0 {
                            let f: extern "C" fn(*mut c_void, *const c_char, u8) = unsafe { core::mem::transmute(imp) };
                            f(cue_ptr_tmp as *mut c_void, sel, nv as u8);
                        }
                        handled_cb = true;
                    }
                    if handled_cb {
                        let _ = reload_outline_view_rows(live_tv);
                        mark_window_dirty(nswin);
                        return true;
                    }
                }
                let hit_field: Option<(InspectorField, String)> = if y >= body_y && y <= body_y + 22 && x >= mbox_x && x <= mbox_x + mbox_w {
                    let cur = row_ref.map(|c| c.name.as_str()).unwrap_or("");
                    let init = if cur.starts_with("(Untitled") { String::new() } else { cur.to_string() };
                    Some((InspectorField::Name, init))
                } else if y >= body_y && y <= body_y + 22 && x >= 78 && x <= 198 {
                    Some((InspectorField::Number, row_ref.map(|c| c.number.clone()).unwrap_or_default()))
                } else if y >= body_y + 26 && y <= body_y + 48 && x >= 78 && x <= 198 {
                    Some((InspectorField::Duration, row_ref.map(|c| c.duration.clone()).unwrap_or_default()))
                } else if y >= body_y + 52 && y <= body_y + 74 && x >= 78 && x <= 198 {
                    Some((InspectorField::PreWait, row_ref.map(|c| c.pre_wait.clone()).unwrap_or_default()))
                } else if y >= body_y + 78 && y <= body_y + 100 && x >= 78 && x <= 198 {
                    Some((InspectorField::PostWait, row_ref.map(|c| c.post_wait.clone()).unwrap_or_default()))
                } else if y >= body_y + 52 && y <= (iry + irh - 8) && x >= mbox_x && x <= mbox_x + mbox_w {
                    let cur_notes = read_guest_string_prop(cue_ptr_tmp, c"notes");
                    Some((InspectorField::Notes, cur_notes))
                } else {
                    None
                };
                if let Some((fld, init_val)) = hit_field {
                    *INSPECTOR_ACTIVE_FIELD.lock().unwrap() = Some((nswin, live_tv, cue_ptr_tmp, fld, init_val));
                    mark_window_dirty(nswin);
                    return true;
                } else if INSPECTOR_ACTIVE_FIELD.lock().unwrap().take().is_some() {
                    mark_window_dirty(nswin);
                }
            }
        }
    }
    false
}

pub(in crate::objc) fn try_handle_qlab_workspace_right_click(
    nswin: usize,
    frame: darwin_gui::coregraphics::CGRect,
    y: i32,
    target: &mut Option<usize>,
) {
    let split_y = WORKSPACE_SPLIT_Y.lock().get(&nswin).copied()
        .unwrap_or_else(|| ((frame.size.height as i32) * 45 / 100).clamp(180, (frame.size.height as i32 - 120).max(200)));
    if y >= 132 && y <= split_y {
        if let Some((live_tv, live_len)) = any_cue_list_outline_tv() {
            let row = ((y - 132) / 24).max(0) as usize;
            if row < live_len {
                TABLE_CLICKED_ROW.lock()
                    .insert(live_tv, row as isize);
                TABLE_SELECTED_ROW.lock()
                    .insert(live_tv, row as isize);
                *INSPECTOR_ACTIVE_FIELD.lock().unwrap() = None;
                WINDOW_FIRST_RESPONDER.lock()
                    .insert(nswin, live_tv);
                let iset = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
                INDEX_SETS.lock()
                    .insert(iset as usize, vec![row]);
                let sel_rows = sel_register_name(c"selectRowIndexes:byExtendingSelection:".as_ptr());
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, u8) =
                    unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                f(live_tv as *mut c_void, sel_rows, iset, 0);
                let cfi_sel = sel_register_name(c"cueForIndex:".as_ptr());
                let cfi_imp = resolve_macho_imp(live_tv as *mut c_void, cfi_sel);
                let sc_sel = sel_register_name(c"selectCue:".as_ptr());
                let sc_imp = resolve_macho_imp(live_tv as *mut c_void, sc_sel);
                if cfi_imp != 0 && sc_imp != 0 {
                    let cfi_fn: extern "C" fn(*mut c_void, *const c_char, isize) -> *mut c_void =
                        unsafe { core::mem::transmute(cfi_imp) };
                    let cue = cfi_fn(live_tv as *mut c_void, cfi_sel, row as isize);
                    if !cue.is_null() {
                        let sc_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                            unsafe { core::mem::transmute(sc_imp) };
                        sc_fn(live_tv as *mut c_void, sc_sel, cue);
                    }
                }
            }
            *target = Some(live_tv);
        }
    }
}

pub(in crate::objc) fn try_handle_qlab_inspector_key(
    nswin: usize,
    keysym: u64,
    text: &str,
) -> bool {
    let active_insp = INSPECTOR_ACTIVE_FIELD
        .lock()
        .unwrap()
        .as_ref()
        .filter(|(w_id, _, _, _, _)| *w_id == nswin)
        .cloned();
    if let Some((_, live_tv, cue_ptr, fld, mut buf)) = active_insp {
        match keysym {
            0xff1b => {
                *INSPECTOR_ACTIVE_FIELD.lock().unwrap() = None;
                mark_window_dirty(nswin);
                return true;
            }
            0xff0d | 0xff8d => {
                commit_inspector_field_to_cue(live_tv, cue_ptr, fld, &buf);
                *INSPECTOR_ACTIVE_FIELD.lock().unwrap() = None;
                mark_window_dirty(nswin);
                return true;
            }
            0xff08 => {
                buf.pop();
                commit_inspector_field_to_cue(live_tv, cue_ptr, fld, &buf);
                *INSPECTOR_ACTIVE_FIELD.lock().unwrap() = Some((nswin, live_tv, cue_ptr, fld, buf));
                mark_window_dirty(nswin);
                return true;
            }
            _ => {
                if !text.is_empty() && text.chars().all(|c| !c.is_control()) {
                    buf.push_str(&text);
                    commit_inspector_field_to_cue(live_tv, cue_ptr, fld, &buf);
                    *INSPECTOR_ACTIVE_FIELD.lock().unwrap() = Some((nswin, live_tv, cue_ptr, fld, buf));
                    mark_window_dirty(nswin);
                    return true;
                }
            }
        }
    }
    false
}
