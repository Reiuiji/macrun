use crate::objc::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn paint_nib_button_control(
    mut pixels: &mut [u8],
    w: usize,
    h: usize,
    c: &NibControlEntry,
    rx: i32,
    ry: i32,
    rw: i32,
    rh: i32,
    has_cue_list: bool,
    in_inspector_band: bool,
) {
    let is_go = c.class_name.contains("GoButton");
    if !c.segments.is_empty() {
        let nseg = c.segments.len() as i32;
        let seg_w = (rw / nseg.max(1)).max(24);
        fill_rect_bgra(&mut pixels, w, h, rx, ry + 2, rw, (rh - 4).max(18), [0x38, 0x35, 0x35, 0xFF]);
        stroke_rect_bgra(&mut pixels, w, h, rx, ry + 2, rw, (rh - 4).max(18), [0x50, 0x4C, 0x4C, 0xFF]);
        for (si, seg) in c.segments.iter().enumerate() {
            let sx = rx + (si as i32) * seg_w;
            let active_seg = SEGMENTED_SELECTED.lock().get(&c.view).copied()
                .unwrap_or(0) as usize;
            if si == active_seg {
                fill_rect_bgra(&mut pixels, w, h, sx + 1, ry + 3, seg_w - 2, (rh - 6).max(16), [0x66, 0x62, 0x62, 0xFF]);
            }
            if !seg.is_empty() {
                let approx_w = (seg.len() as i32) * 7;
                let tx = sx + ((seg_w - approx_w) / 2).max(4);
                let ty = ry + rh / 2 + 4;
                darwin_gui::coretext::draw_text_bgra(
                    &mut pixels,
                    w,
                    h,
                    tx,
                    ty,
                    11.5,
                    [0xEC, 0xEC, 0xF0, 0xFF],
                    seg,
                );
            }
        }
                        return;
    }
    let btn_disabled = VIEW_DISABLED.with(|s| s.contains(&c.view));
    let is_primary = !is_go && !btn_disabled && c.bordered && (c.is_default || c.title == "Done");
    let is_cue_toolbar_btn = has_cue_list && !is_go && ry >= 56 && ry <= 155 && rw <= 44;
    let is_footer_btn = !has_cue_list && !is_go && c.bordered && ry >= (h as i32) - 42;
    let rx = if is_footer_btn && c.title == "Import..." {
        8
    } else if is_footer_btn && c.title == "Export..." {
        132
    } else if is_footer_btn && c.title == "Done" {
        (w as i32) - rw - 10
    } else {
        rx
    };
    let btn_h = if is_go {
        58
    } else if is_footer_btn || is_cue_toolbar_btn || (c.bordered && rh >= 24 && rh <= 34) {
        24
    } else if rh > 22 {
        (rh - 4).max(18)
    } else {
        rh.max(14)
    };
    let btn_y = if is_go {
        8
    } else if is_footer_btn {
        (h as i32) - 30
    } else if is_cue_toolbar_btn && ry <= 98 {
        74
    } else if is_cue_toolbar_btn {
        ry + ((rh - 24) / 2).max(0)
    } else if c.bordered && rh >= 24 && rh <= 34 {
        ry + (rh - 24) / 2
    } else if rh > 22 {
        ry + 2
    } else {
        ry
    };
    if has_cue_list
        && !is_go
        && !in_inspector_band
        && c.image_name != "pop-out"
        && (c.class_name == "CueRowButton"
            || c.class_name == "CueRowDisclosureButton"
            || (ry >= 150 && ry <= 380 && rw <= 44 && rh <= 32))
    {
                        return;
    }
    if is_go {
        // Single clean rounded lavender-grey GO button aligned flush with standby + notes boxes
        let gx = 12;
        let gw = 124;
        let fill = [0x8E, 0x82, 0x86, 0xFF];
        fill_rect_bgra(&mut pixels, w, h, gx + 2, btn_y, gw - 4, btn_h, fill);
        fill_rect_bgra(&mut pixels, w, h, gx, btn_y + 2, gw, btn_h - 4, fill);
        fill_rect_bgra(&mut pixels, w, h, gx + 1, btn_y + 1, gw - 2, btn_h - 2, fill);
        let has_cues = OUTLINE_ROW_DISPLAY.with(|m| m.values().any(|v| !v.is_empty()));
        if has_cues {
            // macOS QLab green ready border on GO button (#38C838 in BGRA)
            stroke_rect_bgra(&mut pixels, w, h, gx, btn_y, gw, btn_h, [0x38, 0xC8, 0x38, 0xFF]);
            stroke_rect_bgra(&mut pixels, w, h, gx + 1, btn_y + 1, gw - 2, btn_h - 2, [0x38, 0xC8, 0x38, 0xFF]);
        }
    } else if c.bordered {
        let fill = if is_primary {
            [0xFF, 0x84, 0x0A, 0xFF] // macOS default Return button #0A84FF in BGRA
        } else if is_cue_toolbar_btn {
            [0x42, 0x3F, 0x3F, 0xFF]
        } else {
            [0x4A, 0x44, 0x44, 0xFF]
        };
        let border = if is_primary {
            [0xFF, 0x9F, 0x38, 0xFF]
        } else if is_cue_toolbar_btn {
            [0x54, 0x50, 0x50, 0xFF]
        } else {
            [0x6A, 0x64, 0x64, 0xFF]
        };
        fill_rect_bgra(&mut pixels, w, h, rx, btn_y, rw, btn_h, fill);
        stroke_rect_bgra(&mut pixels, w, h, rx, btn_y, rw, btn_h, border);
    }
    let drew_panel_icon = if !is_go && c.title.is_empty() && !c.image_name.is_empty() && rw >= 16 && rh >= 14 {
        let lower = c.image_name.to_ascii_lowercase();
        let col = [0xDC, 0xD8, 0xD8, 0xFF];
        let ix = rx + (rw - 14) / 2;
        let iy = ry + (rh - 14) / 2;
        if lower.contains("toolbox") || lower.contains("left") {
            stroke_rect_bgra(&mut pixels, w, h, ix, iy, 14, 14, col);
            fill_rect_bgra(&mut pixels, w, h, ix + 2, iy + 2, 4, 10, col);
            true
        } else if lower.contains("deck") || lower.contains("top") {
            stroke_rect_bgra(&mut pixels, w, h, ix, iy, 14, 14, col);
            fill_rect_bgra(&mut pixels, w, h, ix + 2, iy + 2, 10, 4, col);
            true
        } else if lower.contains("inspector") || lower.contains("bottom") {
            stroke_rect_bgra(&mut pixels, w, h, ix, iy, 14, 14, col);
            fill_rect_bgra(&mut pixels, w, h, ix + 2, iy + 8, 10, 4, col);
            true
        } else if lower.contains("list") || lower.contains("right") || lower.contains("sidebar") {
            stroke_rect_bgra(&mut pixels, w, h, ix, iy, 14, 14, col);
            fill_rect_bgra(&mut pixels, w, h, ix + 8, iy + 2, 4, 10, col);
            true
        } else if lower.contains("gear") || lower.contains("setting") {
            // Crisp 12x12 gear icon
            let gx = rx + (rw - 12) / 2;
            let gy = ry + (rh - 12) / 2;
            fill_rect_bgra(&mut pixels, w, h, gx + 5, gy, 2, 12, col);
            fill_rect_bgra(&mut pixels, w, h, gx, gy + 5, 12, 2, col);
            fill_rect_bgra(&mut pixels, w, h, gx + 2, gy + 2, 8, 8, col);
            fill_rect_bgra(&mut pixels, w, h, gx + 4, gy + 4, 4, 4, [0x26, 0x23, 0x23, 0xFF]);
            true
        } else {
            false
        }
    } else {
        false
    };
    let icon_label = if drew_panel_icon {
        ""
    } else if is_go {
        "GO"
    } else if !c.title.is_empty() {
        c.title.as_str()
    } else if !c.image_name.is_empty() {
        let lower = c.image_name.to_ascii_lowercase();
        if lower.contains("panic") { "Panic" }
        else if lower.contains("stop") { "Stop" }
        else if lower.contains("pause") { "Pause" }
        else if lower.contains("resume") || lower.contains("play") { "Play" }
        else if lower.contains("gear") || lower.contains("setting") { "*" }
        else if lower.contains("warning") || lower.contains("status") { "!" }
        else { "" }
    } else {
        ""
    };
    let is_radio_btn = !is_go
        && !c.bordered
        && !has_cue_list
        && !icon_label.is_empty()
        && (matches!(icon_label, "Small" | "Medium" | "Large")
            || c.image_name.to_ascii_lowercase().contains("radio"));
    if c.class_name == "CueColorButton" {
        let cname = read_guest_string_prop(c.view, c"colorName");
        let swatch = match cname.to_ascii_lowercase().as_str() {
            "red" => [0x38, 0x38, 0xD8, 0xFF],
            "orange" => [0x28, 0x82, 0xE6, 0xFF],
            "yellow" => [0x30, 0xC8, 0xE0, 0xFF],
            "green" => [0x48, 0xB8, 0x48, 0xFF],
            "blue" => [0xE6, 0x88, 0x28, 0xFF],
            "purple" => [0xC8, 0x50, 0xB8, 0xFF],
            "gray" | "grey" => [0x78, 0x74, 0x74, 0xFF],
            _ => [0x38, 0x35, 0x35, 0xFF],
        };
        let sw_col = if btn_disabled { [0x2C, 0x29, 0x29, 0xFF] } else { swatch };
        let brd_col = if btn_disabled { [0x48, 0x44, 0x44, 0xFF] } else { [0x6E, 0x6A, 0x6A, 0xFF] };
        fill_rect_bgra(&mut pixels, w, h, rx + 1, btn_y + 1, (rw - 2).max(4), (btn_h - 2).max(4), sw_col);
        stroke_rect_bgra(&mut pixels, w, h, rx + 1, btn_y + 1, (rw - 2).max(4), (btn_h - 2).max(4), brd_col);
                        return;
    }
    let is_img_checkbox = !is_go
        && !is_radio_btn
        && !c.bordered
        && c.image_name.starts_with("checkbox")
        && !icon_label.is_empty();
    let is_right_checkbox = is_img_checkbox
        && (icon_label.trim_end().ends_with(':') || c.alignment == 1);
    let is_checkbox_btn = is_img_checkbox
        || (!is_go
            && !is_radio_btn
            && !c.bordered
            && !has_cue_list
            && rw >= 80
            && rh <= 28
            && !icon_label.is_empty()
            && !icon_label.contains("Check for Updates")
            && !icon_label.contains("Documentation")
            && !icon_label.contains("Tutorials")
            && !icon_label.contains("Support")
            && !icon_label.contains("->"));
    let car_btn_img = if !is_go && !drew_panel_icon && !is_checkbox_btn && !is_radio_btn {
        lookup_car_image(&c.image_name).or_else(|| {
            if is_cue_toolbar_btn && !icon_label.is_empty() {
                let mapped = match icon_label {
                    "MIDI File" => "midi-file",
                    "GoTo" => "goto",
                    other => other,
                };
                lookup_car_image(mapped)
            } else {
                None
            }
        })
    } else {
        None
    };
    let drew_car_btn_icon = if let Some(img) = car_btn_img {
        let scale_div = if img.scale >= 200 { 2.0 } else { 1.0 };
        let nat_w = ((img.width as f64) / scale_div).max(1.0);
        let nat_h = ((img.height as f64) / scale_div).max(1.0);
        let max_w = ((rw - 4).max(12)) as f64;
        let max_h = ((btn_h - 4).max(12)) as f64;
        let fit = (max_w / nat_w).min(max_h / nat_h).min(1.0);
        let iw = (nat_w * fit).round().max(10.0) as i32;
        let ih = (nat_h * fit).round().max(10.0) as i32;
        let ix = rx + (rw - iw) / 2;
        let iy = btn_y + (btn_h - ih) / 2;
        darwin_gui::coregraphics::blit_bgra_scaled_alpha(
            &mut pixels,
            w,
            h,
            ix,
            iy,
            iw,
            ih,
            &img.bgra,
            img.width,
            img.height,
        );
        true
    } else {
        false
    };
    let drew_cue_icon = drew_car_btn_icon
        || (is_cue_toolbar_btn
            && !icon_label.is_empty()
            && draw_cue_toolbar_icon(
                &mut pixels,
                w,
                h,
                rx + rw / 2,
                btn_y + btn_h / 2,
                [0xDC, 0xD8, 0xD8, 0xFF],
                icon_label,
            ));
    if !icon_label.is_empty() && !drew_cue_icon {
        let short_owned: String;
        let draw_lbl = if !is_go && rw <= 44 && icon_label.len() > 3 {
            short_owned = match icon_label {
                "Group" => "Grp".into(),
                "Audio" => "Aud".into(),
                "Mic" => "Mic".into(),
                "Video" => "Vid".into(),
                "Camera" => "Cam".into(),
                "Text" => "Txt".into(),
                "Light" => "Lgt".into(),
                "Fade" => "Fad".into(),
                "Network" => "Net".into(),
                "MIDI" => "MID".into(),
                "MIDI File" => "MF".into(),
                "Timecode" => "TC".into(),
                "Start" => ">".into(),
                "Stop" => "[]".into(),
                "Pause" => "||".into(),
                "Load" => "Ld".into(),
                "Reset" => "Rs".into(),
                "Devamp" => "Dv".into(),
                "GoTo" => "->".into(),
                "Target" => "Tg".into(),
                "Arm" => "Ar".into(),
                "Disarm" => "Di".into(),
                "Wait" => "Wt".into(),
                "Memo" => "Me".into(),
                "Script" => "Sc".into(),
                other => other.chars().take(3).collect(),
            };
            short_owned.as_str()
        } else {
            icon_label
        };
        let is_checkbox = is_img_checkbox
            || (!is_go
                && !is_radio_btn
                && !c.bordered
                && !has_cue_list
                && rw >= 100
                && rh <= 28
                && !draw_lbl.contains("Check for Updates")
                && !draw_lbl.contains("Documentation")
                && !draw_lbl.contains("Tutorials")
                && !draw_lbl.contains("Support")
                && !draw_lbl.contains("->"));
        if is_radio_btn {
            let checked = BUTTON_STATES.lock().get(&c.view).copied()
                .unwrap_or(0) != 0;
            let rcx = rx + rw / 2;
            let rcy = ry + 9;
            let outer = if checked { [0xFF, 0x84, 0x0A, 0xFF] } else { [0x82, 0x7E, 0x7E, 0xFF] };
            let fill_c = if checked { [0xFF, 0x84, 0x0A, 0xFF] } else { [0x26, 0x23, 0x23, 0xFF] };
            for dy in -6i32..=6 {
                for dx in -6i32..=6 {
                    let d2 = dx * dx + dy * dy;
                    if d2 <= 36 {
                        let col = if d2 >= 25 { outer } else if checked && d2 <= 6 { [0xFF, 0xFF, 0xFF, 0xFF] } else { fill_c };
                        fill_rect_bgra(&mut pixels, w, h, rcx + dx, rcy + dy, 1, 1, col);
                    }
                }
            }
            let tw = darwin_gui::coretext::measure_text_px(11.5, draw_lbl);
            darwin_gui::coretext::draw_text_bgra(
                &mut pixels,
                w,
                h,
                rx + ((rw - tw) / 2).max(1),
                ry + rh - 4,
                11.5,
                if btn_disabled { [0x7A, 0x76, 0x7A, 0xFF] } else { [0xEC, 0xEC, 0xF0, 0xFF] },
                draw_lbl,
            );
                            return;
        }
        if is_checkbox {
            let cbx = if is_right_checkbox { rx + rw - 15 } else { rx + 2 };
            let cby = ry + (rh - 13) / 2;
            let checked = BUTTON_STATES.lock().get(&c.view).copied()
                .unwrap_or(0) != 0;
            if checked {
                let cb_fill = if btn_disabled { [0x88, 0x58, 0x2A, 0xFF] } else { [0xFF, 0x84, 0x0A, 0xFF] };
                let cb_brd = if btn_disabled { [0x9A, 0x6C, 0x3C, 0xFF] } else { [0xFF, 0x9F, 0x38, 0xFF] };
                fill_rect_bgra(&mut pixels, w, h, cbx, cby, 13, 13, cb_fill);
                stroke_rect_bgra(&mut pixels, w, h, cbx, cby, 13, 13, cb_brd);
                // Clean thin 1px diagonal checkmark
                for &(dx, dy) in &[(3,6),(4,7),(5,8),(6,7),(7,6),(8,5),(9,4),(10,3),(4,6),(5,7),(6,8),(7,7),(8,6),(9,5)] {
                    fill_rect_bgra(&mut pixels, w, h, cbx + dx, cby + dy, 1, 1, [0xFF, 0xFF, 0xFF, 0xFF]);
                }
            } else {
                fill_rect_bgra(&mut pixels, w, h, cbx, cby, 13, 13, [0x26, 0x23, 0x23, 0xFF]);
                let cb_brd = if btn_disabled { [0x4C, 0x48, 0x48, 0xFF] } else { [0x76, 0x72, 0x72, 0xFF] };
                stroke_rect_bgra(&mut pixels, w, h, cbx, cby, 13, 13, cb_brd);
            }
        }
        let font_sz = if is_go {
            28.0
        } else if c.font_size > 4.0 && rw > 36 {
            c.font_size.clamp(10.0, 16.0)
        } else if rw <= 36 {
            10.5
        } else {
            12.0
        };
        let draw_lbl = if is_right_checkbox || (!c.bordered && c.alignment == 1) {
            draw_lbl.trim_end()
        } else if is_img_checkbox {
            draw_lbl.trim()
        } else {
            draw_lbl
        };
        let measured_w = darwin_gui::coretext::measure_text_px(font_sz, draw_lbl);
        let is_popup_btn = c.class_name.contains("PopUpButton") && c.bordered && rw >= 48;
        let tx = if is_go {
            12 + (124 - measured_w) / 2
        } else if is_right_checkbox {
            rx + rw - 15 - 6 - measured_w
        } else if is_checkbox {
            rx + 22
        } else if is_popup_btn {
            let avail_pw = (rw - 22).max(12);
            if measured_w + 10 >= avail_pw {
                rx + 6
            } else {
                rx + 8
            }
        } else if !c.bordered && c.alignment == 1 {
            rx + (rw - measured_w - 2).max(2)
        } else if !c.bordered && c.alignment == 0 {
            rx + 2
        } else {
            rx + ((rw - measured_w) / 2).max(2)
        };
        let ty = btn_y + btn_h / 2 + (if is_go { 10 } else { 4 });
        let lbl_col = if btn_disabled {
            [0x7A, 0x76, 0x7A, 0xFF]
        } else {
            [0xFF, 0xFF, 0xFF, 0xFF]
        };
        darwin_gui::coretext::draw_text_bgra(
            &mut pixels,
            w,
            h,
            tx,
            ty,
            font_sz,
            lbl_col,
            draw_lbl,
        );
        if c.class_name.contains("PopUpButton") && c.bordered && rw >= 48 {
            // Draw crisp macOS popup dropdown indicator on the right edge
            let chx = rx + rw - 12;
            let chy = btn_y + btn_h / 2;
            fill_rect_bgra(&mut pixels, w, h, chx - 3, chy - 2, 7, 1, lbl_col);
            fill_rect_bgra(&mut pixels, w, h, chx - 2, chy - 1, 5, 1, lbl_col);
            fill_rect_bgra(&mut pixels, w, h, chx - 1, chy, 3, 1, lbl_col);
            fill_rect_bgra(&mut pixels, w, h, chx, chy + 1, 1, 1, lbl_col);
        }
    }
}

/// Generically paint a live instantiated `NSTableCellView` and its subview hierarchy
/// (`NSTextField`, `NSImageView`, `NSButton`, `NSPopUpButton`, custom `drawRect:` views)
/// inside the target column/row rect `(cell_x, cell_y, cell_w, cell_h)` (top-down pixels).
/// Returns `true` if at least one subview or custom `drawRect:` produced visual output.
#[allow(clippy::too_many_arguments)]
pub(in crate::objc) fn paint_table_cell_view(
    pixels: &mut [u8],
    w: usize,
    h: usize,
    cell_view: usize,
    cell_x: i32,
    cell_y: i32,
    cell_w: i32,
    cell_h: i32,
    is_sel: bool,
    cg_ctx: *mut c_void,
    ns_gctx: *mut NsGraphicsContextObj,
) -> bool {
    if cell_view == 0 || cell_w < 4 || cell_h < 6 {
        return false;
    }
    if VIEW_HIDDEN.lock().get(&cell_view).copied().unwrap_or(false) {
        return false;
    }
    let draw_sel = sel_register_name(c"drawRect:".as_ptr());
    let flipped_sel = sel_register_name(c"isFlipped".as_ptr());

    let mut painted = false;
    let mut visited = HashSet::new();

    #[allow(clippy::too_many_arguments)]
    fn paint_node(
        pixels: &mut [u8],
        w: usize,
        h: usize,
        view: usize,
        parent_x: i32,
        parent_y: i32,
        parent_w: i32,
        parent_h: i32,
        is_root: bool,
        is_sel: bool,
        cg_ctx: *mut c_void,
        ns_gctx: *mut NsGraphicsContextObj,
        draw_sel: *const c_char,
        flipped_sel: *const c_char,
        visited: &mut HashSet<usize>,
        depth: usize,
        painted: &mut bool,
    ) {
        if depth > 6 || view == 0 || !visited.insert(view) {
            return;
        }
        if VIEW_HIDDEN.lock().get(&view).copied().unwrap_or(false) {
            return;
        }
        let (rx, ry, rw, rh) = if is_root {
            (parent_x, parent_y, parent_w, parent_h)
        } else if let Some(fr) = WINDOW_FRAMES.lock().get(&view).copied() {
            let lw = if fr.size.width > 1.0 {
                (fr.size.width.round() as i32).min(parent_w)
            } else {
                (parent_w - 4).max(4)
            };
            let lh = if fr.size.height > 1.0 {
                (fr.size.height.round() as i32).min(parent_h)
            } else {
                (parent_h - 2).max(6)
            };
            let lx = parent_x + (fr.origin.x.round() as i32).clamp(0, (parent_w - lw).max(0));
            let ly = parent_y + (parent_h - lh - (fr.origin.y.round() as i32)).clamp(0, (parent_h - lh).max(0));
            (lx, ly, lw, lh)
        } else {
            (parent_x + 4, parent_y + 1, (parent_w - 8).max(4), (parent_h - 2).max(6))
        };

        // Invoke guest `drawRect:` if the cell or subview overrides it.
        if !cg_ctx.is_null() && is_valid_ptr(view) {
            let imp = resolve_macho_imp(view as *mut c_void, draw_sel);
            if imp != 0 {
                let is_flipped = {
                    let fimp = resolve_macho_imp(view as *mut c_void, flipped_sel);
                    if fimp != 0 {
                        let ff: extern "C" fn(*mut c_void, *const c_char) -> u8 =
                            unsafe { core::mem::transmute(fimp) };
                        ff(view as *mut c_void, flipped_sel) != 0
                    } else {
                        false
                    }
                };
                if !ns_gctx.is_null() {
                    unsafe {
                        (*ns_gctx).flipped = is_flipped;
                    }
                }
                let cg_y = (h as f64) - ((ry + rh) as f64);
                darwin_gui::coregraphics::cg_context_save_gstate(cg_ctx);
                darwin_gui::coregraphics::cg_context_clip_to_rect(
                    cg_ctx,
                    darwin_gui::coregraphics::CGRect {
                        origin: darwin_gui::coregraphics::CGPoint { x: rx as f64, y: cg_y },
                        size: darwin_gui::coregraphics::CGSize { width: rw as f64, height: rh as f64 },
                    },
                );
                if is_flipped {
                    darwin_gui::coregraphics::cg_context_translate_ctm(cg_ctx, rx as f64, cg_y + rh as f64);
                    darwin_gui::coregraphics::cg_context_scale_ctm(cg_ctx, 1.0, -1.0);
                } else {
                    darwin_gui::coregraphics::cg_context_translate_ctm(cg_ctx, rx as f64, cg_y);
                }
                let f: extern "C" fn(*mut c_void, *const c_char, darwin_gui::coregraphics::CGRect) =
                    unsafe { core::mem::transmute(imp) };
                f(
                    view as *mut c_void,
                    draw_sel,
                    darwin_gui::coregraphics::CGRect {
                        origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                        size: darwin_gui::coregraphics::CGSize { width: rw as f64, height: rh as f64 },
                    },
                );
                darwin_gui::coregraphics::cg_context_restore_gstate(cg_ctx);
                *painted = true;
            }
        }

        if let Some(meta) = NIB_VIEW_META.lock().get(&view).cloned() {
            match meta.kind {
                crate::nib::NibViewKind::Button => {
                    let mut title = meta.title.clone();
                    if title.is_empty() && meta.class_name.contains("PopUpButton") {
                        let sel_idx = POPUP_SELECTED.lock().get(&view).copied().unwrap_or(0);
                        if let Some(t) = POPUP_ITEMS
                            .lock()
                            .get(&view)
                            .and_then(|v| v.get(sel_idx))
                            .map(|(s, _)| s.clone())
                            .filter(|s| !s.is_empty())
                        {
                            title = t;
                        } else if let Some(mp) = VIEW_MENUS.lock().get(&view).copied().filter(|&p| p != 0) {
                            let items = menubar::menu_items(mp);
                            if let Some(&ip) = items.get(sel_idx).or_else(|| items.first()) {
                                title = menubar::item_title(ip);
                            }
                        }
                    }
                    let entry = NibControlEntry {
                        view,
                        kind: meta.kind,
                        class_name: meta.class_name,
                        title,
                        image_name: meta.image_name,
                        bordered: meta.bordered,
                        is_default: meta.is_default,
                        segments: meta.segments,
                        columns: meta.columns,
                        x: rx as f64,
                        y: (h as f64) - ((ry + rh) as f64),
                        w: rw as f64,
                        h: rh as f64,
                        font_size: meta.font_size,
                        alignment: meta.alignment,
                        action: meta.action,
                        target: meta.target,
                    };
                    paint_nib_button_control(pixels, w, h, &entry, rx, ry, rw, rh, false, false);
                    *painted = true;
                }
                crate::nib::NibViewKind::ImageView => {
                    if let Some(img) = lookup_car_image(&meta.image_name) {
                        darwin_gui::coregraphics::blit_bgra_scaled_alpha(
                            pixels, w, h, rx, ry, rw, rh, &img.bgra, img.width, img.height,
                        );
                        *painted = true;
                    }
                }
                crate::nib::NibViewKind::Label
                | crate::nib::NibViewKind::TextField
                | crate::nib::NibViewKind::TextView => {
                    let txt = if !meta.title.is_empty() {
                        meta.title
                    } else {
                        TEXT_PLACEHOLDERS.lock().get(&view).cloned().unwrap_or_default()
                    };
                    if !txt.is_empty() {
                        let font_sz = if meta.font_size > 4.0 {
                            meta.font_size.clamp(9.5, 16.0)
                        } else {
                            12.0
                        };
                        let col = if is_sel {
                            [0xFF, 0xFF, 0xFF, 0xFF]
                        } else {
                            [0xEC, 0xEC, 0xF0, 0xFF]
                        };
                        let baseline = ry + ((rh as f64 + font_sz * 0.72) * 0.5) as i32;
                        darwin_gui::coretext::draw_text_bgra(
                            pixels, w, h, rx + 4, baseline, font_sz, col, &txt,
                        );
                        *painted = true;
                    }
                }
                crate::nib::NibViewKind::Container | crate::nib::NibViewKind::Panel => {}
            }
        }

        let mut kids = VIEW_SUBVIEWS.lock().get(&view).cloned().unwrap_or_default();
        if let Some(tf) = CELL_TEXT_FIELDS.lock().get(&view).copied().filter(|&p| p != 0) {
            if !kids.contains(&tf) {
                kids.push(tf);
            }
        }
        if let Some(iv) = CELL_IMAGE_VIEWS.lock().get(&view).copied().filter(|&p| p != 0) {
            if !kids.contains(&iv) {
                kids.push(iv);
            }
        }
        for k in kids {
            paint_node(
                pixels, w, h, k, rx, ry, rw, rh, false, is_sel, cg_ctx, ns_gctx, draw_sel,
                flipped_sel, visited, depth + 1, painted,
            );
        }
    }

    paint_node(
        pixels, w, h, cell_view, cell_x, cell_y, cell_w, cell_h, true, is_sel, cg_ctx, ns_gctx,
        draw_sel, flipped_sel, &mut visited, 0, &mut painted,
    );
    painted
}
