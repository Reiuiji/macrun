use super::*;

pub fn close_dropdown(notify_did_close: fn(usize)) {
    close_dropdowns_from(0, notify_did_close);
}

pub fn open_dropdown(
    owner_nswin: usize,
    owner_win_id: u64,
    top_index: usize,
    slot: &TopMenuSlot,
    notify_will_open: fn(usize),
    notify_did_close: fn(usize),
) {
    close_dropdown(notify_did_close);
    if slot.submenu_ptr == 0 {
        return;
    }
    // Notify Cocoa menu delegate BEFORE building rows so Qt populates & validates items.
    notify_will_open(slot.submenu_ptr);
    let (rows, popup_w, popup_h) = build_dropdown_rows(slot.submenu_ptr);
    if rows.is_empty() {
        notify_did_close(slot.submenu_ptr);
        return;
    }
    let (sw, sh) = x11_backend::screen_dimensions();
    let (rx, ry) = x11_backend::get_window_root_pos(owner_win_id).unwrap_or((100, 100));
    let px = (rx + slot.x0).clamp(0, (sw as i32 - popup_w as i32).max(0));
    let py = (ry + MENU_BAR_HEIGHT as i32).clamp(0, (sh as i32 - popup_h as i32).max(0));
    let popup_win_id = x11_backend::create_window_ex(
        px,
        py,
        popup_w,
        popup_h,
        "macrun-menu",
        true,
        0,
    );
    if popup_win_id == 0 {
        notify_did_close(slot.submenu_ptr);
        return;
    }
    let dd = OpenMenuDropdown {
        owner_nswin,
        owner_win_id,
        top_index,
        menu_ptr: slot.submenu_ptr,
        popup_win_id,
        popup_x: px,
        popup_y: py,
        popup_w,
        popup_h,
        hovered_row: None,
        rows,
    };
    *ACTIVE_DROPDOWNS.lock().unwrap() = vec![dd.clone()];
    x11_backend::set_popup_parent(popup_win_id, owner_win_id, slot.x0, MENU_BAR_HEIGHT as i32);
    x11_backend::show_window(popup_win_id);
    draw_dropdown(&dd);
    if let Some((w, _)) = x11_backend::window_content_size(owner_win_id) {
        draw_menubar_for_window(owner_win_id, w);
    }
}

pub fn has_active_dropdown() -> bool {
    !ACTIVE_DROPDOWNS.lock().unwrap().is_empty()
}

pub fn active_dropdown_win_id() -> Option<u64> {
    ACTIVE_DROPDOWNS.lock().unwrap().last().map(|d| d.popup_win_id)
}

pub fn open_context_menu(
    owner_nswin: usize,
    owner_win_id: u64,
    menu_ptr: usize,
    win_x: i32,
    win_y: i32,
    notify_will_open: fn(usize),
    notify_did_close: fn(usize),
) {
    close_dropdown(notify_did_close);
    if menu_ptr == 0 {
        return;
    }
    notify_will_open(menu_ptr);
    let (rows, popup_w, popup_h) = build_dropdown_rows_ex(menu_ptr, true);
    if rows.is_empty() {
        notify_did_close(menu_ptr);
        return;
    }
    let (sw, sh) = x11_backend::screen_dimensions();
    let (rx, ry) = x11_backend::get_window_root_pos(owner_win_id).unwrap_or((100, 100));
    let top_inset = x11_backend::window_top_inset(owner_win_id) as i32;
    let px = (rx + win_x).clamp(0, (sw as i32 - popup_w as i32).max(0));
    let py = (ry + top_inset + win_y).clamp(0, (sh as i32 - popup_h as i32).max(0));
    let popup_win_id = x11_backend::create_window_ex(
        px,
        py,
        popup_w,
        popup_h,
        "macrun-menu",
        true,
        0,
    );
    if popup_win_id == 0 {
        notify_did_close(menu_ptr);
        return;
    }
    let dd = OpenMenuDropdown {
        owner_nswin,
        owner_win_id,
        top_index: usize::MAX,
        menu_ptr,
        popup_win_id,
        popup_x: px,
        popup_y: py,
        popup_w,
        popup_h,
        hovered_row: None,
        rows,
    };
    *ACTIVE_DROPDOWNS.lock().unwrap() = vec![dd.clone()];
    x11_backend::set_popup_parent(popup_win_id, owner_win_id, win_x, top_inset + win_y);
    x11_backend::show_window(popup_win_id);
    draw_dropdown(&dd);
}

pub(super) fn open_submenu_for_level(
    parent_level: usize,
    parent: &OpenMenuDropdown,
    row: &DropdownRow,
    notify_will_open: fn(usize),
    notify_did_close: fn(usize),
) {
    if !row.enabled || row.submenu == 0 {
        return;
    }
    let already_open = {
        let g = ACTIVE_DROPDOWNS.lock().unwrap();
        g.get(parent_level + 1)
            .is_some_and(|child| child.menu_ptr == row.submenu)
    };
    if already_open {
        return;
    }
    close_dropdowns_from(parent_level + 1, notify_did_close);
    notify_will_open(row.submenu);
    let (rows, popup_w, popup_h) = build_dropdown_rows(row.submenu);
    if rows.is_empty() {
        notify_did_close(row.submenu);
        return;
    }
    let (sw, sh) = x11_backend::screen_dimensions();
    let right_x = parent.popup_x + parent.popup_w as i32 - 2;
    let raw_px = if right_x + popup_w as i32 > sw as i32 && parent.popup_x >= popup_w as i32 - 2 {
        parent.popup_x - popup_w as i32 + 2
    } else {
        right_x
    };
    let raw_py = parent.popup_y + row.y_top - 5;
    let px = raw_px.clamp(0, (sw as i32 - popup_w as i32).max(0));
    let py = raw_py.clamp(0, (sh as i32 - popup_h as i32).max(0));
    let popup_win_id = x11_backend::create_window_ex(
        px,
        py,
        popup_w,
        popup_h,
        "macrun-menu",
        true,
        0,
    );
    if popup_win_id == 0 {
        notify_did_close(row.submenu);
        return;
    }
    let dd = OpenMenuDropdown {
        owner_nswin: parent.owner_nswin,
        owner_win_id: parent.owner_win_id,
        top_index: parent.top_index,
        menu_ptr: row.submenu,
        popup_win_id,
        popup_x: px,
        popup_y: py,
        popup_w,
        popup_h,
        hovered_row: None,
        rows,
    };
    {
        let mut g = ACTIVE_DROPDOWNS.lock().unwrap();
        if g.len() > parent_level + 1 {
            g.truncate(parent_level + 1);
        }
        g.push(dd.clone());
    }
    x11_backend::set_popup_parent(
        popup_win_id,
        parent.popup_win_id,
        parent.popup_w as i32 - 2,
        row.y_top - 5,
    );
    x11_backend::show_window(popup_win_id);
    draw_dropdown(&dd);
}

pub fn handle_x11_event(
    ev: &x11_backend::X11Event,
    find_nswin: fn(u64) -> Option<usize>,
    notify_will_open: fn(usize),
    notify_did_close: fn(usize),
) -> MenuEventAction {
    let stack = ACTIVE_DROPDOWNS.lock().unwrap().clone();
    match ev {
        x11_backend::X11Event::Expose { win_id } => {
            if let Some(dd) = stack.iter().find(|d| d.popup_win_id == *win_id) {
                draw_dropdown(dd);
                return MenuEventAction::Consumed;
            }
            if has_menubar(*win_id) {
                if let Some((w, _)) = x11_backend::window_content_size(*win_id) {
                    draw_menubar_for_window(*win_id, w);
                }
            }
            MenuEventAction::PassThrough
        }
        x11_backend::X11Event::Resize { win_id, width, .. } => {
            if has_menubar(*win_id) {
                draw_menubar_for_window(*win_id, *width);
            }
            MenuEventAction::PassThrough
        }
        x11_backend::X11Event::KeyDown {
            win_id, keysym, ..
        } => {
            if stack.iter().any(|d| d.popup_win_id == *win_id) {
                if *keysym == 0xff1b {
                    close_dropdown(notify_did_close);
                }
                return MenuEventAction::Consumed;
            }
            MenuEventAction::PassThrough
        }
        x11_backend::X11Event::KeyUp { win_id, .. } => {
            if stack.iter().any(|d| d.popup_win_id == *win_id) {
                MenuEventAction::Consumed
            } else {
                MenuEventAction::PassThrough
            }
        }
        x11_backend::X11Event::MouseMove { win_id, x, y, .. } => {
            if let Some(level) = stack.iter().position(|d| d.popup_win_id == *win_id) {
                let row_idx = stack[level]
                    .rows
                    .iter()
                    .position(|r| !r.is_separator && *y >= r.y_top && *y < r.y_bottom);
                if stack[level].hovered_row != row_idx {
                    let updated_dd = {
                        let mut g = ACTIVE_DROPDOWNS.lock().unwrap();
                        if let Some(cur) = g.get_mut(level) {
                            cur.hovered_row = row_idx;
                            Some(cur.clone())
                        } else {
                            None
                        }
                    };
                    if let Some(ref snap) = updated_dd {
                        draw_dropdown(snap);
                    }
                    if let Some(idx) = row_idx {
                        if let Some(row) = stack[level].rows.get(idx) {
                            if row.enabled && row.submenu != 0 {
                                open_submenu_for_level(
                                    level,
                                    &stack[level],
                                    row,
                                    notify_will_open,
                                    notify_did_close,
                                );
                            } else {
                                close_dropdowns_from(level + 1, notify_did_close);
                            }
                        }
                    } else {
                        close_dropdowns_from(level + 1, notify_did_close);
                    }
                }
                return MenuEventAction::Consumed;
            }
            if !has_menubar(*win_id) {
                return MenuEventAction::PassThrough;
            }
            if *y < MENU_BAR_HEIGHT as i32 {
                let slots = compute_top_bar_items();
                let hit = slots.iter().position(|s| *x >= s.x0 && *x < s.x1);
                let prev = *TOP_BAR_HOVER.lock().unwrap();
                let next = hit.map(|i| (*win_id, i));
                if prev != next {
                    *TOP_BAR_HOVER.lock().unwrap() = next;
                    if let Some((w, _)) = x11_backend::window_content_size(*win_id) {
                        draw_menubar_for_window(*win_id, w);
                    }
                }
                if let (Some(idx), Some(dd)) = (hit, stack.first()) {
                    if dd.owner_win_id == *win_id && dd.top_index != idx {
                        if let Some(nswin) = find_nswin(*win_id) {
                            open_dropdown(
                                nswin,
                                *win_id,
                                idx,
                                &slots[idx],
                                notify_will_open,
                                notify_did_close,
                            );
                        }
                    }
                }
                return MenuEventAction::Consumed;
            }
            if TOP_BAR_HOVER
                .lock()
                .unwrap()
                .is_some_and(|(wid, _)| wid == *win_id)
            {
                *TOP_BAR_HOVER.lock().unwrap() = None;
                if let Some((w, _)) = x11_backend::window_content_size(*win_id) {
                    draw_menubar_for_window(*win_id, w);
                }
            }
            MenuEventAction::ForwardAdjustedY {
                y: *y - MENU_BAR_HEIGHT as i32,
            }
        }
        x11_backend::X11Event::MouseDown { win_id, x, y, .. } => {
            if let Some(level) = stack.iter().position(|d| d.popup_win_id == *win_id) {
                let clicked_row = stack[level]
                    .rows
                    .iter()
                    .find(|r| !r.is_separator && *y >= r.y_top && *y < r.y_bottom);
                if let Some(row) = clicked_row {
                    if row.enabled {
                        if row.submenu != 0 {
                            open_submenu_for_level(
                                level,
                                &stack[level],
                                row,
                                notify_will_open,
                                notify_did_close,
                            );
                        } else {
                            let item_ptr = row.item_ptr;
                            let target = row.target;
                            let action = row.action;
                            close_dropdown(notify_did_close);
                            return MenuEventAction::InvokeItem {
                                item_ptr,
                                target,
                                action,
                            };
                        }
                    }
                } else {
                    close_dropdown(notify_did_close);
                }
                return MenuEventAction::Consumed;
            }
            if has_menubar(*win_id) && *y < MENU_BAR_HEIGHT as i32 {
                let slots = compute_top_bar_items();
                if let Some(idx) = slots.iter().position(|s| *x >= s.x0 && *x < s.x1) {
                    if stack
                        .first()
                        .is_some_and(|dd| dd.owner_win_id == *win_id && dd.top_index == idx)
                    {
                        close_dropdown(notify_did_close);
                    } else if let Some(nswin) = find_nswin(*win_id) {
                        open_dropdown(
                            nswin,
                            *win_id,
                            idx,
                            &slots[idx],
                            notify_will_open,
                            notify_did_close,
                        );
                    }
                } else if !stack.is_empty() {
                    close_dropdown(notify_did_close);
                }
                return MenuEventAction::Consumed;
            }
            if !stack.is_empty() {
                close_dropdown(notify_did_close);
            }
            if has_menubar(*win_id) {
                MenuEventAction::ForwardAdjustedY {
                    y: *y - MENU_BAR_HEIGHT as i32,
                }
            } else {
                MenuEventAction::PassThrough
            }
        }
        x11_backend::X11Event::MouseUp { win_id, y, .. }
        | x11_backend::X11Event::Scroll { win_id, y, .. } => {
            if stack.iter().any(|d| d.popup_win_id == *win_id) {
                return MenuEventAction::Consumed;
            }
            if has_menubar(*win_id) {
                if *y < MENU_BAR_HEIGHT as i32 {
                    return MenuEventAction::Consumed;
                }
                return MenuEventAction::ForwardAdjustedY {
                    y: *y - MENU_BAR_HEIGHT as i32,
                };
            }
            MenuEventAction::PassThrough
        }
        _ => MenuEventAction::PassThrough,
    }
}
