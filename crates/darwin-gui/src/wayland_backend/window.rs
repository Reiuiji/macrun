use super::*;

// ---------------------------------------------------------------------------
// Initialization
// ---------------------------------------------------------------------------

pub(super) fn init_wayland() -> Option<Box<WaylandState>> {
    // Require WAYLAND_DISPLAY or WAYLAND_SOCKET so we don't accidentally probe a
    // stale socket when the caller intentionally runs headless or X11-only.
    let has_wl_env = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty())
        || std::env::var_os("WAYLAND_SOCKET").is_some_and(|v| !v.is_empty());
    if !has_wl_env {
        return None;
    }

    const RTLD_LAZY: c_int = 1;
    let lib = unsafe { dlopen(c"libwayland-client.so.0".as_ptr(), RTLD_LAZY) };
    if lib.is_null() {
        return None;
    }

    unsafe {
        let wl_display_connect: FnWlDisplayConnect = load_sym(lib, c"wl_display_connect")?;
        let wl_display_get_fd: FnWlDisplayGetFd = load_sym(lib, c"wl_display_get_fd")?;
        let wl_display_flush: FnWlDisplayFlush = load_sym(lib, c"wl_display_flush")?;
        let wl_display_roundtrip: FnWlDisplayRoundtrip = load_sym(lib, c"wl_display_roundtrip")?;
        let wl_display_dispatch_pending: FnWlDisplayDispatchPending =
            load_sym(lib, c"wl_display_dispatch_pending")?;
        let wl_display_prepare_read: FnWlDisplayPrepareRead =
            load_sym(lib, c"wl_display_prepare_read")?;
        let wl_display_cancel_read: FnWlDisplayCancelRead =
            load_sym(lib, c"wl_display_cancel_read")?;
        let wl_display_read_events: FnWlDisplayReadEvents =
            load_sym(lib, c"wl_display_read_events")?;
        let wl_proxy_marshal_array_flags: FnWlProxyMarshalArrayFlags =
            load_sym(lib, c"wl_proxy_marshal_array_flags")?;
        let wl_proxy_add_dispatcher: FnWlProxyAddDispatcher =
            load_sym(lib, c"wl_proxy_add_dispatcher")?;
        let wl_proxy_get_version: FnWlProxyGetVersion = load_sym(lib, c"wl_proxy_get_version")?;

        let if_registry: *const WlInterface = dlsym(lib, c"wl_registry_interface".as_ptr()) as *const WlInterface;
        let if_compositor: *const WlInterface = dlsym(lib, c"wl_compositor_interface".as_ptr()) as *const WlInterface;
        let if_subcompositor: *const WlInterface = dlsym(lib, c"wl_subcompositor_interface".as_ptr()) as *const WlInterface;
        let if_subsurface: *const WlInterface = dlsym(lib, c"wl_subsurface_interface".as_ptr()) as *const WlInterface;
        let if_surface: *const WlInterface = dlsym(lib, c"wl_surface_interface".as_ptr()) as *const WlInterface;
        let if_region: *const WlInterface = dlsym(lib, c"wl_region_interface".as_ptr()) as *const WlInterface;
        let if_shm: *const WlInterface = dlsym(lib, c"wl_shm_interface".as_ptr()) as *const WlInterface;
        let if_shm_pool: *const WlInterface = dlsym(lib, c"wl_shm_pool_interface".as_ptr()) as *const WlInterface;
        let if_buffer: *const WlInterface = dlsym(lib, c"wl_buffer_interface".as_ptr()) as *const WlInterface;
        let if_seat: *const WlInterface = dlsym(lib, c"wl_seat_interface".as_ptr()) as *const WlInterface;
        let if_pointer: *const WlInterface = dlsym(lib, c"wl_pointer_interface".as_ptr()) as *const WlInterface;
        let if_keyboard: *const WlInterface = dlsym(lib, c"wl_keyboard_interface".as_ptr()) as *const WlInterface;
        let if_output: *const WlInterface = dlsym(lib, c"wl_output_interface".as_ptr()) as *const WlInterface;
        let if_data_device_manager: *const WlInterface =
            dlsym(lib, c"wl_data_device_manager_interface".as_ptr()) as *const WlInterface;
        let if_data_device: *const WlInterface =
            dlsym(lib, c"wl_data_device_interface".as_ptr()) as *const WlInterface;
        if if_registry.is_null()
            || if_compositor.is_null()
            || if_surface.is_null()
            || if_shm.is_null()
            || if_shm_pool.is_null()
            || if_buffer.is_null()
            || if_seat.is_null()
            || if_pointer.is_null()
            || if_keyboard.is_null()
            || if_output.is_null()
        {
            return None;
        }

        let display = wl_display_connect(core::ptr::null());
        if display.is_null() {
            return None;
        }
        let fd = wl_display_get_fd(display);

        // Optional libwayland-egl.so.1 for OpenGL/CGL subsurfaces
        let egl_lib = dlopen(c"libwayland-egl.so.1".as_ptr(), RTLD_LAZY);
        let wl_egl = if !egl_lib.is_null() {
            (|| -> Option<WlEglFns> {
                Some(WlEglFns {
                    window_create: load_sym(egl_lib, c"wl_egl_window_create")?,
                    window_destroy: load_sym(egl_lib, c"wl_egl_window_destroy")?,
                    window_resize: load_sym(egl_lib, c"wl_egl_window_resize")?,
                })
            })()
        } else {
            None
        };

        // Optional libxkbcommon.so.0 for full XKB keymap translation
        let xkb_lib = dlopen(c"libxkbcommon.so.0".as_ptr(), RTLD_LAZY);
        let xkb_fns = if !xkb_lib.is_null() {
            (|| -> Option<XkbFns> {
                Some(XkbFns {
                    context_new: load_sym(xkb_lib, c"xkb_context_new")?,
                    _context_unref: load_sym(xkb_lib, c"xkb_context_unref")?,
                    keymap_new_from_string: load_sym(xkb_lib, c"xkb_keymap_new_from_string")?,
                    keymap_unref: load_sym(xkb_lib, c"xkb_keymap_unref")?,
                    state_new: load_sym(xkb_lib, c"xkb_state_new")?,
                    state_unref: load_sym(xkb_lib, c"xkb_state_unref")?,
                    state_update_mask: load_sym(xkb_lib, c"xkb_state_update_mask")?,
                    state_key_get_one_sym: load_sym(xkb_lib, c"xkb_state_key_get_one_sym")?,
                    state_key_get_utf8: load_sym(xkb_lib, c"xkb_state_key_get_utf8")?,
                    state_mod_name_is_active: load_sym(xkb_lib, c"xkb_state_mod_name_is_active")?,
                })
            })()
        } else {
            None
        };
        let xkb_ctx = xkb_fns
            .as_ref()
            .map(|f| (f.context_new)(0))
            .unwrap_or(core::ptr::null_mut());

        let xdg = build_xdg_interfaces(if_surface, if_seat, if_output);

        let mut state = Box::new(WaylandState {
            display,
            fd,
            wl_display_flush,
            wl_display_roundtrip,
            wl_display_dispatch_pending,
            wl_display_prepare_read,
            wl_display_cancel_read,
            wl_display_read_events,
            wl_proxy_marshal_array_flags,
            wl_proxy_add_dispatcher,
            wl_proxy_get_version,
            if_compositor,
            if_subcompositor,
            if_subsurface,
            if_surface,
            if_region,
            if_shm,
            if_shm_pool,
            if_buffer,
            if_seat,
            if_pointer,
            if_keyboard,
            if_output,
            if_data_device_manager,
            if_data_device,
            xdg,
            wl_egl,
            xkb_fns,
            xkb_ctx,
            xkb_keymap: core::ptr::null_mut(),
            xkb_state: core::ptr::null_mut(),
            registry: core::ptr::null_mut(),
            compositor: core::ptr::null_mut(),
            compositor_version: 1,
            subcompositor: core::ptr::null_mut(),
            shm: core::ptr::null_mut(),
            xdg_wm_base: core::ptr::null_mut(),
            decoration_manager: core::ptr::null_mut(),
            seat: core::ptr::null_mut(),
            pointer: core::ptr::null_mut(),
            keyboard: core::ptr::null_mut(),
            data_device_manager: core::ptr::null_mut(),
            data_device: core::ptr::null_mut(),
            data_offers: HashMap::new(),
            dnd_active_offer: core::ptr::null_mut(),
            dnd_active_serial: 0,
            dnd_focus_win: None,
            dnd_focus_offset: (0, 0),
            dnd_pos: (0, 0),
            outputs: Vec::new(),
            output_infos: Vec::new(),
            screen_width: 1920,
            screen_height: 1080,
            next_win_id: 1,
            windows: HashMap::new(),
            surface_to_id: HashMap::new(),
            xdg_surface_to_id: HashMap::new(),
            xdg_toplevel_to_id: HashMap::new(),
            xdg_popup_to_id: HashMap::new(),
            gl_subsurfaces: HashMap::new(),
            pointer_focus_win: None,
            pointer_focus_offset: (0, 0),
            pointer_x: 0,
            pointer_y: 0,
            keyboard_focus_win: None,
            last_active_toplevel: None,
            mod_state: 0,
            events: Vec::new(),
        });

        let mut reg_args = [WlArgument::new_id()];
        let reg = state.marshal(display, WL_DISPLAY_GET_REGISTRY, if_registry, 0, &mut reg_args);
        if reg.is_null() {
            return None;
        }
        state.registry = reg;
        state.add_dispatcher(reg, dispatch_registry);

        // Two roundtrips: 1st discovers globals (compositor, shm, xdg_wm_base, seat, outputs),
        // 2nd receives wl_output::mode and wl_seat::capabilities (+ keymap).
        (state.wl_display_roundtrip)(display);
        (state.wl_display_roundtrip)(display);

        if state.compositor.is_null() || state.shm.is_null() || state.xdg_wm_base.is_null() {
            return None;
        }

        if {
            static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
        } {
            eprintln!(
                "[macrun-gui] Wayland initialized ({}x{}, subcompositor={}, deco={}, wl_egl={}, xkb={})",
                state.screen_width,
                state.screen_height,
                !state.subcompositor.is_null(),
                !state.decoration_manager.is_null(),
                state.wl_egl.is_some(),
                !state.xkb_ctx.is_null(),
            );
        }

        Some(state)
    }
}

pub(super) fn with_wayland<R>(f: impl FnOnce(&mut WaylandState) -> R) -> Option<R> {
    let mut guard = WAYLAND.lock().unwrap();
    let slot = guard.get_or_insert_with(init_wayland);
    slot.as_deref_mut().map(f)
}

/// Returns `true` if a live Wayland compositor connection can be established.
pub fn is_available() -> bool {
    with_wayland(|_| true).unwrap_or(false)
}

/// Return the raw `struct wl_display *` pointer when Wayland is initialized.
pub fn wayland_display_ptr() -> Option<*mut c_void> {
    with_wayland(|st| st.display)
}

/// Query host primary screen dimensions (falls back to 1920x1080 when headless).
pub fn screen_dimensions() -> (f64, f64) {
    with_wayland(|st| (st.screen_width as f64, st.screen_height as f64)).unwrap_or((1920.0, 1080.0))
}

pub(super) fn normalize_displays(mut infos: Vec<HostDisplayInfo>) -> Vec<HostDisplayInfo> {
    if infos.is_empty() {
        return infos;
    }
    let origin_x = infos[0].x;
    let origin_y = infos[0].y;
    for (i, info) in infos.iter_mut().enumerate() {
        info.display_id = (i as u32) + 1;
        info.is_main = i == 0;
        info.x = info.x.saturating_sub(origin_x);
        info.y = info.y.saturating_sub(origin_y);
        if !info.model.is_empty() && !info.name.contains(&info.model) {
            let clean_model = info
                .model
                .strip_prefix(&format!("{}-", info.name))
                .unwrap_or(&info.model);
            info.name = format!("{} ({})", info.name, clean_model);
        }
    }
    for i in 1..infos.len() {
        let collides = infos[..i]
            .iter()
            .any(|prev| prev.x == infos[i].x && prev.y == infos[i].y);
        if collides {
            let max_right = infos[..i]
                .iter()
                .map(|prev| prev.x.saturating_add(prev.width as i32))
                .max()
                .unwrap_or(0);
            infos[i].x = max_right;
            infos[i].y = 0;
        }
    }
    infos
}

/// Enumerate all connected Wayland `wl_output` displays with geometry, refresh rate, and names.
pub fn list_displays() -> Vec<HostDisplayInfo> {
    with_wayland(|st| {
        if st.output_infos.is_empty() {
            return vec![HostDisplayInfo {
                display_id: 1,
                name: "Built-in Display".to_string(),
                make: String::new(),
                model: String::new(),
                x: 0,
                y: 0,
                width: st.screen_width.max(640) as u32,
                height: st.screen_height.max(480) as u32,
                refresh_hz: 60.0,
                phys_w_mm: 508,
                phys_h_mm: 286,
                scale: 1.0,
                is_main: true,
            }];
        }
        let raw: Vec<HostDisplayInfo> = st.output_infos.iter().map(|rec| rec.info.clone()).collect();
        normalize_displays(raw)
    })
    .unwrap_or_default()
}

/// Request `xdg_toplevel::set_fullscreen` onto a specific Wayland display (`display_id` 1-based).
pub fn set_window_fullscreen_on_display(win_id: u64, display_id: u32) {
    let _ = with_wayland(|st| unsafe {
        let out_ptr = st
            .output_infos
            .get(display_id.saturating_sub(1) as usize)
            .map(|r| r.proxy)
            .unwrap_or(core::ptr::null_mut());
        let (xdg_toplevel, wl_surface) = if let Some(win) = st.windows.get_mut(&win_id) {
            win.fullscreen_display_id = Some(display_id);
            (win.xdg_toplevel, win.wl_surface)
        } else {
            return;
        };
        if !xdg_toplevel.is_null() {
            let mut args = [WlArgument::obj(out_ptr)];
            let _ = st.marshal(
                xdg_toplevel,
                XDG_TOPLEVEL_SET_FULLSCREEN,
                core::ptr::null(),
                0,
                &mut args,
            );
            if !wl_surface.is_null() {
                let _ = st.marshal(wl_surface, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
            }
            (st.wl_display_roundtrip)(st.display);
        }
    });
}

/// Show a window directly in fullscreen on a specific Wayland display (`display_id` 1-based).
/// Issues `xdg_toplevel::set_fullscreen` before the initial xdg-shell commit so compositors
/// (such as KWin/Mutter) map the surface fullscreen on the exact target output immediately.
pub fn show_window_fullscreen_on_display(win_id: u64, display_id: u32) {
    let _ = with_wayland(|st| unsafe {
        let need_reattach = if let Some(win) = st.windows.get_mut(&win_id) {
            let prev = win.fullscreen_display_id;
            win.fullscreen_display_id = Some(display_id);
            win.visible = true;
            !win.xdg_surface.is_null() && (prev != Some(display_id) || !win.xdg_popup.is_null())
        } else {
            return;
        };
        if need_reattach {
            st.detach_xdg_role(win_id);
        }
        let needs_role = st
            .windows
            .get(&win_id)
            .is_some_and(|w| w.xdg_surface.is_null());
        if {
            static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
        } {
            eprintln!(
                "[macrun-gui] Wayland show_window_fullscreen(id={win_id}, display_id={display_id}, needs_role={needs_role})"
            );
        }
        if needs_role {
            st.attach_xdg_role(win_id);
        }
        st.commit_window_canvas(win_id);
    });
}

/// Exit fullscreen for a Wayland toplevel window.
pub fn unset_window_fullscreen(win_id: u64) {
    let _ = with_wayland(|st| unsafe {
        let (xdg_toplevel, wl_surface) = if let Some(win) = st.windows.get_mut(&win_id) {
            if win.fullscreen_display_id.is_none() {
                return;
            }
            win.fullscreen_display_id = None;
            (win.xdg_toplevel, win.wl_surface)
        } else {
            return;
        };
        if !xdg_toplevel.is_null() {
            let _ = st.marshal(
                xdg_toplevel,
                XDG_TOPLEVEL_UNSET_FULLSCREEN,
                core::ptr::null(),
                0,
                &mut [],
            );
            if !wl_surface.is_null() {
                let _ = st.marshal(wl_surface, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
            }
            (st.wl_display_flush)(st.display);
        }
    });
}

/// Returns `true` when `win_id` is visible and has a configured `xdg_surface`.
/// Used by the OpenGL backend to avoid presenting to hidden/unmapped Wayland subsurfaces.
pub fn is_window_visible_and_configured(win_id: u64) -> bool {
    with_wayland(|st| {
        st.windows
            .get(&win_id)
            .is_some_and(|w| w.visible && !w.xdg_surface.is_null() && w.configured)
    })
    .unwrap_or(false)
}

pub fn create_window(x: i32, y: i32, w: u32, h: u32, title: &str) -> u64 {
    create_window_ex(x, y, w, h, title, false, 0)
}

pub fn create_window_ex(
    x: i32,
    y: i32,
    content_w: u32,
    content_h: u32,
    title: &str,
    override_redirect: bool,
    top_inset: u32,
) -> u64 {
    with_wayland(|st| unsafe {
        let mut sargs = [WlArgument::new_id()];
        let wl_surface = st.marshal(
            st.compositor,
            WL_COMPOSITOR_CREATE_SURFACE,
            st.if_surface,
            0,
            &mut sargs,
        );
        if wl_surface.is_null() {
            return 0;
        }
        let id = st.next_win_id;
        st.next_win_id += 1;
        let cw = content_w.max(1);
        let ch = content_h.max(1);
        let mut win = WlWindow {
            wl_surface,
            xdg_surface: core::ptr::null_mut(),
            xdg_toplevel: core::ptr::null_mut(),
            xdg_popup: core::ptr::null_mut(),
            decoration: core::ptr::null_mut(),
            override_redirect,
            visible: false,
            configured: false,
            dirty: true,
            dirty_rect: None,
            pos: (x, y),
            content_size: (cw, ch),
            pending_config_size: None,
            pending_config_forced: false,
            recent_committed_sizes: Vec::new(),
            top_inset,
            title: title.to_string(),
            fullscreen_display_id: None,
            popup_parent: None,
            canvas: Vec::new(),
            canvas_w: 0,
            canvas_h: 0,
            buffers: Vec::new(),
        };
        WaylandState::ensure_canvas(&mut win);
        st.surface_to_id.insert(wl_surface as usize, id);
        st.windows.insert(id, win);
        if {
            static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
        } {
            eprintln!(
                "[macrun-gui] Wayland create_window_ex(id={id}, pos=({x},{y}), {cw}x{ch}, top_inset={top_inset}, override_redirect={override_redirect}, title={title:?})"
            );
        }
        id
    })
    .unwrap_or(0)
}

pub fn show_window(win_id: u64) {
    let _ = with_wayland(|st| unsafe {
        let Some(win) = st.windows.get_mut(&win_id) else {
            return;
        };
        win.visible = true;
        let needs_role = win.xdg_surface.is_null();
        if {
            static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
        } {
            eprintln!("[macrun-gui] Wayland show_window(id={win_id}, needs_role={needs_role})");
        }
        if needs_role {
            st.attach_xdg_role(win_id);
        }
        st.commit_window_canvas(win_id);
    });
}

pub fn hide_window(win_id: u64) {
    let _ = with_wayland(|st| unsafe {
        if let Some(win) = st.windows.get_mut(&win_id) {
            win.visible = false;
        }
        st.detach_xdg_role(win_id);
        if st.last_active_toplevel == Some(win_id) {
            st.last_active_toplevel = super::dispatchers::select_popup_parent_toplevel(
                None,
                st.windows
                    .iter()
                    .map(|(&id, w)| (id, !w.xdg_surface.is_null(), w.visible, w.override_redirect)),
            );
        }
    });
}

pub fn resize_window(win_id: u64, w: u32, h: u32) {
    let _ = with_wayland(|st| unsafe {
        let should_commit = if let Some(win) = st.windows.get_mut(&win_id) {
            let cw = w.max(1);
            let ch = h.max(1);
            win.content_size = (cw, ch);
            WaylandState::ensure_canvas(win);
            win.dirty = true;
            win.visible && win.configured
        } else {
            false
        };
        if should_commit {
            st.commit_window_canvas(win_id);
        }
    });
}

pub fn set_window_frame(win_id: u64, x: i32, y: i32, content_w: u32, content_h: u32) {
    let _ = with_wayland(|st| unsafe {
        let (should_commit, reattach_popup) = if let Some(win) = st.windows.get_mut(&win_id) {
            let cw = content_w.max(1);
            let ch = content_h.max(1);
            let changed = win.pos != (x, y) || win.content_size != (cw, ch);
            win.pos = (x, y);
            win.content_size = (cw, ch);
            WaylandState::ensure_canvas(win);
            win.dirty = true;
            let reattach =
                win.visible && !win.xdg_popup.is_null() && changed && x.abs() < 16384 && y.abs() < 16384;
            (win.visible && win.configured, reattach)
        } else {
            (false, false)
        };
        if reattach_popup {
            st.detach_xdg_role(win_id);
            st.attach_xdg_role(win_id);
            st.commit_window_canvas(win_id);
        } else if should_commit {
            st.commit_window_canvas(win_id);
        }
    });
}

pub fn set_transient_for(win_id: u64, parent_win_id: u64) {
    let _ = with_wayland(|st| unsafe {
        let child_tl = st.windows.get(&win_id).map(|w| w.xdg_toplevel).unwrap_or(core::ptr::null_mut());
        let parent_tl = st
            .windows
            .get(&parent_win_id)
            .map(|w| w.xdg_toplevel)
            .unwrap_or(core::ptr::null_mut());
        if !child_tl.is_null() && !parent_tl.is_null() && child_tl != parent_tl {
            let mut args = [WlArgument::obj(parent_tl)];
            st.marshal(child_tl, XDG_TOPLEVEL_SET_PARENT, core::ptr::null(), 0, &mut args);
            (st.wl_display_flush)(st.display);
        }
    });
}

/// Anchor an `override_redirect` popup window directly to `parent_win_id` at
/// parent-surface-relative coordinates `(rel_x, rel_y)` before `show_window`.
pub fn set_popup_parent(win_id: u64, parent_win_id: u64, rel_x: i32, rel_y: i32) {
    let _ = with_wayland(|st| {
        if let Some(win) = st.windows.get_mut(&win_id) {
            win.popup_parent = Some((parent_win_id, rel_x, rel_y));
        }
    });
}

pub fn set_window_top_inset(win_id: u64, top_inset: u32) {
    let _ = with_wayland(|st| unsafe {
        let (should_commit, parent_surface) = if let Some(win) = st.windows.get_mut(&win_id) {
            let old = win.top_inset;
            win.top_inset = top_inset;
            if old != top_inset {
                win.pos.1 = win.pos.1.saturating_add(old as i32).saturating_sub(top_inset as i32);
                WaylandState::ensure_canvas(win);
                win.dirty = true;
                (win.visible && win.configured, win.wl_surface)
            } else {
                (false, core::ptr::null_mut())
            }
        } else {
            (false, core::ptr::null_mut())
        };
        let mut repositioned = false;
        if !parent_surface.is_null() {
            let subs: Vec<(*mut c_void, i32, i32)> = st
                .gl_subsurfaces
                .values_mut()
                .filter(|s| s.parent_win_id == win_id)
                .map(|s| {
                    s.last_top_inset = top_inset;
                    (s.wl_subsurface, s.x, s.y)
                })
                .collect();
            for (sub_proxy, sx, sy) in subs {
                let mut pos_args = [
                    WlArgument::int(sx),
                    WlArgument::int(sy.saturating_add(top_inset as i32)),
                ];
                st.marshal(
                    sub_proxy,
                    WL_SUBSURFACE_SET_POSITION,
                    core::ptr::null(),
                    0,
                    &mut pos_args,
                );
                repositioned = true;
            }
        }
        if should_commit {
            st.commit_window_canvas(win_id);
        } else if repositioned && !parent_surface.is_null() {
            st.marshal(
                parent_surface,
                WL_SURFACE_COMMIT,
                core::ptr::null(),
                0,
                &mut [],
            );
            (st.wl_display_flush)(st.display);
        }
    });
}

pub fn window_top_inset(win_id: u64) -> u32 {
    with_wayland(|st| st.windows.get(&win_id).map(|w| w.top_inset).unwrap_or(0)).unwrap_or(0)
}

pub fn window_content_size(win_id: u64) -> Option<(u32, u32)> {
    with_wayland(|st| st.windows.get(&win_id).map(|w| w.content_size)).flatten()
}

pub fn get_window_root_pos(win_id: u64) -> Option<(i32, i32)> {
    // Wayland does not expose global window coordinates; return the tracked logical origin.
    with_wayland(|st| st.windows.get(&win_id).map(|w| w.pos)).flatten()
}

pub fn set_window_title(win_id: u64, title: &str) {
    let _ = with_wayland(|st| unsafe {
        let toplevel = if let Some(win) = st.windows.get_mut(&win_id) {
            win.title = title.to_string();
            win.xdg_toplevel
        } else {
            core::ptr::null_mut()
        };
        if !toplevel.is_null() {
            if let Ok(ctitle) = CString::new(title) {
                let mut args = [WlArgument::str(ctitle.as_ptr())];
                st.marshal(toplevel, XDG_TOPLEVEL_SET_TITLE, core::ptr::null(), 0, &mut args);
                (st.wl_display_flush)(st.display);
            }
        }
    });
}

pub fn destroy_window(win_id: u64) {
    let _ = with_wayland(|st| unsafe {
        st.detach_xdg_role(win_id);
        if let Some(win) = st.windows.remove(&win_id) {
            st.surface_to_id.remove(&(win.wl_surface as usize));
            if st.pointer_focus_win == Some(win_id) {
                st.pointer_focus_win = None;
            }
            if st.keyboard_focus_win == Some(win_id) {
                st.keyboard_focus_win = None;
            }
            if st.last_active_toplevel == Some(win_id) {
                st.last_active_toplevel = super::dispatchers::select_popup_parent_toplevel(
                    None,
                    st.windows
                        .iter()
                        .map(|(&id, w)| (id, !w.xdg_surface.is_null(), w.visible, w.override_redirect)),
                );
            }
            for buf in win.buffers {
                st.destroy_shm_buffer(buf);
            }
            if !win.wl_surface.is_null() {
                st.marshal(
                    win.wl_surface,
                    WL_SURFACE_DESTROY,
                    core::ptr::null(),
                    WL_MARSHAL_FLAG_DESTROY,
                    &mut [],
                );
            }
            (st.wl_display_flush)(st.display);
        }
    });
}
