use crate::objc::*;

pub(in crate::objc) fn fill_rect_bgra(
    buf: &mut [u8],
    bw: usize,
    bh: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    bgra: [u8; 4],
) {
    let x0 = x.max(0) as usize;
    let y0 = y.max(0) as usize;
    let x1 = (x + w).min(bw as i32).max(0) as usize;
    let y1 = (y + h).min(bh as i32).max(0) as usize;
    for py in y0..y1 {
        let row = py * bw * 4;
        for px in x0..x1 {
            let i = row + px * 4;
            buf[i..i + 4].copy_from_slice(&bgra);
        }
    }
}

pub(in crate::objc) fn stroke_rect_bgra(
    buf: &mut [u8],
    bw: usize,
    bh: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    bgra: [u8; 4],
) {
    fill_rect_bgra(buf, bw, bh, x, y, w, 1, bgra);
    fill_rect_bgra(buf, bw, bh, x, y + h - 1, w, 1, bgra);
    fill_rect_bgra(buf, bw, bh, x, y, 1, h, bgra);
    fill_rect_bgra(buf, bw, bh, x + w - 1, y, 1, h, bgra);
}

pub(in crate::objc) fn collect_live_controls_for_window(nswin: usize, win_w: f64, win_h: f64) -> Vec<NibControlEntry> {
    let root_cv = WINDOW_VIEWS.lock().get(&nswin).copied()
        .unwrap_or(0);
    if root_cv == 0 {
        return NIB_WINDOW_CONTROLS.lock().get(&nswin).cloned()
            .unwrap_or_default();
    }

    // Snapshot needed maps briefly to avoid holding multiple locks while recursing.
    let subviews_map = VIEW_SUBVIEWS.lock().clone();
    let frames_map = WINDOW_FRAMES.lock().clone();
    let hidden_map = VIEW_HIDDEN.lock().clone();
    let meta_map = NIB_VIEW_META.lock().clone();
    let divider_map = SPLIT_DIVIDER_POS.lock().clone();

    let mut out = Vec::new();
    #[allow(clippy::too_many_arguments)]
    fn walk(
        view: usize,
        ox: f64,
        oy: f64,
        sx: f64,
        sy: f64,
        parent_w: f64,
        parent_h: f64,
        parent_flipped: bool,
        subviews_map: &HashMap<usize, Vec<usize>>,
        frames_map: &HashMap<usize, darwin_gui::coregraphics::CGRect>,
        hidden_map: &HashMap<usize, bool>,
        meta_map: &HashMap<usize, NibViewMeta>,
        divider_map: &HashMap<(usize, isize), f64>,
        out: &mut Vec<NibControlEntry>,
        visited: &mut HashSet<usize>,
        depth: usize,
    ) {
        if depth > 28 || !visited.insert(view) {
            return;
        }
        if hidden_map.get(&view).copied().unwrap_or(false) {
            return;
        }
        let rect = frames_map.get(&view).copied().unwrap_or(
            darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                size: darwin_gui::coregraphics::CGSize {
                    width: parent_w,
                    height: parent_h,
                },
            },
        );
        let is_table_doc = meta_map.get(&view).is_some_and(|m| {
            m.class_name.contains("OutlineView") || m.class_name.contains("TableView")
        });
        let is_full_width_chrome = meta_map.get(&view).is_some_and(|m| {
            m.class_name == "QLabBackgroundView"
                || m.class_name == "InspectorContainerView"
                || m.class_name.contains("TabBarView")
                || m.class_name.contains("SplitView")
        });
        let raw_w = if is_table_doc && parent_w > 20.0 {
            parent_w / sx.max(0.01)
        } else if is_full_width_chrome
            && rect.origin.x.abs() < 1.0
            && rect.size.width > 200.0
            && parent_w > rect.size.width
            && (parent_w - rect.size.width) <= 24.0
        {
            parent_w / sx.max(0.01)
        } else if rect.size.width > 0.0 {
            rect.size.width
        } else {
            parent_w
        };
        let raw_h = if is_table_doc && parent_h > 20.0 {
            parent_h / sy.max(0.01)
        } else if rect.size.height > 0.0 {
            rect.size.height
        } else {
            parent_h
        };

        // Fit oversized dynamically-inserted nib subtrees horizontally, but never squish vertically:
        // keep 1:1 vertical scale and top-align oversized containers so top decks/toolbars/headers
        // never compress or overlap when the window is tiled or resized shorter.
        let (local_sx, local_sy) = if depth > 0 && parent_w > 40.0 && parent_h > 40.0 {
            let fx = if raw_w * sx > parent_w * 1.05 {
                parent_w / raw_w
            } else {
                sx
            };
            (fx, sy)
        } else {
            (sx, sy)
        };

        let ax = ox + rect.origin.x * sx;
        let ay = if is_table_doc && raw_h >= parent_h - 1.0 {
            oy
        } else if depth > 0 && !parent_flipped && parent_h > 40.0 && raw_h * local_sy > parent_h * 1.05 {
            oy + parent_h - raw_h * local_sy
        } else if parent_flipped {
            oy + parent_h - (rect.origin.y * sy + raw_h * local_sy)
        } else {
            oy + rect.origin.y * sy
        };
        let aw = raw_w * local_sx;
        let ah = raw_h * local_sy;

        let is_flipped = {
            let sel = sel_register_name(c"isFlipped".as_ptr());
            let imp = resolve_macho_imp(view as *mut c_void, sel);
            if imp != 0 {
                let f: extern "C" fn(*mut c_void, *const c_char) -> u8 =
                    unsafe { core::mem::transmute(imp) };
                f(view as *mut c_void, sel) != 0
            } else {
                meta_map.get(&view).is_some_and(|m| {
                    m.class_name.contains("SplitView")
                        || m.class_name.contains("ClipView")
                        || m.class_name.contains("TableView")
                        || m.class_name.contains("OutlineView")
                })
            }
        };

        if let Some(meta) = meta_map.get(&view) {
            let has_custom_draw =
                resolve_macho_imp(view as *mut c_void, sel_register_name(c"drawRect:".as_ptr()))
                    != 0;
            if meta.kind != crate::nib::NibViewKind::Container || has_custom_draw {
                out.push(NibControlEntry {
                    view,
                    kind: meta.kind,
                    class_name: meta.class_name.clone(),
                    title: meta.title.clone(),
                    image_name: meta.image_name.clone(),
                    bordered: meta.bordered,
                    is_default: meta.is_default,
                    segments: meta.segments.clone(),
                    columns: meta.columns.clone(),
                    x: ax,
                    y: ay,
                    w: aw,
                    h: ah,
                    font_size: meta.font_size,
                    alignment: meta.alignment,
                    action: meta.action,
                    target: meta.target,
                });
            }
        } else {
            let has_custom_draw =
                resolve_macho_imp(view as *mut c_void, sel_register_name(c"drawRect:".as_ptr()))
                    != 0;
            let has_display_layer = resolve_macho_imp(
                view as *mut c_void,
                sel_register_name(c"displayLayer:".as_ptr()),
            ) != 0;
            if has_custom_draw && !has_display_layer {
                let has_gl = VIEW_GL_CONTEXTS
                    .lock()
                    .get(&view)
                    .is_some_and(|v| !v.is_empty());
                let is_metal = VIEW_LAYERS
                    .lock()
                    .get(&view)
                    .copied()
                    .is_some_and(|l| METAL_LAYERS.lock().contains_key(&l));
                if !has_gl && !is_metal {
                    let cls_ptr = object_get_class_name(view as *const *const ObjcClass);
                    let class_name = if !cls_ptr.is_null() {
                        unsafe { CStr::from_ptr(cls_ptr) }
                            .to_str()
                            .unwrap_or("NSView")
                            .to_string()
                    } else {
                        "NSView".to_string()
                    };
                    out.push(NibControlEntry {
                        view,
                        kind: crate::nib::NibViewKind::Container,
                        class_name,
                        title: String::new(),
                        image_name: String::new(),
                        bordered: false,
                        is_default: false,
                        segments: Vec::new(),
                        columns: Vec::new(),
                        x: ax,
                        y: ay,
                        w: aw,
                        h: ah,
                        font_size: 13.0,
                        alignment: 0,
                        action: 0,
                        target: 0,
                    });
                }
            }
        }

        if let Some(children) = subviews_map.get(&view) {
            // If a SplitView has multiple visible arranged subviews that all start at (0,0),
            // stack them cleanly top-to-bottom so the Deck and Cue List don't overlap.
            let is_split = meta_map
                .get(&view)
                .is_some_and(|m| m.class_name.contains("SplitView"));
            let is_tab_bar = meta_map
                .get(&view)
                .is_some_and(|m| m.class_name.contains("TabBarView"));
            let is_vert_split = meta_map
                .get(&view)
                .is_some_and(|m| m.is_vertical);
            let visible_children: Vec<usize> = children
                .iter()
                .copied()
                .filter(|c| !hidden_map.get(c).copied().unwrap_or(false))
                .collect();
            let div0 = divider_map.get(&(view, 0)).copied();
            let div1 = divider_map.get(&(view, 1)).copied();
            if is_tab_bar && !visible_children.is_empty() {
                // Lay out TabBarView tabs horizontally, vertically centered inside TabBarView.
                // If the first child is a small action button (e.g. QLab's "Pop Out Inspector Window"),
                // reserve a compact left slot for it and distribute the remaining width evenly across the tabs.
                let has_leading_btn = visible_children.len() >= 2
                    && meta_map
                        .get(&visible_children[0])
                        .is_some_and(|m| m.kind == crate::nib::NibViewKind::Button);
                let pop_w = if has_leading_btn { 34.0 } else { 0.0 };
                let tabs_slice = if has_leading_btn {
                    let ch0 = visible_children[0];
                    let prev_len = out.len();
                    walk(
                        ch0,
                        ax,
                        ay,
                        local_sx,
                        local_sy,
                        pop_w,
                        ah,
                        false,
                        subviews_map,
                        frames_map,
                        hidden_map,
                        meta_map,
                        divider_map,
                        out,
                        visited,
                        depth + 1,
                    );
                    for entry in &mut out[prev_len..] {
                        entry.x = ax;
                        entry.w = pop_w;
                        entry.y = ay;
                        entry.h = ah;
                    }
                    &visible_children[1..]
                } else {
                    &visible_children[..]
                };
                let n = tabs_slice.len().max(1);
                let avail_w = (aw - pop_w).max(60.0);
                let tab_w = if n == 1 { avail_w } else { (avail_w / (n as f64)).max(60.0) };
                for (ti, &ch) in tabs_slice.iter().enumerate() {
                    let prev_len = out.len();
                    let tab_x = ax + pop_w + (ti as f64) * tab_w;
                    walk(
                        ch,
                        tab_x,
                        ay,
                        local_sx,
                        local_sy,
                        tab_w,
                        ah,
                        false,
                        subviews_map,
                        frames_map,
                        hidden_map,
                        meta_map,
                        divider_map,
                        out,
                        visited,
                        depth + 1,
                    );
                    for entry in &mut out[prev_len..] {
                        entry.x = tab_x;
                        entry.w = tab_w;
                        entry.y = ay;
                        entry.h = ah;
                    }
                }
                return;
            }
            // Lay out a container of multiple horizontal button-bar pill groups (e.g. QLab's 7 CueBars)
            // evenly across the window width so all 25 cue buttons fit cleanly without clipping.
            let is_btn_bar_group = |v: usize| -> usize {
                subviews_map.get(&v).map_or(0, |kids| {
                    let vis: Vec<usize> = kids
                        .iter()
                        .copied()
                        .filter(|k| !hidden_map.get(k).copied().unwrap_or(false))
                        .collect();
                    if !vis.is_empty()
                        && vis.iter().all(|k| {
                            meta_map
                                .get(k)
                                .is_some_and(|m| m.kind == crate::nib::NibViewKind::Button)
                        })
                    {
                        vis.len()
                    } else {
                        0
                    }
                })
            };
            let btn_groups: Vec<(usize, usize)> = visible_children
                .iter()
                .copied()
                .filter_map(|c| {
                    let cnt = is_btn_bar_group(c);
                    if cnt > 0 { Some((c, cnt)) } else { None }
                })
                .collect();
            if !is_split && !is_tab_bar && btn_groups.len() >= 4 {
                let total_btns: usize = btn_groups.iter().map(|(_, n)| *n).sum();
                let gap = 8.0;
                let margin = 14.0;
                let group_pad = (btn_groups.len() as f64) * 4.0 + (total_btns as f64);
                let avail = (aw - margin * 2.0 - gap * (btn_groups.len().saturating_sub(1) as f64) - group_pad).max(200.0);
                let btn_w = (avail / (total_btns.max(1) as f64)).clamp(18.0, 28.0);
                let mut cur_x = ax + margin;
                for (grp_view, cnt) in btn_groups {
                    let gw = (cnt as f64) * btn_w + ((cnt.saturating_sub(1)) as f64) * 1.0 + 4.0;
                    if let Some(kids) = subviews_map.get(&grp_view) {
                        let vis_kids: Vec<usize> = kids
                            .iter()
                            .copied()
                            .filter(|k| !hidden_map.get(k).copied().unwrap_or(false))
                            .collect();
                        let mut bx = cur_x + 2.0;
                        for ch in vis_kids {
                            let prev_len = out.len();
                            walk(
                                ch,
                                bx,
                                ay,
                                1.0,
                                1.0,
                                btn_w,
                                ah.clamp(22.0, 30.0),
                                false,
                                subviews_map,
                                frames_map,
                                hidden_map,
                                meta_map,
                                divider_map,
                                out,
                                visited,
                                depth + 1,
                            );
                            for entry in &mut out[prev_len..] {
                                entry.x = bx;
                                entry.w = btn_w;
                                entry.y = ay;
                                entry.h = ah.clamp(22.0, 30.0);
                            }
                            bx += btn_w + 1.0;
                        }
                    }
                    cur_x += gw + gap;
                }
                return;
            }
            // Lay out horizontal button bars (e.g. QLab's 7 CueBar pill groups) when sibling buttons
            // were added via `setSubviews:` / Auto Layout and all start at x == 0.
            let is_horiz_btn_bar = !is_split
                && !is_tab_bar
                && visible_children.len() >= 2
                && visible_children.iter().all(|c| {
                    meta_map
                        .get(c)
                        .is_some_and(|m| m.kind == crate::nib::NibViewKind::Button)
                        && frames_map.get(c).map(|r| r.origin.x.abs() < 1.0).unwrap_or(true)
                });
            if is_horiz_btn_bar {
                let mut cur_x = ax;
                let n = visible_children.len();
                let max_step = if aw > 20.0 {
                    ((aw - (n as f64)) / (n as f64)).max(15.0)
                } else {
                    22.0
                };
                for &ch in &visible_children {
                    let pref_w = frames_map
                        .get(&ch)
                        .map(|r| if r.size.width > 1.0 { r.size.width * local_sx } else { 22.0 })
                        .unwrap_or(22.0);
                    let bw = pref_w.min(max_step).clamp(15.0, 24.0);
                    walk(
                        ch,
                        cur_x,
                        ay,
                        local_sx,
                        local_sy,
                        bw,
                        ah,
                        false,
                        subviews_map,
                        frames_map,
                        hidden_map,
                        meta_map,
                        divider_map,
                        out,
                        visited,
                        depth + 1,
                    );
                    cur_x += bw + 1.0;
                }
                return;
            }
            if is_split && is_vert_split && visible_children.len() == 3 && (div0.is_some() || div1.is_some()) {
                let p0 = div0.unwrap_or(0.0).clamp(0.0, aw);
                let p1 = div1.unwrap_or(aw).clamp(p0, aw);
                let panes = [(0, 0.0, p0), (1, p0, p1 - p0), (2, p1, aw - p1)];
                for (pi, px, pw) in panes {
                    if pw > 8.0 {
                        let ch = visible_children[pi];
                        let ch_raw_w = frames_map.get(&ch).map(|r| r.size.width).unwrap_or(pw).max(1.0);
                        let ch_sx = if ch_raw_w > pw * 1.05 { pw / ch_raw_w } else { local_sx };
                        walk(
                            ch, ax + px, ay, ch_sx, local_sy, pw, ah, false,
                            subviews_map, frames_map, hidden_map, meta_map, divider_map,
                            out, visited, depth + 1,
                        );
                    }
                }
            } else if is_split && is_vert_split && visible_children.len() == 2 && div0.is_some() {
                let pos = div0.unwrap();
                let left_w = pos.clamp(0.0, aw);
                let right_w = (aw - left_w).max(0.0);
                if left_w > 8.0 {
                    let ch = visible_children[0];
                    let ch_raw_w = frames_map.get(&ch).map(|r| r.size.width).unwrap_or(left_w).max(1.0);
                    let ch_sx = if ch_raw_w > left_w * 1.05 { left_w / ch_raw_w } else { local_sx };
                    walk(
                        ch, ax, ay, ch_sx, local_sy, left_w, ah, false,
                        subviews_map, frames_map, hidden_map, meta_map, divider_map,
                        out, visited, depth + 1,
                    );
                }
                if right_w > 8.0 {
                    let ch = visible_children[1];
                    let ch_raw_w = frames_map.get(&ch).map(|r| r.size.width).unwrap_or(right_w).max(1.0);
                    let ch_sx = if ch_raw_w > right_w * 1.05 { right_w / ch_raw_w } else { local_sx };
                    walk(
                        ch, ax + left_w, ay, ch_sx, local_sy, right_w, ah, false,
                        subviews_map, frames_map, hidden_map, meta_map, divider_map,
                        out, visited, depth + 1,
                    );
                }
            } else {
                let overlap_at_zero = is_split
                    && visible_children.len() > 1
                    && visible_children.iter().all(|c| {
                        frames_map
                            .get(c)
                            .map(|r| r.origin.x.abs() < 1.0 && r.origin.y.abs() < 1.0)
                            .unwrap_or(true)
                    });
                if overlap_at_zero {
                    let mut cur_top = ay + ah;
                    let n = visible_children.len();
                    let has_inspector_tail = n == 2
                        && meta_map
                            .get(&visible_children[1])
                            .is_some_and(|m| m.class_name.contains("Inspector"));
                    for (ci, &ch) in visible_children.iter().enumerate() {
                        let ch_h = if ci + 1 == n {
                            (cur_top - ay).max(20.0)
                        } else if has_inspector_tail && ah >= 340.0 {
                            (ah - 215.0).max(140.0)
                        } else {
                            let pref = frames_map
                                .get(&ch)
                                .map(|r| r.size.height * local_sy)
                                .unwrap_or(ah / (n as f64));
                            pref.clamp(48.0, (ah * 0.42).max(48.0))
                        };
                        let ch_y = (cur_top - ch_h).max(ay);
                        walk(
                            ch,
                            ax,
                            ch_y,
                            local_sx,
                            local_sy,
                            aw,
                            ch_h,
                            false,
                            subviews_map,
                            frames_map,
                            hidden_map,
                            meta_map,
                            divider_map,
                            out,
                            visited,
                            depth + 1,
                        );
                        cur_top = ch_y;
                    }
                } else {
                    let tab_bar_bottom_in_parent: Option<f64> = children.iter().find_map(|&ch| {
                        if hidden_map.get(&ch).copied().unwrap_or(false) {
                            return None;
                        }
                        let is_tb = meta_map.get(&ch).is_some_and(|m| m.class_name.contains("TabBarView"));
                        if !is_tb {
                            return None;
                        }
                        let r = frames_map.get(&ch)?;
                        let tb_y = r.origin.y * local_sy;
                        if tb_y > 40.0 && tb_y < ah {
                            Some(tb_y)
                        } else {
                            None
                        }
                    });
                    // Expand InspectorContainerView when its active pane (plus TabBarView) exceeds its initial height
                    // (e.g. CueTemplatesSettings starts at h=85; Workspace starts at h=186 while BasicsInspector needs 30+192=222px).
                    let mut adj_frames_opt: Option<HashMap<usize, darwin_gui::coregraphics::CGRect>> = None;
                    if children.len() >= 2 {
                        let insp_ch = children.iter().copied().find(|c| {
                            !hidden_map.get(c).copied().unwrap_or(false)
                                && meta_map.get(c).is_some_and(|m| m.class_name == "InspectorContainerView")
                        });
                        if let Some(ic) = insp_ch {
                            let above_ch = children
                                .iter()
                                .copied()
                                .find(|c| {
                                    *c != ic
                                        && !hidden_map.get(c).copied().unwrap_or(false)
                                        && meta_map.get(c).is_some_and(|m| m.class_name == "QLabScrollView")
                                })
                                .or_else(|| {
                                    children.iter().copied().find(|c| {
                                        *c != ic
                                            && !hidden_map.get(c).copied().unwrap_or(false)
                                            && frames_map.get(c).is_some_and(|r| r.size.height > 180.0)
                                    })
                                });
                            if let Some(sc) = above_ch {
                                if let (Some(ir), Some(sr)) = (frames_map.get(&ic), frames_map.get(&sc)) {
                                    let (tb_h_needed, pane_h_needed) = subviews_map
                                        .get(&ic)
                                        .map(|kids| {
                                            let tb_h = kids
                                                .iter()
                                                .find(|&&k| {
                                                    !hidden_map.get(&k).copied().unwrap_or(false)
                                                        && meta_map.get(&k).is_some_and(|m| m.class_name.contains("TabBarView"))
                                                })
                                                .and_then(|k| frames_map.get(k))
                                                .map(|r| r.size.height)
                                                .unwrap_or(30.0);
                                            let max_pane = kids
                                                .iter()
                                                .filter(|&&k| {
                                                    !hidden_map.get(&k).copied().unwrap_or(false)
                                                        && !meta_map.get(&k).is_some_and(|m| m.class_name.contains("TabBarView"))
                                                })
                                                .filter_map(|k| frames_map.get(k).map(|r| r.size.height))
                                                .fold(0.0f64, f64::max);
                                            (tb_h, max_pane)
                                        })
                                        .unwrap_or((30.0, 0.0));
                                    let desired_ih = if ir.size.height < 180.0 && sr.size.height > 220.0 {
                                        228.0f64
                                    } else if pane_h_needed > 80.0 && (tb_h_needed + pane_h_needed) > ir.size.height + 2.0 {
                                        (tb_h_needed + pane_h_needed).min(240.0)
                                    } else {
                                        ir.size.height
                                    };
                                    let total_h = ir.size.height + sr.size.height;
                                    let min_top_h = if meta_map.get(&sc).is_some_and(|m| m.class_name == "QLabScrollView") {
                                        170.0
                                    } else {
                                        260.0
                                    };
                                    let target_ih = desired_ih.min((total_h - min_top_h).max(ir.size.height));
                                    let delta = target_ih - ir.size.height;
                                    if delta > 2.0 {
                                        let mut fm = frames_map.clone();
                                        if is_flipped {
                                            if let Some(sr_m) = fm.get_mut(&sc) {
                                                sr_m.size.height = (sr_m.size.height - delta).max(120.0);
                                            }
                                            if let Some(ir_m) = fm.get_mut(&ic) {
                                                ir_m.origin.y = (ir_m.origin.y - delta).max(120.0);
                                                ir_m.size.height += delta;
                                            }
                                        } else {
                                            if let Some(ir_m) = fm.get_mut(&ic) {
                                                ir_m.size.height += delta;
                                            }
                                            if let Some(sr_m) = fm.get_mut(&sc) {
                                                sr_m.origin.y += delta;
                                                sr_m.size.height = (sr_m.size.height - delta).max(120.0);
                                            }
                                        }
                                        // InspectorContainerView is y-up: pin TabBarView to the top of the expanded container
                                        // and place the active inspector pane directly below TabBarView.
                                        let new_ih = fm.get(&ic).map(|r| r.size.height).unwrap_or(target_ih);
                                        if let Some(ic_kids) = subviews_map.get(&ic) {
                                            let tb_h = ic_kids
                                                .iter()
                                                .find(|&&k| meta_map.get(&k).is_some_and(|m| m.class_name.contains("TabBarView")))
                                                .and_then(|k| fm.get(k))
                                                .map(|r| r.size.height)
                                                .unwrap_or(30.0);
                                            for &ik in ic_kids {
                                                let is_tb = meta_map.get(&ik).is_some_and(|m| m.class_name.contains("TabBarView"));
                                                if let Some(ikr) = fm.get_mut(&ik) {
                                                    if is_tb {
                                                        ikr.origin.y = (new_ih - tb_h).max(0.0);
                                                    } else {
                                                        ikr.origin.y = (new_ih - tb_h - ikr.size.height).max(0.0);
                                                    }
                                                }
                                            }
                                        }
                                        adj_frames_opt = Some(fm);
                                    }
                                }
                            }
                        }
                    }
                    let fm_ref = adj_frames_opt.as_ref().unwrap_or(frames_map);
                    for &ch in children {
                        let is_tb = meta_map.get(&ch).is_some_and(|m| m.class_name.contains("TabBarView"));
                        let child_parent_h = if !is_tb {
                            tab_bar_bottom_in_parent.unwrap_or(ah)
                        } else {
                            ah
                        };
                        walk(
                            ch,
                            ax,
                            ay,
                            local_sx,
                            local_sy,
                            aw,
                            child_parent_h,
                            is_flipped,
                            subviews_map,
                            fm_ref,
                            hidden_map,
                            meta_map,
                            divider_map,
                            out,
                            visited,
                            depth + 1,
                        );
                    }
                }
            }
        }
    }

    let mut visited = HashSet::new();
    walk(
        root_cv,
        0.0,
        0.0,
        1.0,
        1.0,
        win_w,
        win_h,
        false,
        &subviews_map,
        &frames_map,
        &hidden_map,
        &meta_map,
        &divider_map,
        &mut out,
        &mut visited,
        0,
    );

    if out.is_empty() {
        return NIB_WINDOW_CONTROLS.lock().get(&nswin).cloned()
            .unwrap_or_default();
    }
    out
}
