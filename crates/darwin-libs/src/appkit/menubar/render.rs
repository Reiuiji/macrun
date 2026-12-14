use super::*;

pub(super) fn app_display_name() -> String {
    let exe = crate::get_executable_path();
    let stem = std::path::Path::new(&exe)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Application")
        .trim();
    if stem.is_empty() {
        "Application".to_string()
    } else {
        stem.to_string()
    }
}

/// Compute clickable top-level menu bar slots from `MAIN_MENU`.
pub fn compute_top_bar_items() -> Vec<TopMenuSlot> {
    let main_ptr = main_menu();
    if main_ptr == 0 {
        return Vec::new();
    }
    let item_ptrs = menu_items(main_ptr);
    if item_ptrs.is_empty() {
        return Vec::new();
    }

    let snapshot: Vec<(usize, String, usize, String, bool, bool)> = {
        let ig = MENU_ITEMS.lock();
        let mg = MENUS.lock();
        let imap = &*ig;
        item_ptrs
            .into_iter()
            .filter_map(|p| {
                let it = imap.get(&p)?;
                let sub_title = if it.submenu != 0 {
                    mg.get(&it.submenu)
                        .map(|s| s.title.clone())
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                Some((
                    p,
                    it.title.clone(),
                    it.submenu,
                    sub_title,
                    it.hidden,
                    it.is_separator,
                ))
            })
            .collect()
    };

    let mut slots = Vec::new();
    let mut x = 6i32;
    let mut app_name_used = false;
    for (idx, (_item_ptr, item_title, sub_ptr, sub_title, hidden, is_sep)) in
        snapshot.into_iter().enumerate()
    {
        if hidden || is_sep {
            continue;
        }
        let raw_title = if !sub_title.is_empty() {
            sub_title
        } else {
            item_title
        };
        let mut clean = raw_title.replace('&', "");
        if idx == 0
            && (clean.is_empty()
                || clean == "Apple"
                || clean == "NSApplication"
                || clean == "Application")
        {
            clean = app_display_name();
            app_name_used = true;
        } else if idx == 0 && !app_name_used && clean.len() <= 2 {
            clean = app_display_name();
            app_name_used = true;
        }
        if clean.is_empty() {
            continue;
        }
        let tw = coretext::measure_text_px(13.0, &clean).max(20);
        let pad_x = 11i32;
        let slot_w = tw + pad_x * 2;
        slots.push(TopMenuSlot {
            x0: x,
            x1: x + slot_w,
            title: clean,
            submenu_ptr: sub_ptr,
        });
        x += slot_w + 2;
    }
    slots
}

pub(super) fn fill_rect_bgra(
    buf: &mut [u8],
    buf_w: usize,
    buf_h: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    bgra: [u8; 4],
) {
    let x0 = x.max(0) as usize;
    let y0 = y.max(0) as usize;
    let x1 = (x + w).min(buf_w as i32).max(0) as usize;
    let y1 = (y + h).min(buf_h as i32).max(0) as usize;
    for py in y0..y1 {
        let row = py * buf_w * 4;
        for px in x0..x1 {
            let off = row + px * 4;
            buf[off..off + 4].copy_from_slice(&bgra);
        }
    }
}

pub fn draw_menubar_for_window(win_id: u64, width: u32) {
    if !has_menubar(win_id) || width == 0 {
        return;
    }
    let w = width as usize;
    let h = MENU_BAR_HEIGHT as usize;
    let mut pixels = vec![0u8; w * h * 4];
    // Dark bar #262626 -> BGRA [0x26, 0x26, 0x26, 0xff]
    fill_rect_bgra(&mut pixels, w, h, 0, 0, w as i32, h as i32, [0x26, 0x26, 0x26, 0xff]);
    // 1px bottom divider #3f3f3f
    fill_rect_bgra(
        &mut pixels,
        w,
        h,
        0,
        h as i32 - 1,
        w as i32,
        1,
        [0x3f, 0x3f, 0x3f, 0xff],
    );

    let open_idx = {
        let g = ACTIVE_DROPDOWNS.lock().unwrap();
        g.first()
            .filter(|d| d.owner_win_id == win_id)
            .map(|d| d.top_index)
    };
    let hover_idx = {
        let g = TOP_BAR_HOVER.lock().unwrap();
        g.and_then(|(wid, idx)| if wid == win_id { Some(idx) } else { None })
    };

    let slots = compute_top_bar_items();
    for (idx, slot) in slots.iter().enumerate() {
        if slot.x0 >= w as i32 {
            break;
        }
        if open_idx == Some(idx) {
            fill_rect_bgra(
                &mut pixels,
                w,
                h,
                slot.x0,
                2,
                slot.x1 - slot.x0,
                h as i32 - 5,
                [0xb3, 0x64, 0x2d, 0xff], // #2d64b3 highlight in BGRA
            );
        } else if hover_idx == Some(idx) {
            fill_rect_bgra(
                &mut pixels,
                w,
                h,
                slot.x0,
                2,
                slot.x1 - slot.x0,
                h as i32 - 5,
                [0x3a, 0x3a, 0x3a, 0xff],
            );
        }
        coretext::draw_text_bgra(
            &mut pixels,
            w,
            h,
            slot.x0 + 11,
            17,
            13.0,
            [0xea, 0xea, 0xea, 0xff],
            &slot.title,
        );
    }

    x11_backend::present_bgra_region(
        win_id,
        0,
        0,
        width,
        MENU_BAR_HEIGHT,
        width * 4,
        pixels.as_mut_ptr(),
    );
}

pub(super) fn format_shortcut(key: &str, mods: usize) -> String {
    if key.is_empty() {
        return String::new();
    }
    let mut s = String::new();
    if (mods & (1 << 18)) != 0 {
        s.push('^');
    }
    if (mods & (1 << 19)) != 0 {
        s.push_str("Alt+");
    }
    if (mods & (1 << 17)) != 0 {
        s.push_str("Shift+");
    }
    if (mods & (1 << 20)) != 0 || mods == 0 {
        s.push_str("Cmd+");
    }
    let disp = if key == "\r" {
        "Return".to_string()
    } else if key == "\x1b" {
        "Esc".to_string()
    } else if key == "\t" {
        "Tab".to_string()
    } else {
        key.to_ascii_uppercase()
    };
    s.push_str(&disp);
    s
}

pub(super) fn build_dropdown_rows(menu_ptr: usize) -> (Vec<DropdownRow>, u32, u32) {
    build_dropdown_rows_ex(menu_ptr, false)
}

pub(super) fn build_dropdown_rows_ex(menu_ptr: usize, allow_actionless: bool) -> (Vec<DropdownRow>, u32, u32) {
    let item_ptrs = menu_items(menu_ptr);
    let raw_items: Vec<NsMenuItemData> = {
        let ig = MENU_ITEMS.lock();
        let imap = &*ig;
        item_ptrs
            .into_iter()
            .filter_map(|p| {
                let mut d = imap.get(&p)?.clone();
                // Carry pointer via tag? Better store tuple
                if d.hidden {
                    return None;
                }
                d.represented_object = p; // temporary carrier for item_ptr locally
                Some(d)
            })
            .collect()
    };

    // Filter empty non-action/non-submenu placeholder items, then collapse separators cleanly.
    let mut filtered = Vec::new();
    let mut prev_sep = true;
    for it in raw_items {
        if it.is_separator {
            if !prev_sep {
                filtered.push(it);
                prev_sep = true;
            }
        } else {
            let clean = it.title.replace('&', "");
            if clean.trim().is_empty() && it.action == 0 && it.submenu == 0 {
                continue;
            }
            filtered.push(it);
            prev_sep = false;
        }
    }
    if filtered.last().is_some_and(|it| it.is_separator) {
        filtered.pop();
    }

    let mut max_title_w = 100i32;
    let mut max_short_w = 0i32;
    let mut rows = Vec::with_capacity(filtered.len());
    let mut y = 5i32;

    for it in filtered {
        let item_ptr = it.represented_object;
        if it.is_separator {
            rows.push(DropdownRow {
                item_ptr,
                target: 0,
                action: 0,
                submenu: 0,
                y_top: y,
                y_bottom: y + 11,
                is_separator: true,
                enabled: false,
                checked: false,
                title: String::new(),
                shortcut: String::new(),
            });
            y += 11;
        } else {
            let clean_title = it.title.replace('&', "");
            let mut shortcut = if it.submenu != 0 {
                ">".to_string()
            } else {
                format_shortcut(&it.key_equivalent, it.key_equiv_modifiers)
            };
            if clean_title.is_empty() && shortcut.is_empty() {
                shortcut = String::new();
            }
            let tw = coretext::measure_text_px(13.0, &clean_title);
            let sw = if shortcut.is_empty() {
                0
            } else {
                coretext::measure_text_px(12.0, &shortcut) + 20
            };
            max_title_w = max_title_w.max(tw);
            max_short_w = max_short_w.max(sw);
            let row_h = 22i32;
            rows.push(DropdownRow {
                item_ptr,
                target: it.target,
                action: it.action,
                submenu: it.submenu,
                y_top: y,
                y_bottom: y + row_h,
                is_separator: false,
                enabled: it.enabled && (allow_actionless || it.action != 0 || it.submenu != 0),
                checked: it.state > 0,
                title: clean_title,
                shortcut,
            });
            y += row_h;
        }
    }

    let width = (24 + max_title_w + max_short_w + 18).clamp(180, 480) as u32;
    let height = (y + 5).max(28) as u32;
    (rows, width, height)
}

pub(super) fn put_pixel_bgra(buf: &mut [u8], buf_w: usize, buf_h: usize, x: i32, y: i32, bgra: [u8; 4]) {
    if x >= 0 && y >= 0 && (x as usize) < buf_w && (y as usize) < buf_h {
        let off = (y as usize * buf_w + x as usize) * 4;
        buf[off..off + 4].copy_from_slice(&bgra);
    }
}

pub(super) fn draw_line_2px_bgra(
    buf: &mut [u8],
    buf_w: usize,
    buf_h: usize,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    bgra: [u8; 4],
) {
    let steps = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
    for i in 0..=steps {
        let px = x0 + ((x1 - x0) * i + steps / 2) / steps;
        let py = y0 + ((y1 - y0) * i + steps / 2) / steps;
        put_pixel_bgra(buf, buf_w, buf_h, px, py, bgra);
        put_pixel_bgra(buf, buf_w, buf_h, px, py + 1, bgra);
    }
}

pub(super) fn draw_checkmark_bgra(
    buf: &mut [u8],
    buf_w: usize,
    buf_h: usize,
    x: i32,
    cy: i32,
    bgra: [u8; 4],
) {
    draw_line_2px_bgra(buf, buf_w, buf_h, x + 1, cy, x + 4, cy + 3, bgra);
    draw_line_2px_bgra(buf, buf_w, buf_h, x + 4, cy + 3, x + 10, cy - 4, bgra);
}

pub(super) fn draw_dropdown(d: &OpenMenuDropdown) {
    let w = d.popup_w as usize;
    let h = d.popup_h as usize;
    if w == 0 || h == 0 {
        return;
    }
    let mut pixels = vec![0u8; w * h * 4];
    fill_rect_bgra(&mut pixels, w, h, 0, 0, w as i32, h as i32, [0x2b, 0x2b, 0x2b, 0xff]);
    // Subtle 1px border #525252
    fill_rect_bgra(&mut pixels, w, h, 0, 0, w as i32, 1, [0x52, 0x52, 0x52, 0xff]);
    fill_rect_bgra(
        &mut pixels,
        w,
        h,
        0,
        h as i32 - 1,
        w as i32,
        1,
        [0x52, 0x52, 0x52, 0xff],
    );
    fill_rect_bgra(&mut pixels, w, h, 0, 0, 1, h as i32, [0x52, 0x52, 0x52, 0xff]);
    fill_rect_bgra(
        &mut pixels,
        w,
        h,
        w as i32 - 1,
        0,
        1,
        h as i32,
        [0x52, 0x52, 0x52, 0xff],
    );

    for (idx, row) in d.rows.iter().enumerate() {
        if row.is_separator {
            let cy = (row.y_top + row.y_bottom) / 2;
            fill_rect_bgra(
                &mut pixels,
                w,
                h,
                12,
                cy,
                w as i32 - 24,
                1,
                [0x58, 0x58, 0x58, 0xff],
            );
            continue;
        }
        let is_hov = d.hovered_row == Some(idx) && row.enabled;
        if is_hov {
            fill_rect_bgra(
                &mut pixels,
                w,
                h,
                4,
                row.y_top + 1,
                w as i32 - 8,
                row.y_bottom - row.y_top - 2,
                [0xb3, 0x64, 0x2d, 0xff],
            );
        }
        let text_rgba = if !row.enabled {
            [0x7a, 0x7a, 0x7a, 0xff]
        } else {
            [0xf2, 0xf2, 0xf2, 0xff]
        };
        let baseline = row.y_top + 15;
        if row.checked {
            draw_checkmark_bgra(&mut pixels, w, h, 7, row.y_top + 11, text_rgba);
        }
        coretext::draw_text_bgra(&mut pixels, w, h, 22, baseline, 13.0, text_rgba, &row.title);
        if !row.shortcut.is_empty() {
            let sw = coretext::measure_text_px(12.0, &row.shortcut);
            let sx = (w as i32 - sw - 12).max(24);
            let sc_rgba = if is_hov {
                [0xea, 0xea, 0xea, 0xff]
            } else if row.enabled {
                [0xa8, 0xa8, 0xa8, 0xff]
            } else {
                [0x66, 0x66, 0x66, 0xff]
            };
            coretext::draw_text_bgra(&mut pixels, w, h, sx, baseline, 12.0, sc_rgba, &row.shortcut);
        }
    }

    x11_backend::present_bgra_region(
        d.popup_win_id,
        0,
        0,
        d.popup_w,
        d.popup_h,
        d.popup_w * 4,
        pixels.as_mut_ptr(),
    );
}

pub(super) fn close_dropdowns_from(start_level: usize, notify_did_close: fn(usize)) {
    let (closed, owner_win_id) = {
        let mut g = ACTIVE_DROPDOWNS.lock().unwrap();
        if start_level >= g.len() {
            return;
        }
        let owner = g.first().map(|d| d.owner_win_id).unwrap_or(0);
        let drained: Vec<OpenMenuDropdown> = g.drain(start_level..).collect();
        (drained, owner)
    };
    for d in closed.into_iter().rev() {
        x11_backend::destroy_window(d.popup_win_id);
        notify_did_close(d.menu_ptr);
    }
    if start_level == 0 && owner_win_id != 0 {
        if let Some((w, _)) = x11_backend::window_content_size(owner_win_id) {
            draw_menubar_for_window(owner_win_id, w);
        }
    }
}
