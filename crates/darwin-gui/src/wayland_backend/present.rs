use super::*;

// ---------------------------------------------------------------------------
// OpenGL/EGL child subsurface support (wl_subsurface + wl_egl_window)
// ---------------------------------------------------------------------------

pub fn create_gl_child_window(
    parent_win_id: u64,
    _visual_id: u32,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
) -> Option<u64> {
    with_wayland(|st| unsafe {
        if st.subcompositor.is_null() {
            return None;
        }
        let wl_egl = st.wl_egl.as_ref()?;
        let parent_win = st.windows.get(&parent_win_id)?;
        let parent_surface = parent_win.wl_surface;
        let top_inset = parent_win.top_inset;
        if parent_surface.is_null() {
            return None;
        }

        let mut sargs = [WlArgument::new_id()];
        let sub_wl_surface = st.marshal(
            st.compositor,
            WL_COMPOSITOR_CREATE_SURFACE,
            st.if_surface,
            0,
            &mut sargs,
        );
        if sub_wl_surface.is_null() {
            return None;
        }

        // Route pointer input through to the parent window surface.
        if !st.if_region.is_null() {
            let mut rargs = [WlArgument::new_id()];
            let region = st.marshal(
                st.compositor,
                WL_COMPOSITOR_CREATE_REGION,
                st.if_region,
                0,
                &mut rargs,
            );
            if !region.is_null() {
                let mut ir_args = [WlArgument::obj(region)];
                st.marshal(
                    sub_wl_surface,
                    WL_SURFACE_SET_INPUT_REGION,
                    core::ptr::null(),
                    0,
                    &mut ir_args,
                );
                st.marshal(
                    region,
                    WL_REGION_DESTROY,
                    core::ptr::null(),
                    WL_MARSHAL_FLAG_DESTROY,
                    &mut [],
                );
                st.marshal(sub_wl_surface, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
            }
        }

        let mut sub_args = [
            WlArgument::new_id(),
            WlArgument::obj(sub_wl_surface),
            WlArgument::obj(parent_surface),
        ];
        let wl_subsurface = st.marshal(
            st.subcompositor,
            WL_SUBCOMPOSITOR_GET_SUBSURFACE,
            st.if_subsurface,
            0,
            &mut sub_args,
        );
        if wl_subsurface.is_null() {
            st.marshal(sub_wl_surface, WL_SURFACE_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            return None;
        }

        // Desync so eglSwapBuffers presents immediately without waiting for parent commit.
        st.marshal(wl_subsurface, WL_SUBSURFACE_SET_DESYNC, core::ptr::null(), 0, &mut []);
        let mut pos_args = [
            WlArgument::int(x),
            WlArgument::int(y.saturating_add(top_inset as i32)),
        ];
        st.marshal(wl_subsurface, WL_SUBSURFACE_SET_POSITION, core::ptr::null(), 0, &mut pos_args);

        let cw = w.max(1);
        let ch = h.max(1);
        let wl_egl_window = (wl_egl.window_create)(sub_wl_surface, cw as c_int, ch as c_int);
        if wl_egl_window.is_null() {
            st.marshal(wl_subsurface, WL_SUBSURFACE_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            st.marshal(sub_wl_surface, WL_SURFACE_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            return None;
        }

        st.marshal(parent_surface, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
        (st.wl_display_flush)(st.display);

        let handle = wl_egl_window as usize as u64;
        st.gl_subsurfaces.insert(
            handle,
            GlSubsurface {
                wl_surface: sub_wl_surface,
                wl_subsurface,
                wl_egl_window,
                parent_win_id,
                x,
                y,
                w: cw,
                h: ch,
                last_top_inset: top_inset,
            },
        );
        Some(handle)
    })
    .flatten()
}

pub fn map_gl_child_window(child_handle: u64) {
    if child_handle == 0 {
        return;
    }
    let _ = with_wayland(|st| unsafe {
        if let Some(sub) = st.gl_subsurfaces.get(&child_handle) {
            if let Some(parent) = st.windows.get(&sub.parent_win_id) {
                let mut pos_args = [
                    WlArgument::int(sub.x),
                    WlArgument::int(sub.y.saturating_add(parent.top_inset as i32)),
                ];
                st.marshal(sub.wl_subsurface, WL_SUBSURFACE_SET_POSITION, core::ptr::null(), 0, &mut pos_args);
                st.marshal(parent.wl_surface, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
                (st.wl_display_flush)(st.display);
            }
        }
    });
}

pub fn unmap_gl_child_window(child_handle: u64) {
    if child_handle == 0 {
        return;
    }
    let _ = with_wayland(|st| unsafe {
        if let Some(sub) = st.gl_subsurfaces.get(&child_handle) {
            let mut aargs = [WlArgument::obj(core::ptr::null_mut()), WlArgument::int(0), WlArgument::int(0)];
            st.marshal(sub.wl_surface, WL_SURFACE_ATTACH, core::ptr::null(), 0, &mut aargs);
            st.marshal(sub.wl_surface, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
            (st.wl_display_flush)(st.display);
        }
    });
}

pub fn update_gl_child_window(
    child_handle: u64,
    parent_win_id: u64,
    x: i32,
    y: i32,
    w: u32,
    h: u32,
) {
    if child_handle == 0 {
        return;
    }
    let _ = with_wayland(|st| unsafe {
        let top_inset = st.windows.get(&parent_win_id).map(|p| p.top_inset).unwrap_or(0);
        let parent_surface = st
            .windows
            .get(&parent_win_id)
            .map(|p| p.wl_surface)
            .unwrap_or(core::ptr::null_mut());
        let resize_fn = st.wl_egl.as_ref().map(|e| e.window_resize);
        if let Some(sub) = st.gl_subsurfaces.get_mut(&child_handle) {
            let cw = w.max(1);
            let ch = h.max(1);
            if sub.parent_win_id == parent_win_id
                && sub.x == x
                && sub.y == y
                && sub.w == cw
                && sub.h == ch
                && sub.last_top_inset == top_inset
            {
                return;
            }
            sub.parent_win_id = parent_win_id;
            sub.x = x;
            sub.y = y;
            sub.w = cw;
            sub.h = ch;
            sub.last_top_inset = top_inset;
            let mut pos_args = [
                WlArgument::int(x),
                WlArgument::int(y.saturating_add(top_inset as i32)),
            ];
            let sub_proxy = sub.wl_subsurface;
            let egl_win = sub.wl_egl_window;
            st.marshal(sub_proxy, WL_SUBSURFACE_SET_POSITION, core::ptr::null(), 0, &mut pos_args);
            if let Some(resize) = resize_fn {
                resize(egl_win, cw as c_int, ch as c_int, 0, 0);
            }
            if !parent_surface.is_null() {
                st.marshal(parent_surface, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
            }
            (st.wl_display_flush)(st.display);
        }
    });
}

pub fn destroy_gl_child_window(child_handle: u64) {
    if child_handle == 0 {
        return;
    }
    let _ = with_wayland(|st| unsafe {
        if let Some(sub) = st.gl_subsurfaces.remove(&child_handle) {
            if let Some(ref egl) = st.wl_egl {
                (egl.window_destroy)(sub.wl_egl_window);
            }
            st.marshal(sub.wl_subsurface, WL_SUBSURFACE_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            st.marshal(sub.wl_surface, WL_SURFACE_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            (st.wl_display_flush)(st.display);
        }
    });
}

// ---------------------------------------------------------------------------
// Pixel presentation & capture
// ---------------------------------------------------------------------------

pub(super) fn blit_into_canvas(
    win: &mut WlWindow,
    dest_x: i32,
    dest_y: i32,
    width: u32,
    height: u32,
    bytes_per_row: u32,
    pixels: *const u8,
) {
    WaylandState::ensure_canvas(win);
    let cw = win.canvas_w as i32;
    let ch = win.canvas_h as i32;
    let src_bpr = bytes_per_row as usize;
    let dst_bpr = (win.canvas_w as usize) * 4;
    let mut min_x = cw;
    let mut min_y = ch;
    let mut max_x = 0i32;
    let mut max_y = 0i32;
    for row in 0..height as i32 {
        let dy = dest_y + row;
        if dy < 0 || dy >= ch {
            continue;
        }
        let start_x = dest_x.max(0);
        let end_x = (dest_x + width as i32).min(cw);
        if start_x >= end_x {
            continue;
        }
        let src_col = (start_x - dest_x) as usize;
        let copy_bytes = ((end_x - start_x) as usize) * 4;
        let src_off = (row as usize) * src_bpr + src_col * 4;
        let dst_off = (dy as usize) * dst_bpr + (start_x as usize) * 4;
        if dst_off + copy_bytes <= win.canvas.len() {
            let src_slice = unsafe { core::slice::from_raw_parts(pixels.add(src_off), copy_bytes) };
            win.canvas[dst_off..dst_off + copy_bytes].copy_from_slice(src_slice);
            min_x = min_x.min(start_x);
            min_y = min_y.min(dy);
            max_x = max_x.max(end_x);
            max_y = max_y.max(dy + 1);
        }
    }
    if min_x < max_x && min_y < max_y {
        let rect = (min_x, min_y, max_x - min_x, max_y - min_y);
        if !win.dirty {
            win.dirty_rect = Some(rect);
        } else if let Some((ox, oy, ow, oh)) = win.dirty_rect {
            let ux0 = ox.min(rect.0);
            let uy0 = oy.min(rect.1);
            let ux1 = (ox + ow).max(rect.0 + rect.2);
            let uy1 = (oy + oh).max(rect.1 + rect.3);
            win.dirty_rect = Some((ux0, uy0, ux1 - ux0, uy1 - uy0));
        }
        for b in &mut win.buffers {
            b.damage.union_rect(rect);
        }
        win.dirty = true;
    }
}

/// Blit a 32-bit BGRA pixel buffer at `(dest_x, dest_y)` inside a Wayland window.
pub fn present_bgra_region(
    win_id: u64,
    dest_x: i32,
    dest_y: i32,
    width: u32,
    height: u32,
    bytes_per_row: u32,
    pixels: *mut u8,
) {
    if pixels.is_null() || width == 0 || height == 0 {
        return;
    }
    let _ = with_wayland(|st| unsafe {
        let _ = (st.wl_display_dispatch_pending)(st.display);
        if let Some(win) = st.windows.get_mut(&win_id) {
            blit_into_canvas(win, dest_x, dest_y, width, height, bytes_per_row, pixels);
        }
        st.commit_window_canvas(win_id);
    });
}

/// Blit multiple disjoint 32-bit BGRA regions into a Wayland window and commit once atomically.
pub fn present_bgra_regions(
    win_id: u64,
    regions: &[(i32, i32, u32, u32, u32, *const u8)],
) {
    if regions.is_empty() {
        return;
    }
    let _ = with_wayland(|st| unsafe {
        let _ = (st.wl_display_dispatch_pending)(st.display);
        let mut any = false;
        let mut dmg_rects = Vec::with_capacity(regions.len());
        if let Some(win) = st.windows.get_mut(&win_id) {
            for &(dest_x, dest_y, width, height, bytes_per_row, pixels) in regions {
                if pixels.is_null() || width == 0 || height == 0 {
                    continue;
                }
                blit_into_canvas(win, dest_x, dest_y, width, height, bytes_per_row, pixels);
                dmg_rects.push((dest_x, dest_y, width as i32, height as i32));
                any = true;
            }
        }
        if any {
            st.commit_window_canvas_with_damage(win_id, Some(&dmg_rects));
        }
    });
}

/// Scale-blit a BGRA frame into `win.canvas` preserving aspect ratio, centered on opaque black
/// when `(width, height)` differs from the compositor's configured canvas size (e.g., 1920x1080
/// video on a 3440x1440 fullscreen display).
pub(super) fn blit_fit_into_canvas(
    win: &mut WlWindow,
    width: u32,
    height: u32,
    bytes_per_row: u32,
    pixels: *const u8,
) {
    WaylandState::ensure_canvas(win);
    let top_inset = win.top_inset as i32;
    let cw = win.canvas_w;
    let ch = win.canvas_h.saturating_sub(win.top_inset);
    if cw == 0 || ch == 0 || width == 0 || height == 0 {
        return;
    }
    if cw == width && ch == height {
        blit_into_canvas(win, 0, top_inset, width, height, bytes_per_row, pixels);
        return;
    }

    // Fill active region with opaque black for clean letterbox/pillarbox
    let dst_bpr = (win.canvas_w as usize) * 4;
    let start_row = win.top_inset as usize;
    let end_row = (start_row + ch as usize).min(win.canvas_h as usize);
    for row in start_row..end_row {
        let base = row * dst_bpr;
        for px in win.canvas[base..base + dst_bpr].chunks_exact_mut(4) {
            px[0] = 0;
            px[1] = 0;
            px[2] = 0;
            px[3] = 0xFF;
        }
    }

    // Compute aspect-preserving target rectangle centered inside (cw, ch)
    let scale = (cw as f64 / width as f64).min(ch as f64 / height as f64);
    let dst_w = ((width as f64 * scale).round() as u32).clamp(1, cw);
    let dst_h = ((height as f64 * scale).round() as u32).clamp(1, ch);
    let off_x = ((cw - dst_w) / 2) as usize;
    let off_y = start_row + ((ch - dst_h) / 2) as usize;

    let src_bpr = bytes_per_row as usize;
    let src_total = src_bpr.saturating_mul(height as usize);
    let src_slice = unsafe { core::slice::from_raw_parts(pixels, src_total) };

    // Precompute X source offsets in bytes for fast inner loop
    let mut x_map: Vec<usize> = Vec::with_capacity(dst_w as usize);
    for dx in 0..dst_w as usize {
        let sx = ((dx as u64 * width as u64) / dst_w as u64).min((width - 1) as u64) as usize;
        x_map.push(sx * 4);
    }

    for dy in 0..dst_h as usize {
        let sy = ((dy as u64 * height as u64) / dst_h as u64).min((height - 1) as u64) as usize;
        let src_row = sy * src_bpr;
        let dst_row = (off_y + dy) * dst_bpr + off_x * 4;
        if dst_row + (dst_w as usize) * 4 > win.canvas.len() {
            continue;
        }
        for (dx, &sx_off) in x_map.iter().enumerate() {
            let s = src_row + sx_off;
            let d = dst_row + dx * 4;
            if s + 4 <= src_slice.len() {
                win.canvas[d] = src_slice[s];
                win.canvas[d + 1] = src_slice[s + 1];
                win.canvas[d + 2] = src_slice[s + 2];
                win.canvas[d + 3] = 0xFF;
            }
        }
    }
    for b in &mut win.buffers {
        b.damage = SlotDamage::Full;
    }
    win.dirty_rect = None;
    win.dirty = true;
}

/// Blit a 32-bit BGRA video frame to a Wayland stage window, scaling and centering on black
/// whenever the compositor's fullscreen surface size differs from `(width, height)`.
pub fn present_bgra_fit(win_id: u64, width: u32, height: u32, bytes_per_row: u32, pixels: *mut u8) {
    if pixels.is_null() || width == 0 || height == 0 {
        return;
    }
    let _ = with_wayland(|st| unsafe {
        let _ = (st.wl_display_dispatch_pending)(st.display);
        if let Some(win) = st.windows.get_mut(&win_id) {
            blit_fit_into_canvas(win, width, height, bytes_per_row, pixels);
        }
        st.commit_window_canvas(win_id);
    });
}

/// Blit a 32-bit BGRA pixel buffer to a Wayland window below any top menu inset.
pub fn present_bgra(win_id: u64, width: u32, height: u32, bytes_per_row: u32, pixels: *mut u8) {
    if pixels.is_null() || width == 0 || height == 0 {
        return;
    }
    let _ = with_wayland(|st| unsafe {
        let _ = (st.wl_display_dispatch_pending)(st.display);
        if let Some(win) = st.windows.get_mut(&win_id) {
            let top_inset = win.top_inset as i32;
            blit_into_canvas(win, 0, top_inset, width, height, bytes_per_row, pixels);
            if let Some(dump_dir) = {
                static DUMP_DIR: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
                DUMP_DIR
                    .get_or_init(|| {
                        std::env::var("MACRUN_DUMP_FRAMES_DIR")
                            .ok()
                            .filter(|s| !s.is_empty())
                    })
                    .as_deref()
            } {
                if !dump_dir.is_empty() {
                    static DUMP_COUNTS: Mutex<Option<HashMap<u64, u32>>> = Mutex::new(None);
                    let count = {
                        let mut g = DUMP_COUNTS.lock().unwrap();
                        let m = g.get_or_insert_with(HashMap::new);
                        let c = m.entry(win_id).or_insert(0);
                        *c += 1;
                        *c
                    };
                    if count <= 8 {
                        let _ = std::fs::create_dir_all(&dump_dir);
                        let slice = core::slice::from_raw_parts(
                            pixels,
                            (bytes_per_row as usize).saturating_mul(height as usize),
                        );
                        let mut rgb = Vec::with_capacity((width as usize) * (height as usize) * 3 + 32);
                        let header = format!("P6\n{width} {height}\n255\n");
                        rgb.extend_from_slice(header.as_bytes());
                        for y in 0..height as usize {
                            let row_off = y * (bytes_per_row as usize);
                            for x in 0..width as usize {
                                let p = row_off + x * 4;
                                if p + 3 <= slice.len() {
                                    rgb.push(slice[p + 2]);
                                    rgb.push(slice[p + 1]);
                                    rgb.push(slice[p]);
                                }
                            }
                        }
                        let out_path = std::path::Path::new(&dump_dir)
                            .join(format!("win_{win_id}_frame_{count}.ppm"));
                        let _ = std::fs::write(out_path, rgb);
                    }
                }
            }
        }
        st.commit_window_canvas(win_id);
    });
}

/// Capture the visible content region of `win_id` as tightly packed 32-bit BGRA bytes.
pub fn capture_window_bgra(win_id: u64) -> Option<(u32, u32, Vec<u8>)> {
    with_wayland(|st| {
        let win = st.windows.get(&win_id)?;
        if !win.visible || win.canvas_w == 0 || win.canvas_h <= win.top_inset {
            return None;
        }
        let cap_w = win.canvas_w;
        let cap_h = win.canvas_h.saturating_sub(win.top_inset);
        let stride = (cap_w as usize) * 4;
        let start = (win.top_inset as usize) * stride;
        let end = start + (cap_h as usize) * stride;
        if end > win.canvas.len() {
            return None;
        }
        Some((cap_w, cap_h, win.canvas[start..end].to_vec()))
    })
    .flatten()
}

/// Drain pending Wayland events without blocking and translate them into `X11Event`s.
pub fn pump_events() -> Vec<X11Event> {
    with_wayland(|st| unsafe {
        st.pump_nonblocking();
        core::mem::take(&mut st.events)
    })
    .unwrap_or_default()
}
