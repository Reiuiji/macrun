use crate::objc::*;

struct UiPerfStats {
    window_start: std::time::Instant,
    full_frames: u64,
    partial_frames: u64,
    total_ms: f64,
    collect_ms: f64,
    draw_ms: f64,
    present_ms: f64,
    dirty_area_pct_sum: f64,
}

fn record_ui_perf(
    is_partial: bool,
    collect_ms: f64,
    draw_ms: f64,
    present_ms: f64,
    dirty_area: usize,
    full_area: usize,
) {
    static TRACE_UI_PERF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if !*TRACE_UI_PERF.get_or_init(|| std::env::var_os("MACRUN_TRACE_UI_PERF").is_some()) {
        return;
    }
    static STATS: std::sync::OnceLock<Mutex<UiPerfStats>> = std::sync::OnceLock::new();
    let stats_lock = STATS.get_or_init(|| {
        Mutex::new(UiPerfStats {
            window_start: std::time::Instant::now(),
            full_frames: 0,
            partial_frames: 0,
            total_ms: 0.0,
            collect_ms: 0.0,
            draw_ms: 0.0,
            present_ms: 0.0,
            dirty_area_pct_sum: 0.0,
        })
    });
    let mut st = stats_lock.lock().unwrap();
    if is_partial {
        st.partial_frames += 1;
    } else {
        st.full_frames += 1;
    }
    st.total_ms += collect_ms + draw_ms + present_ms;
    st.collect_ms += collect_ms;
    st.draw_ms += draw_ms;
    st.present_ms += present_ms;
    let pct = if full_area > 0 {
        (dirty_area as f64) * 100.0 / (full_area as f64)
    } else {
        100.0
    };
    st.dirty_area_pct_sum += pct;
    let dt = st.window_start.elapsed().as_secs_f64();
    if dt >= 1.0 {
        let total = (st.full_frames + st.partial_frames).max(1) as f64;
        eprintln!(
            "[macrun-ui-perf] full={} partial={} avg_ms={:.2} (collect={:.2} draw={:.2} present={:.2}) dirty_area_pct={:.1}",
            st.full_frames,
            st.partial_frames,
            st.total_ms / total,
            st.collect_ms / total,
            st.draw_ms / total,
            st.present_ms / total,
            st.dirty_area_pct_sum / total
        );
        st.window_start = std::time::Instant::now();
        st.full_frames = 0;
        st.partial_frames = 0;
        st.total_ms = 0.0;
        st.collect_ms = 0.0;
        st.draw_ms = 0.0;
        st.present_ms = 0.0;
        st.dirty_area_pct_sum = 0.0;
    }
}

pub(in crate::objc) fn render_dirty_nib_windows() {
    let dirty: Vec<(usize, Option<(usize, Vec<darwin_gui::coregraphics::CGRect>)>)> = {
        let wins: Vec<usize> = {
            let mut guard = NIB_WINDOWS_DIRTY.lock();
            core::mem::take(&mut *guard).into_iter().collect()
        };
        if wins.is_empty() {
            return;
        }
        let mut rects = WINDOW_DIRTY_RECTS.lock();
        wins.into_iter()
            .map(|w| (w, rects.remove(&w).flatten()))
            .collect()
    };
    let trace_ui_perf = {
        static TRACE_UI_PERF: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        *TRACE_UI_PERF.get_or_init(|| std::env::var_os("MACRUN_TRACE_UI_PERF").is_some())
    };
    for (nswin, dirty_rect) in dirty {
        let visible = WINDOW_VISIBLE.lock().get(&nswin).copied()
            == Some(true);
        if !visible {
            continue;
        }
        let Some(wid) = win_id_for_window(nswin) else {
            continue;
        };
        let frame_t0 = if trace_ui_perf {
            Some(std::time::Instant::now())
        } else {
            None
        };
        let frame = window_frame_or_default(nswin);
        if frame.size.width < 1.0 || frame.size.height < 1.0 {
            continue;
        }
        let w = (frame.size.width.round() as usize).clamp(1, 4096);
        let h = (frame.size.height.round() as usize).clamp(1, 4096);
        let controls = collect_live_controls_for_window(nswin, w as f64, h as f64);
        let collect_ms = frame_t0
            .map(|t0| t0.elapsed().as_secs_f64() * 1000.0)
            .unwrap_or(0.0);
        let draw_t0 = if trace_ui_perf {
            Some(std::time::Instant::now())
        } else {
            None
        };
        if controls.is_empty() {
            continue;
        }
        if {
            static TRACE_VIEWS: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *TRACE_VIEWS.get_or_init(|| std::env::var_os("MACRUN_TRACE_VIEWS").is_some())
        } {
            eprintln!("[macrun-views] win=0x{nswin:x} ({w}x{h}) controls={}", controls.len());
            for c in &controls {
                eprintln!(
                    "  {:?} cls={:?} rect=({:.0},{:.0},{:.0}x{:.0}) title={:?} img={:?} cols={} segs={:?}",
                    c.kind, c.class_name, c.x, c.y, c.w, c.h, c.title, c.image_name, c.columns.len(), c.segments
                );
            }
        }
        let prev_backing = WINDOW_BACKING_PIXELS.lock().remove(&nswin);
        let (mut pixels, has_prev_backing) = match prev_backing {
            Some((pw, ph, buf)) if pw == w && ph == h && buf.len() == w * h * 4 => (buf, true),
            Some((_, _, mut buf)) => {
                buf.resize(w * h * 4, 0);
                (buf, false)
            }
            None => (vec![0u8; w * h * 4], false),
        };

        // Create a real CGBitmapContext backed by `pixels` so guest `-[NSView drawRect:]`
        // overrides draw in true AppKit pre-order (parent background first, children on top).
        let enable_draw_rect = {
            static ENABLE_DR: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *ENABLE_DR.get_or_init(|| std::env::var_os("MACRUN_DISABLE_DRAW_RECT").is_none())
        };
        let draw_sel = sel_register_name(c"drawRect:".as_ptr());
        let flipped_sel = sel_register_name(c"isFlipped".as_ptr());

        // Fast partial dirty-rect repaint path for programmatic single-view windows (e.g. JUCE/Resolume)
        if has_prev_backing && enable_draw_rect && controls.len() == 1 {
            let c = &controls[0];
            let is_full_single = c.kind == crate::nib::NibViewKind::Container
                && c.x.abs() < 0.5
                && c.y.abs() < 0.5
                && (c.w - w as f64).abs() < 1.0
                && (c.h - h as f64).abs() < 1.0;
            if is_full_single {
                if let Some((dirty_view, dr_list)) = dirty_rect {
                    if dirty_view == c.view && !dr_list.is_empty() {
                        let imp = resolve_macho_imp(dirty_view as *mut c_void, draw_sel);
                        let has_subs = view_for_window(nswin)
                            .and_then(|rv| VIEW_LAYERS.lock().get(&rv).copied())
                            .filter(|&l| l != 0)
                            .is_some_and(|rl| {
                                CA_LAYERS
                                    .lock()
                                    .get(&rl)
                                    .is_some_and(|st| !st.sublayers.is_empty())
                            });
                        if imp != 0 && !has_subs {
                            let is_flipped = {
                                let fimp = resolve_macho_imp(dirty_view as *mut c_void, flipped_sel);
                                if fimp != 0 {
                                    let ff: extern "C" fn(*mut c_void, *const c_char) -> u8 =
                                        unsafe { core::mem::transmute(fimp) };
                                    ff(dirty_view as *mut c_void, flipped_sel) != 0
                                } else {
                                    false
                                }
                            };
                            let mut clamped: Vec<(i32, i32, i32, i32)> = Vec::with_capacity(dr_list.len());
                            let mut covers_full = false;
                            for dr in &dr_list {
                                let px0 = dr.origin.x.floor().max(0.0) as i32;
                                let px1 = (dr.origin.x + dr.size.width).ceil().min(w as f64) as i32;
                                let (py0, py1) = if is_flipped {
                                    (
                                        dr.origin.y.floor().max(0.0) as i32,
                                        (dr.origin.y + dr.size.height).ceil().min(h as f64) as i32,
                                    )
                                } else {
                                    (
                                        (h as f64 - (dr.origin.y + dr.size.height)).floor().max(0.0)
                                            as i32,
                                        (h as f64 - dr.origin.y).ceil().min(h as f64) as i32,
                                    )
                                };
                                let pw = (px1 - px0).max(0);
                                let ph = (py1 - py0).max(0);
                                if pw > 0 && ph > 0 {
                                    if px0 == 0 && py0 == 0 && pw == w as i32 && ph == h as i32 {
                                        covers_full = true;
                                        break;
                                    }
                                    clamped.push((px0, py0, pw, ph));
                                }
                            }
                            if covers_full {
                                clamped.clear();
                                clamped.push((0, 0, w as i32, h as i32));
                            }
                            if !clamped.is_empty() {
                                let cg_ctx = darwin_gui::coregraphics::cg_bitmap_context_create(
                                    pixels.as_mut_ptr() as *mut c_void,
                                    w,
                                    h,
                                    8,
                                    w * 4,
                                    core::ptr::null(),
                                    0x2006,
                                );
                                if !cg_ctx.is_null() {
                                    let mut ns_gctx = NsGraphicsContextObj {
                                        isa: &raw const OBJC_CLASS_NSGRAPHICSCONTEXT,
                                        cg_ctx,
                                        flipped: is_flipped,
                                    };
                                    let ns_gctx_ptr: *mut NsGraphicsContextObj = &raw mut ns_gctx;
                                    let prev_gctx = CURRENT_NS_GRAPHICS_CTX.with(|cell| {
                                        let prev = cell.get();
                                        cell.set(ns_gctx_ptr as usize);
                                        prev
                                    });
                                    let vwd_sel = sel_register_name(c"viewWillDraw".as_ptr());
                                    let vwd_imp =
                                        resolve_macho_imp(dirty_view as *mut c_void, vwd_sel);
                                    if vwd_imp != 0 {
                                        let vwd_fn: extern "C" fn(*mut c_void, *const c_char) =
                                            unsafe { core::mem::transmute(vwd_imp) };
                                        vwd_fn(dirty_view as *mut c_void, vwd_sel);
                                    }
                                    let f: extern "C" fn(
                                        *mut c_void,
                                        *const c_char,
                                        darwin_gui::coregraphics::CGRect,
                                    ) = unsafe { core::mem::transmute(imp) };
                                    for &(px0, py0, pw, ph) in &clamped {
                                        fill_rect_bgra(
                                            &mut pixels,
                                            w,
                                            h,
                                            px0,
                                            py0,
                                            pw,
                                            ph,
                                            [0x2C, 0x28, 0x28, 0xFF],
                                        );
                                        let cg_y = (h as i32 - (py0 + ph)) as f64;
                                        darwin_gui::coregraphics::cg_context_save_gstate(cg_ctx);
                                        darwin_gui::coregraphics::cg_context_set_rgb_fill_color(
                                            cg_ctx, 0.0, 0.0, 0.0, 0.0,
                                        );
                                        darwin_gui::coregraphics::cg_context_clip_to_rect(
                                            cg_ctx,
                                            darwin_gui::coregraphics::CGRect {
                                                origin: darwin_gui::coregraphics::CGPoint {
                                                    x: px0 as f64,
                                                    y: cg_y,
                                                },
                                                size: darwin_gui::coregraphics::CGSize {
                                                    width: pw as f64,
                                                    height: ph as f64,
                                                },
                                            },
                                        );
                                        if is_flipped {
                                            darwin_gui::coregraphics::cg_context_translate_ctm(
                                                cg_ctx,
                                                0.0,
                                                h as f64,
                                            );
                                            darwin_gui::coregraphics::cg_context_scale_ctm(
                                                cg_ctx, 1.0, -1.0,
                                            );
                                        }
                                        let view_draw_rect = darwin_gui::coregraphics::CGRect {
                                            origin: darwin_gui::coregraphics::CGPoint {
                                                x: px0 as f64,
                                                y: if is_flipped { py0 as f64 } else { cg_y },
                                            },
                                            size: darwin_gui::coregraphics::CGSize {
                                                width: pw as f64,
                                                height: ph as f64,
                                            },
                                        };
                                        let prev_draw_rect = CURRENT_DRAW_RECT.with(|cell| unsafe {
                                            let prev = *cell.get();
                                            *cell.get() = view_draw_rect;
                                            prev
                                        });
                                        f(dirty_view as *mut c_void, draw_sel, view_draw_rect);
                                        CURRENT_DRAW_RECT.with(|cell| unsafe {
                                            *cell.get() = prev_draw_rect;
                                        });
                                        darwin_gui::coregraphics::cg_context_restore_gstate(cg_ctx);
                                    }
                                    CURRENT_NS_GRAPHICS_CTX.with(|cell| cell.set(prev_gctx));
                                    darwin_gui::coregraphics::cg_context_release(cg_ctx);
                                }
                                let draw_ms = draw_t0
                                    .map(|dt| dt.elapsed().as_secs_f64() * 1000.0)
                                    .unwrap_or(0.0);
                                let present_t0 = if trace_ui_perf {
                                    Some(std::time::Instant::now())
                                } else {
                                    None
                                };
                                let dirty_area: usize = clamped
                                    .iter()
                                    .map(|&(_, _, pw, ph)| (pw as usize) * (ph as usize))
                                    .sum();
                                if covers_full {
                                    darwin_gui::x11_backend::present_bgra(
                                        wid,
                                        w as u32,
                                        h as u32,
                                        (w * 4) as u32,
                                        pixels.as_mut_ptr(),
                                    );
                                    if menubar::has_menubar(wid) {
                                        menubar::draw_menubar_for_window(wid, w as u32);
                                    }
                                } else {
                                    let top_inset =
                                        darwin_gui::x11_backend::window_top_inset(wid) as i32;
                                    let regions: Vec<(i32, i32, u32, u32, u32, *const u8)> = clamped
                                        .iter()
                                        .map(|&(px0, py0, pw, ph)| {
                                            let src_off =
                                                (py0 as usize) * w * 4 + (px0 as usize) * 4;
                                            (
                                                px0,
                                                py0 + top_inset,
                                                pw as u32,
                                                ph as u32,
                                                (w * 4) as u32,
                                                unsafe { pixels.as_ptr().add(src_off) },
                                            )
                                        })
                                        .collect();
                                    darwin_gui::x11_backend::present_bgra_regions(wid, &regions);
                                }
                                if let Some(pt0) = present_t0 {
                                    let present_ms = pt0.elapsed().as_secs_f64() * 1000.0;
                                    record_ui_perf(
                                        true,
                                        collect_ms,
                                        draw_ms,
                                        present_ms,
                                        dirty_area.min(w * h),
                                        w * h,
                                    );
                                }
                            }
                            WINDOW_BACKING_PIXELS.lock().insert(nswin, (w, h, pixels));
                            continue;
                        }
                    }
                }
            }
        }

        // macOS dark-mode window surface (#28282C in BGRA)
        fill_rect_bgra(&mut pixels, w, h, 0, 0, w as i32, h as i32, [0x2C, 0x28, 0x28, 0xFF]);
        let cg_ctx = if enable_draw_rect {
            darwin_gui::coregraphics::cg_bitmap_context_create(
                pixels.as_mut_ptr() as *mut c_void,
                w,
                h,
                8,
                w * 4,
                core::ptr::null(),
                0x2006,
            )
        } else {
            core::ptr::null_mut()
        };
        let mut ns_gctx = NsGraphicsContextObj {
            isa: &raw const OBJC_CLASS_NSGRAPHICSCONTEXT,
            cg_ctx,
            flipped: false,
        };
        let ns_gctx_ptr: *mut NsGraphicsContextObj = &raw mut ns_gctx;
        let prev_gctx = if !cg_ctx.is_null() {
            CURRENT_NS_GRAPHICS_CTX.with(|c| {
                let prev = c.get();
                c.set(ns_gctx_ptr as usize);
                prev
            })
        } else {
            0
        };

        // Detect whether Workspace's left Toolbox panel is collapsed/empty so the Cue List expands full-width,
        // and whether InspectorContainerView has no selected cue (empty TabBarView).
        let has_cue_list = controls
            .iter()
            .any(|c| c.class_name == "CueListOutlineView" || c.class_name == "CueListHeaderView");
        let cue_list_shift_x: f64 = if has_cue_list {
            controls
                .iter()
                .find(|c| c.class_name == "CueListOutlineView" || c.class_name == "CueListHeaderView")
                .map(|c| if c.x > 40.0 { c.x } else { 0.0 })
                .unwrap_or(0.0)
        } else {
            0.0
        };
        let cue_list_bounds: Option<(f64, f64)> = if has_cue_list {
            let mut min_y = f64::INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            for c in &controls {
                if c.class_name == "CueListOutlineView" || c.class_name == "CueListHeaderView" {
                    min_y = min_y.min(c.y);
                    max_y = max_y.max(c.y + c.h);
                }
            }
            if min_y < max_y { Some((min_y, max_y)) } else { None }
        } else {
            None
        };
        let inspector_rect: Option<(f64, f64, f64, f64)> = if has_cue_list {
            controls
                .iter()
                .find(|c| c.class_name == "InspectorContainerView" && c.w >= 200.0 && c.h >= 80.0)
                .map(|c| (c.x, c.y, c.w, c.h))
        } else {
            None
        };
        if let Some((_, iy, _, ih)) = inspector_rect {
            let default_sy = ((h as f64 - (iy + ih)).round() as i32 - 5).clamp(165, (h as i32 - 90).max(190));
            let user_dragged = WORKSPACE_SPLIT_USER_DRAGGED.with(|s| s.contains(&nswin));
            let mut split_guard = WORKSPACE_SPLIT_Y.lock();
            let split_map = &mut *split_guard;
            if !user_dragged {
                split_map.insert(nswin, default_sy);
            } else {
                split_map.entry(nswin).or_insert(default_sy);
            }
        }
        let cue_bar_y_range: Option<(f64, f64)> = if has_cue_list {
            let mut min_y = f64::INFINITY;
            let mut max_y = f64::NEG_INFINITY;
            for c in &controls {
                if c.class_name == "CueBarIcon"
                    || (c.kind == crate::nib::NibViewKind::Button
                        && matches!(c.title.as_str(), "Group" | "Audio" | "Video" | "Light" | "Fade"))
                {
                    min_y = min_y.min(c.y);
                    max_y = max_y.max(c.y + c.h);
                }
            }
            if min_y < max_y { Some((min_y, max_y)) } else { None }
        } else {
            None
        };
        let inspector_has_tabs = has_cue_list
            && inspector_rect.is_some()
            && !controls.iter().any(|c| c.title == "No Cue Selected")
            && controls.iter().any(|c| {
                if c.class_name.contains("TabBarView") {
                    let tc_sel = sel_register_name(c"tabCount".as_ptr());
                    let tc_imp = resolve_macho_imp(c.view as *mut c_void, tc_sel);
                    if tc_imp != 0 {
                        let f: extern "C" fn(*mut c_void, *const c_char) -> usize =
                            unsafe { core::mem::transmute(tc_imp) };
                        if f(c.view as *mut c_void, tc_sel) > 0 {
                            return true;
                        }
                    }
                }
                if let Some((ix, iy, iw, ih)) = inspector_rect {
                    c.class_name != "InspectorContainerView"
                        && c.kind != crate::nib::NibViewKind::Panel
                        && c.kind != crate::nib::NibViewKind::Container
                        && c.x >= ix - 2.0
                        && c.x + c.w <= ix + iw + 24.0
                        && c.y >= iy - 2.0
                        && c.y + c.h <= iy + ih + 2.0
                } else {
                    false
                }
            });
        // Detect a top TabBarView in secondary/Settings windows (e.g. General | File Management | Display,
        // Keyboard | Workspace MIDI | OSC) so overlapping sub-panes shift cleanly below the tab bar.
        let settings_tab_bar: Option<(i32, i32, i32, i32)> = if !has_cue_list {
            controls.iter().find_map(|c| {
                if c.class_name.contains("TabBarView") && c.w >= 200.0 && c.h >= 18.0 && c.h <= 44.0 {
                    let tx = c.x.round() as i32;
                    let ty = (h as f64 - (c.y + c.h)).round() as i32;
                    let tw = c.w.round() as i32;
                    let th = c.h.round() as i32;
                    if ty >= 0 && ty <= 60 {
                        Some((tx, ty, tw, th))
                    } else {
                        None
                    }
                } else {
                    None
                }
            })
        } else {
            None
        };
        let settings_pane_shift_y: i32 = if let Some((tbx, tby, _tbw, tbh)) = settings_tab_bar {
            let tb_bot = tby + tbh;
            let mut min_overlap_ry: Option<i32> = None;
            for c in &controls {
                if c.class_name.contains("TabBarView") || c.kind == crate::nib::NibViewKind::Panel {
                    continue;
                }
                let cx = c.x.round() as i32;
                let cy = (h as f64 - (c.y + c.h)).round() as i32;
                let ch = c.h.round() as i32;
                // Skip the tab labels themselves (they share tby..tb_bot with height == tbh)
                let is_tab_lbl = cy >= tby - 2 && cy <= tby + 2 && (ch - tbh).abs() <= 2;
                if cx >= tbx && !is_tab_lbl && cy < tb_bot && cy + ch < (h as i32) - 48 {
                    min_overlap_ry = Some(min_overlap_ry.map_or(cy, |m| m.min(cy)));
                }
            }
            match min_overlap_ry {
                Some(my) if my < tb_bot => (tb_bot + 10 - my).clamp(0, 80),
                _ => 0,
            }
        } else {
            0
        };
        if {
            static DUMP_CTRL: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *DUMP_CTRL.get_or_init(|| std::env::var_os("MACRUN_DUMP_CONTROLS").is_some())
        } {
            eprintln!("[macrun-ctrls] win={:#x} {}x{} count={} shift_x={:.1}", nswin, w, h, controls.len(), cue_list_shift_x);
            for c in &controls {
                let ry_chk = (h as f64 - (c.y + c.h)).round() as i32;
                if !c.title.is_empty()
                    || (ry_chk >= 65 && ry_chk <= 95)
                    || c.class_name.contains("Cue")
                    || c.class_name.contains("Line")
                    || c.class_name.contains("List")
                    || c.class_name.contains("Inspector")
                {
                    let ry_dbg = (h as f64 - (c.y + c.h)).round() as i32;
                    eprintln!(
                        "  {:?} {} ({:.0},{:.0} ry={} {:.0}x{:.0}) title={:?}",
                        c.kind, c.class_name, c.x, c.y, ry_dbg, c.w, c.h, c.title
                    );
                }
            }
        }

        for c in &controls {
            if c.w < 0.5 || c.h < 0.5 {
                continue;
            }
            if c.class_name == "NSProgressIndicator"
                || c.class_name == "F53TableHeaderView"
                || c.class_name == "CueCartView"
                || (has_cue_list && (c.class_name == "ToolboxListView" || c.class_name == "ToolboxRowView"))
            {
                continue;
            }
            if has_cue_list {
                let in_toolbox = {
                    let supers = VIEW_TO_SUPER.lock();
                    let meta = NIB_VIEW_META.lock();
                    let mut cur = c.view;
                    let mut hit = false;
                    for _ in 0..4 {
                        let Some(&sup) = supers.get(&cur) else { break };
                        if meta.get(&sup).is_some_and(|m| {
                            m.class_name == "ToolboxListView" || m.class_name == "ToolboxRowView"
                        }) {
                            hit = true;
                            break;
                        }
                        cur = sup;
                    }
                    hit
                };
                if in_toolbox {
                    continue;
                }
            }
            // Skip empty TabBarView (0 tabs) inside InspectorContainerView or single-page Settings (Audition/Collaboration).
            if c.class_name.contains("TabBarView") {
                let tc_sel = sel_register_name(c"tabCount".as_ptr());
                let tc_imp = resolve_macho_imp(c.view as *mut c_void, tc_sel);
                let n_tabs = if tc_imp != 0 {
                    let f: extern "C" fn(*mut c_void, *const c_char) -> usize =
                        unsafe { core::mem::transmute(tc_imp) };
                    f(c.view as *mut c_void, tc_sel)
                } else {
                    0
                };
                if n_tabs == 0 && (!has_cue_list || !inspector_has_tabs) {
                    continue;
                }
            }
            // Skip QLabScrollView that wraps CueCartView (it sits directly over CueListHeaderView/CueListOutlineView).
            if c.class_name == "QLabScrollView" {
                let wraps_cart = {
                    let subs = VIEW_SUBVIEWS.lock();
                    let meta = NIB_VIEW_META.lock();
                    subs.get(&c.view).is_some_and(|kids| {
                        kids.iter().any(|k| {
                            meta.get(k)
                                .is_some_and(|md| md.class_name == "CueCartView" || md.class_name == "ToolboxListView")
                                || subs.get(k).is_some_and(|gk| {
                                    gk.iter().any(|g| {
                                        meta.get(g)
                                            .is_some_and(|md| md.class_name == "CueCartView" || md.class_name == "ToolboxListView")
                                    })
                                })
                        })
                    })
                };
                if wraps_cart {
                    continue;
                }
            }
            // Skip horizontal separator lines / boxes that cut right across the CueBar button row.
            if let Some((cb_min, cb_max)) = cue_bar_y_range {
                if c.h <= 12.0
                    && c.w >= 200.0
                    && c.y + c.h >= cb_min - 4.0
                    && c.y <= cb_max + 4.0
                    && (c.kind == crate::nib::NibViewKind::Panel
                        || c.kind == crate::nib::NibViewKind::Container
                        || c.class_name.contains("Line")
                        || c.class_name.contains("Box"))
                {
                    continue;
                }
            }
            let expand_cuelist = has_cue_list
                && (c.class_name == "CueListOutlineView"
                    || c.class_name == "CueListHeaderView"
                    || (c.class_name == "QLabScrollView" && c.x > 100.0 && c.y >= 240.0 && c.y < 540.0));
            let pre_ry = (h as f64 - (c.y + c.h)).round() as i32;
            if has_cue_list
                && c.kind == crate::nib::NibViewKind::Label
                && pre_ry >= 60
                && pre_ry <= 220
                && matches!(
                    c.title.trim(),
                    "Number" | "Name" | "Target" | "Pre-Wait" | "Duration" | "Post-Wait"
                )
            {
                continue;
            }
            if has_cue_list
                && pre_ry >= 60
                && pre_ry <= 220
                && matches!(c.image_name.as_str(), "time-elapsed" | "auto-stubby")
            {
                continue;
            }
            let is_cuebar_top = has_cue_list && pre_ry <= 155 && c.kind == crate::nib::NibViewKind::Button;
            let in_inspector_band = inspector_rect.is_some_and(|(_, iy, _, ih)| {
                c.y + c.h <= iy + ih + 2.0
            });
            let in_cuelist_band = !is_cuebar_top
                && !in_inspector_band
                && !c.class_name.contains("TabBarView")
                && cue_list_shift_x > 1.0
                && cue_list_bounds.is_some_and(|(min_y, max_y)| {
                    c.y >= min_y - 1.0 && c.y <= max_y + 4.0 && c.x >= cue_list_shift_x - 8.0
                });
            let (eff_x, eff_w) = if expand_cuelist {
                (0.0, w as f64)
            } else if in_cuelist_band {
                ((c.x - cue_list_shift_x).max(0.0), c.w)
            } else {
                (c.x, c.w)
            };
            let rx = eff_x.round() as i32;
            let raw_ry = (h as f64 - (c.y + c.h)).round() as i32;
            let rw = (eff_w.round() as i32).max(1);
            let rh = (c.h.round() as i32).max(1);
            let is_settings_tab_label = !c.class_name.contains("TabBarView")
                && controls.iter().any(|tb| {
                    if !tb.class_name.contains("TabBarView") || tb.w < 80.0 || tb.h < 16.0 || tb.h > 44.0 {
                        return false;
                    }
                    let tbx = tb.x.round() as i32;
                    let tby = (h as f64 - (tb.y + tb.h)).round() as i32;
                    let tbw = tb.w.round() as i32;
                    let tbh = tb.h.round() as i32;
                    rx >= tbx - 2 && rx + rw <= tbx + tbw + 4 && raw_ry >= tby - 2 && raw_ry <= tby + 2 && (rh - tbh).abs() <= 2
                });
            let is_shiftable_panel = c.kind == crate::nib::NibViewKind::Panel
                && !c.class_name.contains("TabBarView")
                && !c.class_name.contains("SettingsListView")
                && !c.class_name.contains("SettingsPaneContainer")
                && ((rw <= 320 && rh <= 44) || c.class_name.contains("TableView") || c.class_name.contains("OutlineView"));
            let has_settings_sidebar = !has_cue_list && controls.iter().any(|x| x.class_name == "SettingsListView");
            let is_settings_footer_ctrl = has_settings_sidebar
                && c.kind == crate::nib::NibViewKind::Button
                && raw_ry >= (h as i32) - 42
                && matches!(c.title.as_str(), "Import..." | "Export..." | "Done");
            let ry = if settings_pane_shift_y > 0
                && !is_settings_tab_label
                && !is_settings_footer_ctrl
                && !c.class_name.contains("TabBarView")
                && (c.kind != crate::nib::NibViewKind::Panel || is_shiftable_panel)
                && settings_tab_bar.is_some_and(|(tbx, _tby, _tbw, _tbh)| rx >= tbx && raw_ry < (h as i32) - 48)
            {
                raw_ry + settings_pane_shift_y
            } else {
                raw_ry
            };
            // Prevent overflowing Settings pane controls (e.g. Workspace MIDI / OSC bottom rows) from bleeding into the footer bar
            if has_settings_sidebar && !is_settings_footer_ctrl && c.class_name != "SettingsListView" {
                let footer_top = (h as i32) - 38;
                if c.kind != crate::nib::NibViewKind::Panel && ry >= footer_top - 4 {
                    continue;
                }
                if c.kind != crate::nib::NibViewKind::Panel && ry + rh > footer_top && rh <= 42 {
                    continue;
                }
            }
            let run_custom_draw = |pixels: &mut [u8], view: usize, x: f64, y: f64, cw: f64, ch: f64| -> bool {
                let _ = pixels;
                if cg_ctx.is_null() || view == 0 {
                    return false;
                }
                let imp = resolve_macho_imp(view as *mut c_void, draw_sel);
                if imp == 0 {
                    return false;
                }
                let vwd_sel = sel_register_name(c"viewWillDraw".as_ptr());
                let vwd_imp = resolve_macho_imp(view as *mut c_void, vwd_sel);
                if vwd_imp != 0 {
                    let vwd_fn: extern "C" fn(*mut c_void, *const c_char) =
                        unsafe { core::mem::transmute(vwd_imp) };
                    vwd_fn(view as *mut c_void, vwd_sel);
                }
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
                unsafe {
                    (*ns_gctx_ptr).flipped = is_flipped;
                }
                darwin_gui::coregraphics::cg_context_save_gstate(cg_ctx);
                darwin_gui::coregraphics::cg_context_set_rgb_fill_color(cg_ctx, 0.0, 0.0, 0.0, 0.0);
                darwin_gui::coregraphics::cg_context_clip_to_rect(
                    cg_ctx,
                    darwin_gui::coregraphics::CGRect {
                        origin: darwin_gui::coregraphics::CGPoint { x, y },
                        size: darwin_gui::coregraphics::CGSize { width: cw, height: ch },
                    },
                );
                if is_flipped {
                    darwin_gui::coregraphics::cg_context_translate_ctm(cg_ctx, x, y + ch);
                    darwin_gui::coregraphics::cg_context_scale_ctm(cg_ctx, 1.0, -1.0);
                } else {
                    darwin_gui::coregraphics::cg_context_translate_ctm(cg_ctx, x, y);
                }
                let draw_rect = darwin_gui::coregraphics::CGRect {
                    origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                    size: darwin_gui::coregraphics::CGSize { width: cw, height: ch },
                };
                let prev_draw_rect = CURRENT_DRAW_RECT.with(|cell| unsafe {
                    let prev = *cell.get();
                    *cell.get() = draw_rect;
                    prev
                });
                let f: extern "C" fn(
                    *mut c_void,
                    *const c_char,
                    darwin_gui::coregraphics::CGRect,
                ) = unsafe { core::mem::transmute(imp) };
                f(view as *mut c_void, draw_sel, draw_rect);
                CURRENT_DRAW_RECT.with(|cell| unsafe {
                    *cell.get() = prev_draw_rect;
                });
                darwin_gui::coregraphics::cg_context_restore_gstate(cg_ctx);
                true
            };
            match c.kind {
                crate::nib::NibViewKind::Container => {
                    // In QLab Workspace, skip guest Container drawRect: that overlaps the Cue Toolbar / Header band (y=60..122)
                    // because pre-layout guest dividers draw 2px #666666 lines across the toolbar buttons and column headers.
                    let skip_stray_line = has_cue_list
                        && (c.class_name.contains("SplitView")
                            || c.class_name.contains("Line")
                            || c.class_name.contains("Box")
                            || (rw >= 200 && ry <= 122 && ry + rh >= 60));
                    if !skip_stray_line {
                        let skip_panel_draw = has_cue_list
                        && (c.class_name == "CueListHeaderView"
                            || c.class_name.contains("SplitView")
                            || c.class_name.contains("Line")
                            || (rw >= 200 && ry <= 122 && ry + rh >= 60));
                    if !skip_panel_draw {
                        run_custom_draw(&mut pixels, c.view, eff_x, c.y, eff_w, c.h);
                    }
                    }
                    if has_cue_list
                        && !inspector_has_tabs
                        && c.class_name == "InspectorContainerView"
                        && rw >= 200
                        && rh >= 80
                    {
                        let custom_sy = WORKSPACE_SPLIT_Y.lock().get(&nswin).copied();
                        let (irx, iry, irw, irh) = if let Some(sy) = custom_sy {
                            (0, sy + 5, w as i32, ((h as i32) - 34 - (sy + 5)).max(48))
                        } else {
                            (rx, ry, rw, rh)
                        };
                        if let Some(cue) = active_selected_outline_row() {
                            draw_qlab_cue_inspector(&mut pixels, w, h, irx, iry, irw, irh, &cue);
                        } else if !controls.iter().any(|x| x.title == "No Cue Selected") {
                            let msg = "No Cue Selected";
                            let approx_w = (msg.len() as i32) * 10;
                            darwin_gui::coretext::draw_text_bgra(
                                &mut pixels,
                                w,
                                h,
                                irx + (irw - approx_w) / 2,
                                iry + irh / 2 + 6,
                                18.0,
                                [0x9A, 0x96, 0x96, 0xFF],
                                msg,
                            );
                        }
                    }
                }
                crate::nib::NibViewKind::Panel => {
                    if has_cue_list
                        && (c.class_name.contains("LineView") || rh <= 4)
                        && ((ry >= 60 && ry <= 94) || (ry >= 97 && ry <= 121))
                    {
                        continue;
                    }
                    let (fill, border, hint) = if c.class_name.contains("LineView") {
                        ([0x46, 0x42, 0x42, 0xFF], [0x46, 0x42, 0x42, 0xFF], "")
                    } else if c.class_name.contains("HeaderView") || c.class_name.contains("TabBarView") {
                        ([0x36, 0x33, 0x33, 0xFF], [0x4C, 0x48, 0x48, 0xFF], "")
                    } else if c.class_name.contains("CueListOutlineView") || c.class_name.contains("OutlineView") {
                        ([0x22, 0x1F, 0x1F, 0xFF], [0x48, 0x44, 0x44, 0xFF], "Cue List")
                    } else if c.class_name.contains("ActiveListView") {
                        ([0x24, 0x20, 0x20, 0xFF], [0x48, 0x44, 0x44, 0xFF], "Active Cues")
                    } else if c.class_name.contains("Inspector") {
                        ([0x26, 0x23, 0x23, 0xFF], [0x48, 0x44, 0x44, 0xFF], "")
                    } else if c.class_name.contains("DeckView") {
                        ([0x2A, 0x26, 0x26, 0xFF], [0x4A, 0x46, 0x46, 0xFF], "")
                    } else if c.class_name.contains("NotesView") {
                        ([0x24, 0x21, 0x21, 0xFF], [0x4A, 0x46, 0x46, 0xFF], "Notes")
                    } else {
                        ([0x2A, 0x27, 0x27, 0xFF], [0x44, 0x40, 0x40, 0xFF], "")
                    };
                    let custom_split_y = if has_cue_list {
                        WORKSPACE_SPLIT_Y.lock().get(&nswin).copied()
                    } else {
                        None
                    };
                    let (prx, pry, prw, mut prh) = if has_cue_list && c.class_name == "CueListHeaderView" {
                        (0, ry, w as i32, rh.max(24))
                    } else if has_cue_list && c.class_name == "CueListOutlineView" {
                        let top = ry;
                        let bot = custom_split_y.unwrap_or_else(|| (ry + rh).max(top + 60));
                        (rx, top, rw, (bot - top).max(36))
                    } else if has_cue_list && c.class_name == "InspectorContainerView" && rw >= 200 {
                        let top = custom_split_y.map(|sy| sy + 5).unwrap_or(ry);
                        if custom_split_y.is_none() {
                            WORKSPACE_SPLIT_Y.lock()
                                .insert(nswin, ry - 5);
                        }
                        let bot = (h as i32) - 34;
                        (0, top, w as i32, (bot - top).max(48))
                    } else {
                        (rx, ry, rw, rh)
                    };
                    if has_settings_sidebar && pry < (h as i32) - 38 && pry + prh > (h as i32) - 38 {
                        prh = ((h as i32) - 38 - pry).max(1);
                    }
                    if has_settings_sidebar && pry >= (h as i32) - 38 {
                        continue;
                    }
                    fill_rect_bgra(&mut pixels, w, h, prx, pry, prw, prh, fill);
                    let overlaps_cuebar_border = cue_bar_y_range.is_some_and(|(cb_min, cb_max)| {
                        let cb_top = (h as f64 - cb_max).round() as i32;
                        let cb_bot = (h as f64 - cb_min).round() as i32;
                        (pry >= cb_top - 2 && pry <= cb_bot + 2)
                            || (pry + prh >= cb_top - 2 && pry + prh <= cb_bot + 2)
                    });
                    let slices_header_or_bar = has_cue_list
                        && c.class_name != "CueListHeaderView"
                        && ((pry >= 62 && pry <= 92)
                            || (pry + prh >= 62 && pry + prh <= 92)
                            || (pry >= 100 && pry <= 118)
                            || (pry + prh >= 100 && pry + prh <= 118));
                    if !overlaps_cuebar_border && !slices_header_or_bar {
                        stroke_rect_bgra(&mut pixels, w, h, prx, pry, prw, prh, border);
                    }
                    if c.class_name.contains("TabBarView") && prw >= 80 && prh >= 16 {
                        let tc_sel = sel_register_name(c"tabCount".as_ptr());
                        let tc_imp = resolve_macho_imp(c.view as *mut c_void, tc_sel);
                        let st_sel = sel_register_name(c"selectedTab".as_ptr());
                        let st_imp = resolve_macho_imp(c.view as *mut c_void, st_sel);
                        let n_tabs = if tc_imp != 0 {
                            let f: extern "C" fn(*mut c_void, *const c_char) -> usize =
                                unsafe { core::mem::transmute(tc_imp) };
                            f(c.view as *mut c_void, tc_sel)
                        } else {
                            0
                        };
                        let sel_tab = if st_imp != 0 {
                            let f: extern "C" fn(*mut c_void, *const c_char) -> isize =
                                unsafe { core::mem::transmute(st_imp) };
                            f(c.view as *mut c_void, st_sel)
                        } else {
                            0
                        };
                        if n_tabs >= 2 && n_tabs <= 16 {
                            let has_leading_btn = controls.iter().any(|k| {
                                k.kind == crate::nib::NibViewKind::Button
                                    && k.w <= 40.0
                                    && (k.x - c.x).abs() <= 2.0
                                    && (k.y - c.y).abs() <= 2.0
                                    && (k.h - c.h).abs() <= 4.0
                            });
                            let pop_w = if has_leading_btn { 34 } else { 0 };
                            let avail_w = (prw - pop_w).max(n_tabs as i32);
                            let tab_w = (avail_w as f64) / (n_tabs as f64);
                            if pop_w > 0 {
                                fill_rect_bgra(&mut pixels, w, h, prx + pop_w, pry + 4, 1, (prh - 8).max(4), [0x52, 0x4E, 0x4E, 0xFF]);
                            }
                            for ti in 0..n_tabs {
                                let tx0 = prx + pop_w + ((ti as f64) * tab_w).round() as i32;
                                let tx1 = prx + pop_w + (((ti + 1) as f64) * tab_w).round() as i32;
                                let tw = (tx1 - tx0).max(1);
                                if sel_tab >= 0 && ti == sel_tab as usize {
                                    fill_rect_bgra(&mut pixels, w, h, tx0 + 1, pry + 1, tw - 2, prh - 2, [0x4A, 0x45, 0x45, 0xFF]);
                                    fill_rect_bgra(&mut pixels, w, h, tx0 + 1, pry + prh - 3, tw - 2, 2, [0xFF, 0x84, 0x0A, 0xFF]);
                                }
                                if ti > 0 {
                                    fill_rect_bgra(&mut pixels, w, h, tx0, pry + 4, 1, (prh - 8).max(4), [0x52, 0x4E, 0x4E, 0xFF]);
                                }
                            }
                        }
                    }
                    if has_cue_list && c.class_name == "CueListHeaderView" {
                        for &dx in &[56i32, 128, 482, 548, 646, 744, 846] {
                            fill_rect_bgra(&mut pixels, w, h, dx, pry + 3, 1, prh - 6, [0x4E, 0x4A, 0x4A, 0xFF]);
                        }
                        let hdr_cols: [(i32, &str); 6] = [
                            (64, "Number"),
                            (138, "Name"),
                            (490, "Target"),
                            (556, "Pre-Wait >"),
                            (654, "Duration >"),
                            (752, "Post-Wait >"),
                        ];
                        for (hx, htxt) in hdr_cols {
                            if hx + 30 < w as i32 {
                                darwin_gui::coretext::draw_text_bgra(
                                    &mut pixels,
                                    w,
                                    h,
                                    hx,
                                    pry + 16,
                                    11.5,
                                    [0xCC, 0xC8, 0xC8, 0xFF],
                                    htxt,
                                );
                            }
                        }
                        fill_rect_bgra(&mut pixels, w, h, (w as i32) / 2 - 6, pry - 5, 12, 3, [0xCC, 0xC8, 0xC8, 0xFF]);
                    }
                    if has_cue_list && c.class_name == "InspectorContainerView" && rw >= 200 {
                        let dragging = *ACTIVE_SPLIT_DRAG.lock().unwrap() == Some(nswin);
                        if dragging {
                            fill_rect_bgra(&mut pixels, w, h, 0, pry - 3, w as i32, 2, [0xFF, 0x84, 0x0A, 0xFF]);
                        }
                        fill_rect_bgra(&mut pixels, w, h, (w as i32) / 2 - 8, pry - 4, 16, 3, if dragging { [0xFF, 0xFF, 0xFF, 0xFF] } else { [0xCC, 0xC8, 0xC8, 0xFF] });
                    }
                    let is_table = c.class_name.contains("TableView")
                        || c.class_name.contains("OutlineView")
                        || !c.columns.is_empty();
                    if is_table && rw >= 120 && rh >= 40 {
                        let hdr_h = if c.columns.iter().any(|(t, _)| !t.is_empty()) { 22 } else { 0 };
                        if hdr_h > 0 {
                            fill_rect_bgra(&mut pixels, w, h, rx + 1, ry + 1, rw - 2, hdr_h, [0x34, 0x30, 0x30, 0xFF]);
                            let total_cw: f64 = c.columns.iter().map(|(_, cw)| (*cw).max(12.0)).sum::<f64>().max(1.0);
                            let mut cx = rx as f64 + 1.0;
                            let avail_w = (rw - 2).max(1) as f64;
                            for (col_title, col_w) in &c.columns {
                                let sw = ((*col_w).max(12.0) / total_cw) * avail_w;
                                let cxi = cx.round() as i32;
                                if !col_title.is_empty() && sw >= 24.0 {
                                    darwin_gui::coretext::draw_text_bgra(
                                        &mut pixels,
                                        w,
                                        h,
                                        cxi + 6,
                                        ry + 16,
                                        11.5,
                                        [0xCC, 0xC8, 0xC8, 0xFF],
                                        col_title,
                                    );
                                }
                                cx += sw;
                                let div_x = cx.round() as i32;
                                if div_x < rx + rw - 2 {
                                    fill_rect_bgra(&mut pixels, w, h, div_x, ry + 3, 1, hdr_h - 4, [0x4E, 0x4A, 0x4A, 0xFF]);
                                }
                            }
                            fill_rect_bgra(&mut pixels, w, h, rx + 1, ry + hdr_h, rw - 2, 1, [0x4E, 0x4A, 0x4A, 0xFF]);
                        }
                        // Alternating macOS dark-mode table row stripes + live dataSource row labels
                        let mut row_texts = TABLE_ROW_TEXTS.lock().get(&c.view).cloned()
                            .unwrap_or_default();
                        if row_texts.is_empty() && !c.class_name.contains("CueList") {
                            let has_ds = TABLE_DATASOURCES.lock().get(&c.view).copied()
                                .unwrap_or(0) != 0;
                            if has_ds {
                                static LAZY_RELOADED: crate::StateSet<usize> = crate::StateSet::new();
                                let first = LAZY_RELOADED.lock()
                                    .insert(c.view);
                                if first {
                                    let _ = msg_send0(c.view as *mut c_void, c"reloadData");
                                    row_texts = TABLE_ROW_TEXTS.lock().get(&c.view).cloned()
                                        .unwrap_or_default();
                                }
                            }
                        }
                        let outline_rows = if c.class_name.contains("OutlineView") {
                            let _ = reload_outline_view_rows(c.view);
                            OUTLINE_ROW_DISPLAY.lock().get(&c.view).cloned()
                                .unwrap_or_default()
                        } else {
                            Vec::new()
                        };
                        let tbl_del_h = WINDOW_DELEGATES.lock().get(&c.view).copied()
                            .or_else(|| {
                                TABLE_DATASOURCES.lock().get(&c.view).copied()
                            })
                            .unwrap_or(0);
                        let h_sel = sel_register_name(c"tableView:heightOfRow:".as_ptr());
                        let h_imp = if c.class_name != "CueListOutlineView" && tbl_del_h != 0 && is_valid_ptr(tbl_del_h) {
                            resolve_macho_imp(tbl_del_h as *mut c_void, h_sel)
                        } else {
                            0
                        };
                        let mut row_y = pry + hdr_h + 1;
                        let mut row_idx = 0usize;
                        while row_y + 4 < pry + prh - 1 {
                            let row_h: i32 = if h_imp != 0 && row_idx < row_texts.len().max(24) {
                                let hf: extern "C" fn(*mut c_void, *const c_char, *mut c_void, isize) -> f64 =
                                    unsafe { core::mem::transmute(h_imp) };
                                let rh = hf(tbl_del_h as *mut c_void, h_sel, c.view as *mut c_void, row_idx as isize);
                                if rh.is_finite() && rh >= 12.0 && rh <= 200.0 { rh.round() as i32 } else { 24 }
                            } else {
                                24
                            };
                            let rh_clip = (pry + prh - 1 - row_y).min(row_h);
                            let sel_row = TABLE_SELECTED_ROW.lock().get(&c.view).copied()
                                .unwrap_or(-1);
                            let is_sel = sel_row >= 0 && row_idx == sel_row as usize;
                            let rcol = if is_sel {
                                if c.class_name == "CueListOutlineView" {
                                    [0x86, 0x2E, 0x82, 0xFF] // QLab purple cue selection #822E86 (BGRA)
                                } else {
                                    [0x86, 0x4A, 0x26, 0xFF] // macOS blue selection #264A86 (BGRA)
                                }
                            } else if row_idx % 2 == 0 {
                                [0x26, 0x24, 0x24, 0xFF]
                            } else {
                                [0x2E, 0x2B, 0x2B, 0xFF]
                            };
                            fill_rect_bgra(&mut pixels, w, h, prx + 1, row_y, prw - 2, rh_clip, rcol);
                            if let Some(orow) = outline_rows.get(row_idx) {
                                if rh_clip >= 16 {
                                    let tcol = if is_sel { [0xFF, 0xFF, 0xFF, 0xFF] } else { [0xDC, 0xDC, 0xE0, 0xFF] };
                                    let dim_col = if is_sel { [0xF0, 0xE8, 0xF0, 0xFF] } else { [0x88, 0x84, 0x84, 0xFF] };
                                    // Group cue icon + green name frame (matching macOS QLab)
                                    if orow.is_group {
                                        draw_cue_toolbar_icon(&mut pixels, w, h, 36, row_y + 12, tcol, "Group");
                                        stroke_rect_bgra(&mut pixels, w, h, 130, row_y + 2, 348, rh_clip - 4, [0x38, 0xA8, 0x38, 0xFF]);
                                    }
                                    darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, 86, row_y + 17, 12.5, tcol, &orow.number);
                                    if !orow.name.is_empty() {
                                        darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, 140, row_y + 17, 12.5, tcol, &orow.name);
                                    }
                                    if !orow.target.is_empty() {
                                        darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, 490, row_y + 17, 12.0, dim_col, &orow.target);
                                    }
                                    darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, 558, row_y + 17, 12.0, dim_col, &orow.pre_wait);
                                    darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, 656, row_y + 17, 12.0, tcol, &orow.duration);
                                    darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, 754, row_y + 17, 12.0, dim_col, &orow.post_wait);
                                }
                            } else {
                                let cell_cols = TABLE_CELL_ROWS.lock().get(&c.view)
                                    .and_then(|rows| rows.get(row_idx).cloned());
                                if c.columns.len() >= 2 {
                                    if rh_clip >= 14 {
                                        let total_cw: f64 = c.columns.iter().map(|(_, cw)| cw.max(18.0)).sum::<f64>().max(1.0);
                                        let scale_c = (rw as f64) / total_cw;
                                        let mut cx_c = rx as f64;
                                        for (ci, (_, col_w)) in c.columns.iter().enumerate() {
                                            let sw = (col_w.max(18.0) * scale_c).max(18.0);
                                            let cell_ptr = TABLE_CACHED_CELL_VIEWS
                                                .lock()
                                                .get(&(c.view, ci, row_idx))
                                                .copied()
                                                .unwrap_or(0);
                                            let painted_live = if cell_ptr != 0 {
                                                super::widgets::paint_table_cell_view(
                                                    &mut pixels,
                                                    w,
                                                    h,
                                                    cell_ptr,
                                                    cx_c.round() as i32,
                                                    row_y,
                                                    sw.round() as i32,
                                                    rh_clip,
                                                    is_sel,
                                                    cg_ctx,
                                                    ns_gctx_ptr,
                                                )
                                            } else {
                                                false
                                            };
                                            if !painted_live {
                                                if let Some(ctext) = cell_cols
                                                    .as_ref()
                                                    .and_then(|cc| cc.get(ci))
                                                    .filter(|s| !s.is_empty())
                                                {
                                                    darwin_gui::coretext::draw_text_bgra(
                                                        &mut pixels,
                                                        w,
                                                        h,
                                                        cx_c.round() as i32 + 6,
                                                        row_y + (row_h + 7) / 2,
                                                        12.0,
                                                        [0xEC, 0xEC, 0xF0, 0xFF],
                                                        ctext,
                                                    );
                                                }
                                            }
                                            cx_c += sw;
                                        }
                                    }
                                } else {
                                    let cell_ptr = TABLE_CACHED_CELL_VIEWS
                                        .lock()
                                        .get(&(c.view, 0, row_idx))
                                        .copied()
                                        .unwrap_or(0);
                                    let painted_live = if cell_ptr != 0 && rh_clip >= 14 {
                                        super::widgets::paint_table_cell_view(
                                            &mut pixels,
                                            w,
                                            h,
                                            cell_ptr,
                                            prx + 2,
                                            row_y,
                                            (prw - 4).max(4),
                                            rh_clip,
                                            is_sel,
                                            cg_ctx,
                                            ns_gctx_ptr,
                                        )
                                    } else {
                                        false
                                    };
                                    if !painted_live {
                                        if let Some(rtxt) = row_texts.get(row_idx) {
                                            if !rtxt.is_empty() && rh_clip >= 14 {
                                                darwin_gui::coretext::draw_text_bgra(
                                                    &mut pixels,
                                                    w,
                                                    h,
                                                    prx + 12,
                                                    row_y + (row_h + 10) / 2,
                                                    12.5,
                                                    [0xEC, 0xEC, 0xF0, 0xFF],
                                                    rtxt,
                                                );
                                            }
                                        }
                                    }
                                }
                            }
                            row_y += row_h;
                            row_idx += 1;
                        }
                    } else if !hint.is_empty() && rw >= 80 && rh >= 24 {
                        darwin_gui::coretext::draw_text_bgra(
                            &mut pixels,
                            w,
                            h,
                            rx + 10,
                            ry + 18,
                            12.0,
                            [0x9A, 0x96, 0x96, 0xFF],
                            hint,
                        );
                    }
                    let skip_panel_custom = c.class_name.contains("TabBarView")
                        || c.class_name.contains("TabView")
                        || c.class_name.contains("LineView")
                        || (has_cue_list
                            && (c.class_name == "CueListHeaderView"
                                || c.class_name.contains("SplitView")
                                || c.class_name.contains("Line")
                                || (rw >= 200 && ry <= 122 && ry + rh >= 60)));
                    if !skip_panel_custom {
                        run_custom_draw(&mut pixels, c.view, eff_x, c.y, eff_w, c.h);
                    }
                    if has_cue_list
                        && !inspector_has_tabs
                        && c.class_name == "InspectorContainerView"
                        && rw >= 200
                        && rh >= 80
                    {
                        if let Some(cue) = active_selected_outline_row() {
                            draw_qlab_cue_inspector(&mut pixels, w, h, prx, pry, prw, prh, &cue);
                        } else if !controls.iter().any(|x| x.title == "No Cue Selected") {
                            let msg = "No Cue Selected";
                            let approx_w = (msg.len() as i32) * 10;
                            darwin_gui::coretext::draw_text_bgra(
                                &mut pixels,
                                w,
                                h,
                                prx + (prw - approx_w) / 2,
                                pry + prh / 2 + 6,
                                18.0,
                                [0x9A, 0x96, 0x96, 0xFF],
                                msg,
                            );
                        }
                    }
                }
                crate::nib::NibViewKind::ImageView => {
                    if let Some(car_img) = lookup_car_image(&c.image_name) {
                        darwin_gui::coregraphics::blit_bgra_scaled_alpha(
                            &mut pixels,
                            w,
                            h,
                            rx,
                            ry,
                            rw,
                            rh,
                            &car_img.bgra,
                            car_img.width,
                            car_img.height,
                        );
                    } else if c.image_name == "NSApplicationIcon"
                        || (c.image_name.is_empty() && rw >= 48 && rh >= 48)
                        || (rw >= 100 && rh >= 100)
                    {
                        if let Some((iw, ih, ibgra)) = cached_app_icon_bgra() {
                            darwin_gui::coregraphics::blit_bgra_scaled_alpha(
                                &mut pixels,
                                w,
                                h,
                                rx,
                                ry,
                                rw,
                                rh,
                                ibgra,
                                *iw,
                                *ih,
                            );
                        } else {
                            fill_rect_bgra(&mut pixels, w, h, rx, ry, rw, rh, [0x34, 0x2E, 0x38, 0xFF]);
                            stroke_rect_bgra(&mut pixels, w, h, rx, ry, rw, rh, [0x5A, 0x52, 0x62, 0xFF]);
                        }
                    } else if c.image_name.to_ascii_lowercase().contains("arrow") {
                        darwin_gui::coretext::draw_text_bgra(
                            &mut pixels,
                            w,
                            h,
                            rx + 2,
                            ry + rh / 2 + 4,
                            13.0,
                            [0xB0, 0xAC, 0xAC, 0xFF],
                            "->",
                        );
                    } else if rw >= 24 && rh >= 24 && !c.image_name.is_empty() {
                        // Crisp outline glyphs for QLab Launcher action icons until Deepmap-2 decoding
                        let col = [0xDC, 0xD8, 0xD8, 0xFF];
                        let lower = c.image_name.to_ascii_lowercase();
                        if lower.contains("folder") {
                            stroke_rect_bgra(&mut pixels, w, h, rx + 3, ry + 7, rw - 6, rh - 12, col);
                            stroke_rect_bgra(&mut pixels, w, h, rx + 3, ry + 4, (rw - 6) / 2, 4, col);
                        } else if lower.contains("document") {
                            stroke_rect_bgra(&mut pixels, w, h, rx + 6, ry + 3, rw - 12, rh - 6, col);
                            darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, rx + rw / 2 - 5, ry + rh / 2 + 5, 14.0, col, "Q");
                        } else if lower.contains("collab") {
                            stroke_rect_bgra(&mut pixels, w, h, rx + 5, ry + 5, rw - 10, rh - 10, col);
                            darwin_gui::coretext::draw_text_bgra(&mut pixels, w, h, rx + rw / 2 - 7, ry + rh / 2 + 4, 12.0, col, "<>");
                        } else if lower.contains("license") || lower.contains("key") {
                            stroke_rect_bgra(&mut pixels, w, h, rx + 5, ry + 8, 12, 12, col);
                            fill_rect_bgra(&mut pixels, w, h, rx + 17, ry + 13, rw - 22, 2, col);
                            fill_rect_bgra(&mut pixels, w, h, rx + rw - 8, ry + 15, 2, 5, col);
                        }
                    }
                }
                crate::nib::NibViewKind::TextField | crate::nib::NibViewKind::TextView => {
                    if has_cue_list
                        && !c.bordered
                        && ry >= 65
                        && ry <= 136
                        && matches!(
                            c.title.trim(),
                            "Number" | "Name" | "Target" | "Pre-Wait" | "Duration" | "Post-Wait"
                        )
                    {
                        continue;
                    }
                    let tf_status_override: Option<String> = if has_cue_list
                        && ry >= (h as i32) - 40
                        && c.title.contains("cues in 1 list")
                    {
                        OUTLINE_ROW_DISPLAY.lock().values().map(|v| v.len()).max()
                            .map(|n| format!("{} {} in 1 list", n, if n == 1 { "cue" } else { "cues" }))
                    } else {
                        None
                    };
                    let is_list_cell = c.class_name.contains("ListTextField") || c.class_name.contains("CueRow");
                    let is_focused = WINDOW_FIRST_RESPONDER.lock().get(&nswin).copied()
                        == Some(c.view);
                    let in_cuelist_rows = has_cue_list && ry >= 130 && ry <= 280 && rw < 120 && rh <= 28;
                    if (c.bordered || c.class_name.contains("HotKey")) && !is_list_cell && !in_cuelist_rows {
                        let (tf_x, tf_y, tf_w, tf_h) = if has_cue_list && ry >= 26 && ry <= 52 && rx >= 120 && rw >= 200 {
                            (148, 38, ((w as i32) - 160).max(200), 28)
                        } else {
                            (rx, ry, rw, rh)
                        };
                        fill_rect_bgra(&mut pixels, w, h, tf_x, tf_y, tf_w, tf_h, [0x20, 0x1D, 0x1D, 0xFF]);
                        let border_col = if is_focused {
                            [0xFF, 0x84, 0x0A, 0xFF] // macOS focus ring #0A84FF in BGRA
                        } else {
                            [0x56, 0x50, 0x50, 0xFF]
                        };
                        stroke_rect_bgra(&mut pixels, w, h, tf_x, tf_y, tf_w, tf_h, border_col);
                    }
                    let placeholder = if c.title.is_empty() {
                        TEXT_PLACEHOLDERS.lock().get(&c.view).cloned()
                    } else {
                        None
                    };
                    let tf_disabled = VIEW_DISABLED.with(|s| s.contains(&c.view));
                    let (txt, col) = if let Some(ref s) = tf_status_override {
                        (s.as_str(), [0xDC, 0xDC, 0xE0, 0xFF])
                    } else if !c.title.is_empty() {
                        (
                            c.title.as_str(),
                            if tf_disabled { [0x76, 0x72, 0x76, 0xFF] } else { [0xDC, 0xDC, 0xE0, 0xFF] },
                        )
                    } else if let Some(ref ph) = placeholder {
                        (ph.as_str(), [0x88, 0x84, 0x88, 0xFF])
                    } else {
                        ("", [0xDC, 0xDC, 0xE0, 0xFF])
                    };
                    let has_outline_display = has_cue_list
                        && OUTLINE_ROW_DISPLAY.with(|m| m.values().any(|v| !v.is_empty()));
                    if !txt.is_empty() && !(has_outline_display && is_list_cell) {
                        let tx = if has_cue_list && is_list_cell {
                            if rx >= 520 { 754 }
                            else if rx >= 430 { 656 }
                            else if rx >= 350 { 558 }
                            else if rx >= 280 { 490 }
                            else if rx >= 100 { 136 }
                            else { 64 }
                        } else {
                            rx + 6
                        };
                        let ty = if is_list_cell {
                            ry + 14
                        } else {
                            ry + ((rh as f64 + 9.0) * 0.5) as i32
                        };
                        darwin_gui::coretext::draw_text_bgra(
                            &mut pixels,
                            w,
                            h,
                            tx,
                            ty,
                            12.0,
                            col,
                            txt,
                        );
                    }
                    if is_focused && !is_list_cell {
                        let caret_x = (rx + 6 + (c.title.len() as i32) * 7).min(rx + rw - 4);
                        fill_rect_bgra(&mut pixels, w, h, caret_x, ry + 4, 1, (rh - 8).max(10), [0xF0, 0xF0, 0xF4, 0xFF]);
                    }
                }
                crate::nib::NibViewKind::Label => {
                    if !c.title.is_empty() {
                        let live_status_override: Option<String> = if has_cue_list
                            && ry >= (h as i32) - 40
                            && c.title.contains("cues in 1 list")
                        {
                            OUTLINE_ROW_DISPLAY.lock().values().map(|v| v.len()).max()
                                .map(|n| format!("{} {} in 1 list", n, if n == 1 { "cue" } else { "cues" }))
                        } else {
                            None
                        };
                        let label_text: &str = live_status_override.as_deref().unwrap_or(c.title.as_str());
                        if is_settings_tab_label {
                            let tw = darwin_gui::coretext::measure_text_px(12.5, label_text);
                            let tx = rx + ((rw - tw) / 2).max(8);
                            let ty = ry + (rh + 10) / 2;
                            darwin_gui::coretext::draw_text_bgra(
                                &mut pixels,
                                w,
                                h,
                                tx,
                                ty,
                                12.5,
                                [0xEC, 0xEC, 0xF0, 0xFF],
                                label_text,
                            );
                            continue;
                        }
                        if has_cue_list && c.title == "No Cue Selected" {
                            if active_selected_outline_row().is_some() {
                                // Cue Inspector is rendered by InspectorContainerView
                            } else if let Some((ix, iy, iw, ih)) = inspector_rect {
                                let custom_sy = WORKSPACE_SPLIT_Y.lock().get(&nswin).copied();
                                let irx = if custom_sy.is_some() { 0 } else { ix.round() as i32 };
                                let iry = custom_sy.map(|sy| sy + 5).unwrap_or_else(|| (h as f64 - (iy + ih)).round() as i32);
                                let irw = if custom_sy.is_some() { w as i32 } else { iw.round() as i32 };
                                let irh = custom_sy.map(|sy| ((h as i32) - 34 - (sy + 5)).max(48)).unwrap_or_else(|| ih.round() as i32);
                                let approx_w = (c.title.len() as i32) * 10;
                                darwin_gui::coretext::draw_text_bgra(
                                    &mut pixels,
                                    w,
                                    h,
                                    irx + (irw - approx_w) / 2,
                                    iry + irh / 2 + 6,
                                    18.0,
                                    [0x9A, 0x96, 0x96, 0xFF],
                                    label_text,
                                );
                            }
                        } else if has_cue_list
                            && matches!(
                                c.title.as_str(),
                                "Number" | "Name" | "Target" | "Pre-Wait" | "Duration" | "Post-Wait"
                            )
                            && controls.iter().any(|hc| {
                                hc.class_name == "CueListHeaderView"
                                    && ((h as f64 - (hc.y + hc.h)).round() as i32 - ry).abs() <= 28
                            })
                        {
                            // Already drawn cleanly by CueListHeaderView
                        } else if has_cue_list && ry <= 28 && c.title.contains("standby") {
                            let sx = 148;
                            let sw = ((w as i32) - sx - 12).max(200);
                            fill_rect_bgra(&mut pixels, w, h, sx, 8, sw, 24, [0x38, 0x35, 0x35, 0xFF]);
                            stroke_rect_bgra(&mut pixels, w, h, sx, 8, sw, 24, [0x4C, 0x48, 0x48, 0xFF]);
                            let standby_display = if c.title.contains("no cue on standby") {
                                active_selected_outline_row()
                                    .map(|r| {
                                        let nm = if r.name.is_empty() {
                                            if r.is_group { "(Untitled Group Cue)" } else { "(Untitled Cue)" }
                                        } else {
                                            r.name.as_str()
                                        };
                                        format!("{} • {}", r.number, nm)
                                    })
                                    .unwrap_or_else(|| c.title.clone())
                            } else {
                                c.title.clone()
                            };
                            let sb_col = if standby_display.contains("no cue on standby") {
                                [0xB4, 0xB0, 0xB0, 0xFF]
                            } else {
                                [0xF0, 0xF0, 0xF4, 0xFF]
                            };
                            darwin_gui::coretext::draw_text_bgra(
                                &mut pixels,
                                w,
                                h,
                                sx + 10,
                                24,
                                12.5,
                                sb_col,
                                &standby_display,
                            );
                        } else if has_cue_list && ry >= (h as i32) - 36 && c.title.contains("cue") {
                            let live_status = active_cue_list_outline()
                                .map(|(_, rows)| {
                                    let n = rows.len();
                                    format!("{n} {} in 1 list", if n == 1 { "cue" } else { "cues" })
                                })
                                .unwrap_or_else(|| c.title.clone());
                            let tw = darwin_gui::coretext::measure_text_px(12.0, &live_status);
                            let cx = ((w as i32) - tw) / 2;
                            darwin_gui::coretext::draw_text_bgra(
                                &mut pixels,
                                w,
                                h,
                                cx,
                                ry + 12,
                                12.0,
                                [0xC4, 0xC0, 0xC0, 0xFF],
                                &live_status,
                            );
                        } else {
                            let is_launcher_tab = matches!(c.title.as_str(), "Recent Workspaces" | "Templates");
                            let is_qlab_title = c.title.starts_with("QLab ") && c.title.len() <= 16;
                            let is_heading = is_qlab_title
                                || (!is_launcher_tab && c.h >= 34.0 && c.title.len() <= 20 && !c.title.contains('\n'));
                            let pre_font_sz: f64 = if c.font_size > 4.0 {
                                c.font_size
                            } else if is_heading {
                                24.0
                            } else if is_launcher_tab {
                                13.5
                            } else if c.h >= 26.0 || c.title.contains('\n') {
                                11.0
                            } else {
                                12.5
                            };
                            let single_line_px = darwin_gui::coretext::measure_text_px(pre_font_sz, &c.title);
                            let is_multiline = !is_heading
                                && !is_launcher_tab
                                && (c.title.contains('\n')
                                    || (c.h >= 26.0 && single_line_px > rw - 2)
                                    || (c.h >= 22.0 && single_line_px > rw + 4));
                            let font_sz = pre_font_sz;
                            let text_col = if is_multiline || (c.font_size > 0.0 && c.font_size <= 11.5 && c.h >= 24.0) {
                                [0xBC, 0xB8, 0xB8, 0xFF]
                            } else {
                                [0xF0, 0xF0, 0xF4, 0xFF]
                            };
                            if is_multiline {
                                let avail_w = (rw.min((w as i32) - rx - 8)).max(60);
                                let mut lines_out: Vec<String> = Vec::new();
                                for para in c.title.split('\n') {
                                    let mut cur = String::new();
                                    for word in para.split_whitespace() {
                                        if cur.is_empty() {
                                            cur.push_str(word);
                                        } else {
                                            let cand = format!("{cur} {word}");
                                            if darwin_gui::coretext::measure_text_px(font_sz, &cand) <= avail_w {
                                                cur = cand;
                                            } else {
                                                lines_out.push(cur);
                                                cur = word.to_string();
                                            }
                                        }
                                    }
                                    if !cur.is_empty() {
                                        lines_out.push(cur);
                                    }
                                }
                                let line_h = (font_sz * 1.15).round().max(11.0) as i32;
                                let mut ly = ry + (font_sz as i32);
                                let max_y = if has_settings_sidebar {
                                    (ry + rh + 14).min((h as i32) - 42)
                                } else {
                                    (ry + rh + 14).min((h as i32) - 4)
                                };
                                for ln in lines_out {
                                    if ly > max_y {
                                        break;
                                    }
                                    let ln_w = darwin_gui::coretext::measure_text_px(font_sz, &ln);
                                    let lx = match c.alignment {
                                        1 => rx + (rw - ln_w - 2).max(0),
                                        2 => rx + ((rw - ln_w) / 2).max(2),
                                        _ => rx + 2,
                                    };
                                    darwin_gui::coretext::draw_text_bgra(
                                        &mut pixels,
                                        w,
                                        h,
                                        lx,
                                        ly,
                                        font_sz,
                                        text_col,
                                        &ln,
                                    );
                                    ly += line_h;
                                }
                            } else {
                                let baseline = ry + ((rh as f64 + font_sz * 0.72) * 0.5) as i32;
                                let tw = darwin_gui::coretext::measure_text_px(font_sz, &c.title);
                                let lx = if is_launcher_tab || c.alignment == 2 {
                                    rx + ((rw - tw) / 2).max(2)
                                } else if c.alignment == 1 {
                                    rx + (rw - tw - 2).max(0)
                                } else {
                                    rx + 2
                                };
                                darwin_gui::coretext::draw_text_bgra(
                                    &mut pixels,
                                    w,
                                    h,
                                    lx,
                                    baseline,
                                    font_sz,
                                    text_col,
                                    &c.title,
                                );
                            }
                        }
                    }
                }
                crate::nib::NibViewKind::Button => {
                    super::widgets::paint_nib_button_control(
                        &mut pixels,
                        w,
                        h,
                        c,
                        rx,
                        ry,
                        rw,
                        rh,
                        has_cue_list,
                        in_inspector_band,
                    );
                }
            }
        }

        paint_qlab_workspace_overlay(&mut pixels, w, h, nswin, &controls, has_cue_list);

        if !cg_ctx.is_null() {
            if let Some(root_v) = view_for_window(nswin) {
                if let Some(root_layer) = VIEW_LAYERS.lock().get(&root_v).copied().filter(|&l| l != 0) {
                    let has_subs = CA_LAYERS
                        .lock()
                        .get(&root_layer)
                        .is_some_and(|st| !st.sublayers.is_empty());
                    if has_subs {
                        composite_calayer_tree(root_layer, cg_ctx, 0.0, 0.0, 1.0, 0);
                    }
                }
            }
            CURRENT_NS_GRAPHICS_CTX.with(|c| c.set(prev_gctx));
            darwin_gui::coregraphics::cg_context_release(cg_ctx);
        }

        let draw_ms = draw_t0
            .map(|dt| dt.elapsed().as_secs_f64() * 1000.0)
            .unwrap_or(0.0);
        let present_t0 = if trace_ui_perf {
            Some(std::time::Instant::now())
        } else {
            None
        };
        darwin_gui::x11_backend::present_bgra(
            wid,
            w as u32,
            h as u32,
            (w * 4) as u32,
            pixels.as_mut_ptr(),
        );
        if menubar::has_menubar(wid) {
            menubar::draw_menubar_for_window(wid, w as u32);
        }
        if let Some(pt0) = present_t0 {
            let present_ms = pt0.elapsed().as_secs_f64() * 1000.0;
            record_ui_perf(false, collect_ms, draw_ms, present_ms, w * h, w * h);
        }
        WINDOW_BACKING_PIXELS.lock().insert(nswin, (w, h, pixels));
    }
}

pub(in crate::objc) fn coalesce_dirty_rect(
    rects: &mut Vec<darwin_gui::coregraphics::CGRect>,
    r: darwin_gui::coregraphics::CGRect,
) -> bool {
    const PAD: f64 = 8.0;
    const MAX_RECTS: usize = 12;
    let mut cur = r;
    loop {
        let mut merged_idx = None;
        for (i, e) in rects.iter().enumerate() {
            let overlaps = cur.origin.x <= e.origin.x + e.size.width + PAD
                && cur.origin.x + cur.size.width + PAD >= e.origin.x
                && cur.origin.y <= e.origin.y + e.size.height + PAD
                && cur.origin.y + cur.size.height + PAD >= e.origin.y;
            if overlaps {
                merged_idx = Some(i);
                break;
            }
        }
        if let Some(i) = merged_idx {
            let e = rects.swap_remove(i);
            let x0 = e.origin.x.min(cur.origin.x);
            let y0 = e.origin.y.min(cur.origin.y);
            let x1 = (e.origin.x + e.size.width).max(cur.origin.x + cur.size.width);
            let y1 = (e.origin.y + e.size.height).max(cur.origin.y + cur.size.height);
            cur = darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: x0, y: y0 },
                size: darwin_gui::coregraphics::CGSize {
                    width: (x1 - x0).max(0.0),
                    height: (y1 - y0).max(0.0),
                },
            };
        } else {
            break;
        }
    }
    rects.push(cur);
    rects.len() <= MAX_RECTS
}

pub(in crate::objc) fn mark_window_dirty_rect(
    win: usize,
    view_rect: Option<(usize, darwin_gui::coregraphics::CGRect)>,
) {
    if !is_valid_ptr(win) {
        return;
    }
    let has_nib = NIB_WINDOW_CONTROLS.with(|m| m.contains_key(&win))
        || WINDOW_VIEWS.with(|m| m.contains_key(&win));
    if !has_nib {
        return;
    }
    match view_rect {
        None => {
            WINDOW_DIRTY_RECTS.lock().insert(win, None);
            NIB_WINDOWS_DIRTY.lock().insert(win);
        }
        Some((view, raw_r)) => {
            let r = sanitize_view_rect(raw_r);
            if r.size.width <= 0.0 || r.size.height <= 0.0 {
                return;
            }
            let already_dirty = NIB_WINDOWS_DIRTY.lock().contains(&win);
            let mut rects = WINDOW_DIRTY_RECTS.lock();
            if !already_dirty {
                rects.insert(win, Some((view, vec![r])));
            } else if let Some(Some((v0, list))) = rects.get_mut(&win) {
                if *v0 == view {
                    if !coalesce_dirty_rect(list, r) {
                        rects.insert(win, None);
                    }
                } else {
                    rects.insert(win, None);
                }
            } else {
                rects.insert(win, None);
            }
            drop(rects);
            NIB_WINDOWS_DIRTY.lock().insert(win);
        }
    }
}

#[cfg(test)]
mod dirty_rect_tests {
    use super::coalesce_dirty_rect;
    use darwin_gui::coregraphics::{CGPoint, CGRect, CGSize};

    fn rect(x: f64, y: f64, w: f64, h: f64) -> CGRect {
        CGRect {
            origin: CGPoint { x, y },
            size: CGSize { width: w, height: h },
        }
    }

    #[test]
    fn coalesce_dirty_rects_keeps_disjoint_and_merges_adjacent() {
        let mut rects = Vec::new();
        assert!(coalesce_dirty_rect(&mut rects, rect(1700.0, 500.0, 300.0, 20.0))); // playhead
        assert!(coalesce_dirty_rect(&mut rects, rect(0.0, 1380.0, 3400.0, 20.0))); // status bar
        assert_eq!(rects.len(), 2, "disjoint rects must stay separate");

        // Adjacent rect bridges playhead (within 8px pad)
        assert!(coalesce_dirty_rect(&mut rects, rect(1950.0, 524.0, 100.0, 15.0)));
        assert_eq!(rects.len(), 2);
        let merged = rects.iter().find(|r| r.origin.y < 600.0).unwrap();
        assert_eq!(merged.origin.x, 1700.0);
        assert_eq!(merged.origin.y, 500.0);
        assert_eq!(merged.size.width, 350.0);
        assert_eq!(merged.size.height, 39.0);
    }
}

pub(in crate::objc) fn mark_window_dirty(win: usize) {
    if !is_valid_ptr(win) {
        return;
    }
    let has_nib = NIB_WINDOW_CONTROLS.with(|m| m.contains_key(&win))
        || WINDOW_VIEWS.with(|m| m.contains_key(&win));
    if has_nib {
        WINDOW_DIRTY_RECTS.lock().insert(win, None);
        NIB_WINDOWS_DIRTY.lock()
            .insert(win);
    }
    if let Some(v) = view_for_window(win) {
        let layer = ensure_view_layer(v as *mut c_void);
        if !layer.is_null() {
            mark_layer_dirty(layer as usize);
        }
    }
}

pub fn flush_dirty_layers() {
    if FLUSHING_LAYERS.swap(true, Ordering::AcqRel) {
        return;
    }
    let _ = step_layer_animations(current_cf_absolute_time());
    let layers: Vec<usize> = {
        let mut dirty = DIRTY_LAYERS.lock().unwrap();
        core::mem::take(&mut *dirty)
    };
    let display_sel = sel_register_name(c"displayLayer:".as_ptr());
    for layer in layers {
        let view = LAYER_TO_VIEW.lock().get(&layer).copied()
            .or_else(|| {
                LAYER_DELEGATES.lock().get(&layer).copied()
            });
        let Some(v) = view else {
            continue;
        };
        let win = VIEW_TO_WINDOW.lock().get(&v).copied();
        let visible = win.is_some_and(|w| {
            WINDOW_VISIBLE.lock().get(&w).copied()
                == Some(true)
        });
        let hidden = VIEW_HIDDEN.lock().get(&v).copied()
            .unwrap_or(false);
        if !visible || hidden {
            continue;
        }
        let imp = resolve_macho_imp(v as *mut c_void, display_sel);
        if imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                unsafe { core::mem::transmute(imp) };
            f(v as *mut c_void, display_sel, layer as *mut c_void);
        }
    }
    FLUSHING_LAYERS.store(false, Ordering::Release);
    render_dirty_nib_windows();
}
