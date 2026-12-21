use super::*;

// ---------------------------------------------------------------------------
// Wayland event dispatchers
// ---------------------------------------------------------------------------

/// Dispatcher for `wl_buffer::release` where `implementation` is `&AtomicBool`.
pub(super) unsafe extern "C" fn wl_buffer_release_dispatcher(
    implementation: *const c_void,
    _target: *mut c_void,
    opcode: u32,
    _message: *const WlMessage,
    _args: *mut WlArgument,
) -> c_int {
    if opcode == 0 && !implementation.is_null() {
        let busy = unsafe { &*(implementation as *const AtomicBool) };
        busy.store(false, Ordering::Release);
    }
    0
}

/// Generate a typed C dispatcher trampoline forwarding to a `WaylandState` method.
macro_rules! def_dispatcher {
    ($fn_name:ident, $handler:ident) => {
        pub(super) unsafe extern "C" fn $fn_name(
            dispatcher_data: *const c_void,
            target: *mut c_void,
            opcode: u32,
            _message: *const WlMessage,
            args: *mut WlArgument,
        ) -> c_int {
            if dispatcher_data.is_null() {
                return 0;
            }
            let st = unsafe { &mut *(dispatcher_data as *mut WaylandState) };
            unsafe { st.$handler(target, opcode, args) };
            0
        }
    };
}

def_dispatcher!(dispatch_registry, on_registry_event);
def_dispatcher!(dispatch_output, on_output_event);
def_dispatcher!(dispatch_seat, on_seat_event);
def_dispatcher!(dispatch_pointer, on_pointer_event);
def_dispatcher!(dispatch_keyboard, on_keyboard_event);
def_dispatcher!(dispatch_data_device, on_data_device_event);
def_dispatcher!(dispatch_data_offer, on_data_offer_event);
def_dispatcher!(dispatch_xdg_wm_base, on_xdg_wm_base_event);
def_dispatcher!(dispatch_xdg_surface, on_xdg_surface_event);
def_dispatcher!(dispatch_xdg_toplevel, on_xdg_toplevel_event);
def_dispatcher!(dispatch_xdg_popup, on_xdg_popup_event);
def_dispatcher!(dispatch_decoration, on_decoration_event);

#[repr(C)]
struct WlArray {
    size: usize,
    alloc: usize,
    data: *const u32,
}

pub(super) fn should_ignore_stale_configure(
    cfg_total: (u32, u32),
    cur_total: (u32, u32),
    forced: bool,
    recent_committed_sizes: &[(u32, u32)],
) -> bool {
    !forced && cfg_total != cur_total && recent_committed_sizes.contains(&cfg_total)
}

unsafe fn toplevel_states_force_size(arr_ptr: *mut c_void) -> bool {
    if arr_ptr.is_null() {
        return false;
    }
    let arr = unsafe { &*(arr_ptr as *const WlArray) };
    if arr.data.is_null() || arr.size == 0 || arr.size % 4 != 0 || arr.size > 1024 {
        return false;
    }
    let count = arr.size / 4;
    let states = unsafe { core::slice::from_raw_parts(arr.data, count) };
    states.iter().any(|&s| matches!(s, 1 | 2 | 3 | 5 | 6 | 7 | 8))
}

impl WaylandState {
    pub(super) fn self_ptr(&mut self) -> *const c_void {
        self as *mut WaylandState as *const c_void
    }

    pub(super) unsafe fn marshal(
        &self,
        proxy: *mut c_void,
        opcode: u32,
        interface: *const WlInterface,
        flags: u32,
        args: &mut [WlArgument],
    ) -> *mut c_void {
        let ver = unsafe { (self.wl_proxy_get_version)(proxy) };
        let args_ptr = if args.is_empty() {
            core::ptr::null_mut()
        } else {
            args.as_mut_ptr()
        };
        unsafe { (self.wl_proxy_marshal_array_flags)(proxy, opcode, interface, ver, flags, args_ptr) }
    }

    pub(super) unsafe fn bind_global(
        &self,
        name: u32,
        interface: *const WlInterface,
        version: u32,
    ) -> *mut c_void {
        let iface_name = unsafe { (*interface).name };
        let mut args = [
            WlArgument::uint(name),
            WlArgument::str(iface_name),
            WlArgument::uint(version),
            WlArgument::new_id(),
        ];
        unsafe {
            (self.wl_proxy_marshal_array_flags)(
                self.registry,
                WL_REGISTRY_BIND,
                interface,
                version,
                0,
                args.as_mut_ptr(),
            )
        }
    }

    pub(super) unsafe fn add_dispatcher(&mut self, proxy: *mut c_void, func: WlDispatcherFn) {
        let ptr = self.self_ptr();
        unsafe {
            (self.wl_proxy_add_dispatcher)(proxy, func, ptr, core::ptr::null_mut());
        }
    }

    // -- Event handlers -----------------------------------------------------

    pub(super) unsafe fn on_registry_event(&mut self, _target: *mut c_void, opcode: u32, args: *mut WlArgument) {
        if opcode != 0 {
            return;
        }
        let name = unsafe { (*args.add(0)).u };
        let iface_cstr = unsafe { (*args.add(1)).s };
        let version = unsafe { (*args.add(2)).u };
        if iface_cstr.is_null() {
            return;
        }
        let Ok(iface) = unsafe { CStr::from_ptr(iface_cstr) }.to_str() else {
            return;
        };
        match iface {
            "wl_compositor" if self.compositor.is_null() => {
                let v = version.min(4);
                self.compositor = unsafe { self.bind_global(name, self.if_compositor, v) };
                self.compositor_version = v;
            }
            "wl_subcompositor" if self.subcompositor.is_null() => {
                self.subcompositor = unsafe { self.bind_global(name, self.if_subcompositor, 1) };
            }
            "wl_shm" if self.shm.is_null() => {
                self.shm = unsafe { self.bind_global(name, self.if_shm, 1) };
            }
            "xdg_wm_base" if self.xdg_wm_base.is_null() => {
                let v = version.min(2);
                let p = unsafe { self.bind_global(name, self.xdg.xdg_wm_base, v) };
                if !p.is_null() {
                    self.xdg_wm_base = p;
                    unsafe { self.add_dispatcher(p, dispatch_xdg_wm_base) };
                }
            }
            "zxdg_decoration_manager_v1" if self.decoration_manager.is_null() => {
                self.decoration_manager =
                    unsafe { self.bind_global(name, self.xdg.zxdg_decoration_manager_v1, 1) };
            }
            "wl_seat" if self.seat.is_null() => {
                let v = version.min(5);
                let p = unsafe { self.bind_global(name, self.if_seat, v) };
                if !p.is_null() {
                    self.seat = p;
                    unsafe { self.add_dispatcher(p, dispatch_seat) };
                    unsafe { self.ensure_data_device() };
                }
            }
            "wl_data_device_manager"
                if self.data_device_manager.is_null() && !self.if_data_device_manager.is_null() =>
            {
                let v = version.min(3);
                let p = unsafe { self.bind_global(name, self.if_data_device_manager, v) };
                if !p.is_null() {
                    self.data_device_manager = p;
                    unsafe { self.ensure_data_device() };
                }
            }
            "wl_output" => {
                let v = version.min(4);
                let p = unsafe { self.bind_global(name, self.if_output, v) };
                if !p.is_null() {
                    let did = (self.output_infos.len() as u32) + 1;
                    self.outputs.push(p);
                    self.output_infos.push(WlOutputRecord {
                        proxy: p,
                        info: HostDisplayInfo {
                            display_id: did,
                            name: format!("Display {did}"),
                            make: String::new(),
                            model: String::new(),
                            x: 0,
                            y: 0,
                            width: 1920,
                            height: 1080,
                            refresh_hz: 60.0,
                            phys_w_mm: 508,
                            phys_h_mm: 286,
                            scale: 1.0,
                            is_main: did == 1,
                        },
                        description: String::new(),
                    });
                    unsafe { self.add_dispatcher(p, dispatch_output) };
                }
            }
            _ => {}
        }
    }

    pub(super) unsafe fn on_output_event(&mut self, target: *mut c_void, opcode: u32, args: *mut WlArgument) {
        let Some(rec) = self.output_infos.iter_mut().find(|r| r.proxy == target) else {
            return;
        };
        match opcode {
            0 => {
                // wl_output::geometry(x, y, physical_width, physical_height, subpixel, make, model, transform)
                let x = unsafe { (*args.add(0)).i };
                let y = unsafe { (*args.add(1)).i };
                let pw = unsafe { (*args.add(2)).i };
                let ph = unsafe { (*args.add(3)).i };
                let make_p = unsafe { (*args.add(5)).s };
                let model_p = unsafe { (*args.add(6)).s };
                rec.info.x = x;
                rec.info.y = y;
                if pw > 0 {
                    rec.info.phys_w_mm = pw as u32;
                }
                if ph > 0 {
                    rec.info.phys_h_mm = ph as u32;
                }
                if !make_p.is_null() {
                    rec.info.make = unsafe { CStr::from_ptr(make_p) }.to_string_lossy().trim().to_string();
                }
                if !model_p.is_null() {
                    rec.info.model = unsafe { CStr::from_ptr(model_p) }.to_string_lossy().trim().to_string();
                }
            }
            1 => {
                // wl_output::mode(flags, width, height, refresh_mhz)
                let flags = unsafe { (*args.add(0)).u };
                let w = unsafe { (*args.add(1)).i };
                let h = unsafe { (*args.add(2)).i };
                let refresh_mhz = unsafe { (*args.add(3)).i };
                if (flags & WL_OUTPUT_MODE_CURRENT) != 0 && w >= 640 && h >= 480 {
                    rec.info.width = w as u32;
                    rec.info.height = h as u32;
                    if refresh_mhz > 0 {
                        rec.info.refresh_hz = (refresh_mhz as f64) / 1000.0;
                    }
                    let is_main = rec.info.is_main;
                    if is_main || (self.screen_width == 1920 && self.screen_height == 1080) {
                        self.screen_width = w;
                        self.screen_height = h;
                    }
                }
            }
            3 => {
                // wl_output::scale(factor)
                let fac = unsafe { (*args.add(0)).i };
                if fac >= 1 && fac <= 4 {
                    rec.info.scale = fac as f64;
                }
            }
            4 => {
                // wl_output::name(name) (v4)
                let np = unsafe { (*args.add(0)).s };
                if !np.is_null() {
                    let s = unsafe { CStr::from_ptr(np) }.to_string_lossy().trim().to_string();
                    if !s.is_empty() {
                        rec.info.name = s;
                    }
                }
            }
            5 => {
                // wl_output::description(description) (v4)
                let dp = unsafe { (*args.add(0)).s };
                if !dp.is_null() {
                    rec.description = unsafe { CStr::from_ptr(dp) }.to_string_lossy().trim().to_string();
                }
            }
            _ => {}
        }
    }

    pub(super) unsafe fn on_seat_event(&mut self, _target: *mut c_void, opcode: u32, args: *mut WlArgument) {
        if opcode != 0 {
            return;
        }
        let caps = unsafe { (*args.add(0)).u };
        if (caps & WL_SEAT_CAPABILITY_POINTER) != 0 && self.pointer.is_null() {
            let mut margs = [WlArgument::new_id()];
            let p = unsafe {
                self.marshal(self.seat, WL_SEAT_GET_POINTER, self.if_pointer, 0, &mut margs)
            };
            if !p.is_null() {
                self.pointer = p;
                unsafe { self.add_dispatcher(p, dispatch_pointer) };
            }
        }
        if (caps & WL_SEAT_CAPABILITY_KEYBOARD) != 0 && self.keyboard.is_null() {
            let mut margs = [WlArgument::new_id()];
            let k = unsafe {
                self.marshal(self.seat, WL_SEAT_GET_KEYBOARD, self.if_keyboard, 0, &mut margs)
            };
            if !k.is_null() {
                self.keyboard = k;
                unsafe { self.add_dispatcher(k, dispatch_keyboard) };
            }
        }
    }

    pub(super) unsafe fn ensure_data_device(&mut self) {
        if self.data_device_manager.is_null()
            || self.seat.is_null()
            || !self.data_device.is_null()
            || self.if_data_device.is_null()
        {
            return;
        }
        let mut args = [WlArgument::new_id(), WlArgument::obj(self.seat)];
        let dd = unsafe {
            self.marshal(
                self.data_device_manager,
                WL_DATA_DEVICE_MANAGER_GET_DATA_DEVICE,
                self.if_data_device,
                0,
                &mut args,
            )
        };
        if !dd.is_null() {
            self.data_device = dd;
            unsafe { self.add_dispatcher(dd, dispatch_data_device) };
        }
    }

    pub(super) unsafe fn destroy_data_offer(&mut self, offer: *mut c_void) {
        if offer.is_null() {
            return;
        }
        self.data_offers.remove(&(offer as usize));
        unsafe {
            let _ = self.marshal(
                offer,
                WL_DATA_OFFER_DESTROY,
                core::ptr::null(),
                WL_MARSHAL_FLAG_DESTROY,
                &mut [],
            );
        }
    }

    pub(super) unsafe fn on_data_offer_event(
        &mut self,
        target: *mut c_void,
        opcode: u32,
        args: *mut WlArgument,
    ) {
        if target.is_null() {
            return;
        }
        let entry = self.data_offers.entry(target as usize).or_default();
        match opcode {
            0 => {
                // offer(mime_type)
                let mime_ptr = unsafe { (*args.add(0)).s };
                if mime_ptr.is_null() {
                    return;
                }
                if let Ok(mime) = unsafe { CStr::from_ptr(mime_ptr) }.to_str() {
                    entry.mimes.push(mime.to_string());
                }
            }
            1 => {
                // source_actions(source_actions)
                entry.source_actions = unsafe { (*args.add(0)).u };
            }
            2 => {
                // action(dnd_action)
                entry.selected_action = unsafe { (*args.add(0)).u };
            }
            _ => {}
        }
    }

    pub(super) unsafe fn on_data_device_event(
        &mut self,
        _target: *mut c_void,
        opcode: u32,
        args: *mut WlArgument,
    ) {
        #[inline]
        fn trace_dnd() -> bool {
            static ENABLED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *ENABLED.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
        }
        match opcode {
            0 => {
                // data_offer(id)
                let offer = unsafe { (*args.add(0)).o };
                if !offer.is_null() {
                    self.data_offers.entry(offer as usize).or_default();
                    unsafe { self.add_dispatcher(offer, dispatch_data_offer) };
                }
            }
            1 => {
                // enter(serial, surface, x, y, id)
                let serial = unsafe { (*args.add(0)).u };
                let surf = unsafe { (*args.add(1)).o } as usize;
                let sx = unsafe { (*args.add(2)).f } / 256;
                let sy = unsafe { (*args.add(3)).f } / 256;
                let offer = unsafe { (*args.add(4)).o };
                let prev = self.dnd_active_offer;
                if !prev.is_null() && prev != offer {
                    unsafe { self.destroy_data_offer(prev) };
                }
                self.dnd_active_serial = serial;
                self.dnd_active_offer = offer;
                if let Some((win_id, ox, oy)) = self.resolve_surface_for_input(surf) {
                    self.dnd_focus_win = Some(win_id);
                    self.dnd_focus_offset = (ox, oy);
                    self.dnd_pos = (sx.saturating_add(ox), sy.saturating_add(oy));
                } else {
                    self.dnd_focus_win = None;
                    self.dnd_focus_offset = (0, 0);
                    self.dnd_pos = (sx, sy);
                }
                if !offer.is_null() {
                    let (has_uri_list, source_actions) = self
                        .data_offers
                        .get(&(offer as usize))
                        .map(|o| {
                            (
                                o.mimes.iter().any(|s| s == "text/uri-list"),
                                o.source_actions,
                            )
                        })
                        .unwrap_or((false, 0));
                    let (accept_uri, actions, preferred) = choose_dnd_copy_action(
                        has_uri_list,
                        self.dnd_focus_win.is_some(),
                        source_actions,
                    );
                    if let Some(st) = self.data_offers.get_mut(&(offer as usize)) {
                        st.accepted = accept_uri;
                    }
                    let mime_ptr = if accept_uri {
                        c"text/uri-list".as_ptr()
                    } else {
                        core::ptr::null()
                    };
                    let mut accept_args = [WlArgument::uint(serial), WlArgument::str(mime_ptr)];
                    unsafe {
                        let _ = self.marshal(
                            offer,
                            WL_DATA_OFFER_ACCEPT,
                            core::ptr::null(),
                            0,
                            &mut accept_args,
                        );
                        if (self.wl_proxy_get_version)(offer) >= 3 {
                            let mut action_args = [
                                WlArgument::uint(actions),
                                WlArgument::uint(preferred),
                            ];
                            let _ = self.marshal(
                                offer,
                                WL_DATA_OFFER_SET_ACTIONS,
                                core::ptr::null(),
                                0,
                                &mut action_args,
                            );
                        }
                        (self.wl_display_flush)(self.display);
                    }
                    if trace_dnd() {
                        eprintln!(
                            "[macrun-gui] Wayland dnd enter(win={:?}, accept={accept_uri}, src_actions=0x{source_actions:x}, chosen=0x{actions:x})",
                            self.dnd_focus_win
                        );
                    }
                }
            }
            2 => {
                // leave()
                let prev = self.dnd_active_offer;
                self.dnd_active_offer = core::ptr::null_mut();
                self.dnd_focus_win = None;
                self.dnd_focus_offset = (0, 0);
                if !prev.is_null() {
                    unsafe { self.destroy_data_offer(prev) };
                }
                unsafe {
                    (self.wl_display_flush)(self.display);
                }
                if trace_dnd() {
                    eprintln!("[macrun-gui] Wayland dnd leave");
                }
            }
            3 => {
                // motion(time, x, y)
                let sx = unsafe { (*args.add(1)).f } / 256;
                let sy = unsafe { (*args.add(2)).f } / 256;
                let (ox, oy) = self.dnd_focus_offset;
                self.dnd_pos = (sx.saturating_add(ox), sy.saturating_add(oy));
                let offer = self.dnd_active_offer;
                if !offer.is_null() {
                    let (has_uri_list, source_actions, prev_accepted) = self
                        .data_offers
                        .get(&(offer as usize))
                        .map(|o| {
                            (
                                o.mimes.iter().any(|s| s == "text/uri-list"),
                                o.source_actions,
                                o.accepted,
                            )
                        })
                        .unwrap_or((false, 0, false));
                    let (accept_uri, actions, preferred) = choose_dnd_copy_action(
                        has_uri_list,
                        self.dnd_focus_win.is_some(),
                        source_actions,
                    );
                    if let Some(st) = self.data_offers.get_mut(&(offer as usize)) {
                        st.accepted = accept_uri;
                    }
                    let mime_ptr = if accept_uri {
                        c"text/uri-list".as_ptr()
                    } else {
                        core::ptr::null()
                    };
                    let mut accept_args = [
                        WlArgument::uint(self.dnd_active_serial),
                        WlArgument::str(mime_ptr),
                    ];
                    unsafe {
                        let _ = self.marshal(
                            offer,
                            WL_DATA_OFFER_ACCEPT,
                            core::ptr::null(),
                            0,
                            &mut accept_args,
                        );
                        if accept_uri != prev_accepted && (self.wl_proxy_get_version)(offer) >= 3 {
                            let mut action_args = [
                                WlArgument::uint(actions),
                                WlArgument::uint(preferred),
                            ];
                            let _ = self.marshal(
                                offer,
                                WL_DATA_OFFER_SET_ACTIONS,
                                core::ptr::null(),
                                0,
                                &mut action_args,
                            );
                        }
                        (self.wl_display_flush)(self.display);
                    }
                }
            }
            4 => {
                // drop()
                let offer = self.dnd_active_offer;
                let win_id = self.dnd_focus_win;
                let (x, y) = self.dnd_pos;
                self.dnd_active_offer = core::ptr::null_mut();
                self.dnd_focus_win = None;
                self.dnd_focus_offset = (0, 0);
                if offer.is_null() {
                    return;
                }
                let (accepted, selected_action) = self
                    .data_offers
                    .get(&(offer as usize))
                    .map(|o| (o.accepted, o.selected_action))
                    .unwrap_or((false, 0));
                let mut raw = Vec::<u8>::new();
                let mut paths = Vec::new();
                if win_id.is_some() && accepted {
                    let mut fds = [-1 as c_int; 2];
                    if unsafe { pipe(fds.as_mut_ptr()) } == 0 {
                        let rfd = fds[0];
                        let wfd = fds[1];
                        let flags = unsafe { fcntl(rfd, F_GETFL) };
                        if flags >= 0 {
                            unsafe { fcntl(rfd, F_SETFL, flags | O_NONBLOCK) };
                        }
                        let mut recv_args = [
                            WlArgument::str(c"text/uri-list".as_ptr()),
                            WlArgument::fd(wfd),
                        ];
                        unsafe {
                            let _ = self.marshal(
                                offer,
                                WL_DATA_OFFER_RECEIVE,
                                core::ptr::null(),
                                0,
                                &mut recv_args,
                            );
                            close(wfd);
                            (self.wl_display_flush)(self.display);
                        }
                        let mut tmp = [0u8; 4096];
                        let deadline =
                            std::time::Instant::now() + std::time::Duration::from_millis(1000);
                        while raw.len() < 256 * 1024 {
                            let rem = deadline.saturating_duration_since(std::time::Instant::now());
                            if rem.is_zero() {
                                break;
                            }
                            let timeout_ms = (rem.as_millis() as c_int).clamp(1, 200);
                            let mut pfd = PollFd {
                                fd: rfd,
                                events: POLLIN | POLLHUP,
                                revents: 0,
                            };
                            let pr = unsafe { poll(&raw mut pfd, 1, timeout_ms) };
                            if pr < 0 {
                                let kind = std::io::Error::last_os_error().kind();
                                if kind == std::io::ErrorKind::Interrupted {
                                    continue;
                                }
                                break;
                            }
                            if pr == 0 {
                                continue;
                            }
                            let n =
                                unsafe { read(rfd, tmp.as_mut_ptr() as *mut c_void, tmp.len()) };
                            if n > 0 {
                                let take = (n as usize).min(256 * 1024 - raw.len());
                                raw.extend_from_slice(&tmp[..take]);
                            } else if n == 0 {
                                break;
                            } else {
                                let kind = std::io::Error::last_os_error().kind();
                                if kind == std::io::ErrorKind::WouldBlock
                                    || kind == std::io::ErrorKind::Interrupted
                                {
                                    continue;
                                }
                                break;
                            }
                        }
                        unsafe { close(rfd) };
                        paths = parse_uri_list_paths(&String::from_utf8_lossy(&raw));
                    }
                }
                unsafe {
                    let ver = (self.wl_proxy_get_version)(offer);
                    if should_send_dnd_finish(ver, accepted, selected_action) {
                        let _ = self.marshal(
                            offer,
                            WL_DATA_OFFER_FINISH,
                            core::ptr::null(),
                            0,
                            &mut [],
                        );
                    }
                    self.destroy_data_offer(offer);
                    (self.wl_display_flush)(self.display);
                }
                if trace_dnd() {
                    eprintln!(
                        "[macrun-gui] Wayland dnd drop(win={win_id:?}, accepted={accepted}, action=0x{selected_action:x}, bytes={}, paths={})",
                        raw.len(),
                        paths.len()
                    );
                }
                if let Some(wid) = win_id {
                    if !paths.is_empty() {
                        self.events.push(X11Event::FileDrop {
                            win_id: wid,
                            x,
                            y,
                            paths,
                        });
                    }
                }
            }
            5 => {
                // selection(id) — we use wl-paste/wl-copy for clipboard, so release unused offers.
                let offer = unsafe { (*args.add(0)).o };
                if !offer.is_null()
                    && offer != self.dnd_active_offer
                    && self.data_offers.contains_key(&(offer as usize))
                {
                    unsafe {
                        self.destroy_data_offer(offer);
                        (self.wl_display_flush)(self.display);
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn resolve_surface_for_input(&self, surf: usize) -> Option<(u64, i32, i32)> {
        if let Some(&win_id) = self.surface_to_id.get(&surf) {
            return Some((win_id, 0, 0));
        }
        for sub in self.gl_subsurfaces.values() {
            if sub.wl_surface as usize == surf {
                let top_inset = self
                    .windows
                    .get(&sub.parent_win_id)
                    .map(|w| w.top_inset as i32)
                    .unwrap_or(0);
                return Some((sub.parent_win_id, sub.x, sub.y.saturating_add(top_inset)));
            }
        }
        None
    }

    pub(super) unsafe fn on_pointer_event(&mut self, _target: *mut c_void, opcode: u32, args: *mut WlArgument) {
        match opcode {
            0 => {
                // enter(serial, surface, surface_x, surface_y)
                let surf = unsafe { (*args.add(1)).o } as usize;
                let sx = unsafe { (*args.add(2)).f } / 256;
                let sy = unsafe { (*args.add(3)).f } / 256;
                if let Some((win_id, ox, oy)) = self.resolve_surface_for_input(surf) {
                    self.pointer_focus_win = Some(win_id);
                    self.pointer_focus_offset = (ox, oy);
                    self.pointer_x = sx.saturating_add(ox);
                    self.pointer_y = sy.saturating_add(oy);
                    if self.windows.get(&win_id).is_some_and(|w| !w.override_redirect) {
                        self.last_active_toplevel = Some(win_id);
                    }
                    self.events.push(X11Event::MouseMove {
                        win_id,
                        x: self.pointer_x,
                        y: self.pointer_y,
                        state: self.mod_state,
                    });
                } else {
                    self.pointer_focus_win = None;
                    self.pointer_focus_offset = (0, 0);
                }
            }
            1 => {
                // leave(serial, surface)
                let surf = unsafe { (*args.add(1)).o } as usize;
                if self.pointer_focus_win == self.resolve_surface_for_input(surf).map(|(id, _, _)| id) {
                    self.pointer_focus_win = None;
                    self.pointer_focus_offset = (0, 0);
                }
            }
            2 => {
                // motion(time, surface_x, surface_y)
                let sx = unsafe { (*args.add(1)).f } / 256;
                let sy = unsafe { (*args.add(2)).f } / 256;
                let (ox, oy) = self.pointer_focus_offset;
                self.pointer_x = sx.saturating_add(ox);
                self.pointer_y = sy.saturating_add(oy);
                if let Some(win_id) = self.pointer_focus_win {
                    self.events.push(X11Event::MouseMove {
                        win_id,
                        x: self.pointer_x,
                        y: self.pointer_y,
                        state: self.mod_state,
                    });
                }
            }
            3 => {
                // button(serial, time, button, state)
                let raw_btn = unsafe { (*args.add(2)).u };
                let btn_state = unsafe { (*args.add(3)).u };
                let Some(win_id) = self.pointer_focus_win else {
                    return;
                };
                let button = match raw_btn {
                    BTN_LEFT => 1,
                    BTN_MIDDLE => 2,
                    BTN_RIGHT => 3,
                    _ => return,
                };
                if btn_state == 1 {
                    if self.windows.get(&win_id).is_some_and(|w| !w.override_redirect) {
                        self.last_active_toplevel = Some(win_id);
                    }
                    self.events.push(X11Event::MouseDown {
                        win_id,
                        button,
                        x: self.pointer_x,
                        y: self.pointer_y,
                        state: self.mod_state,
                    });
                } else {
                    self.events.push(X11Event::MouseUp {
                        win_id,
                        button,
                        x: self.pointer_x,
                        y: self.pointer_y,
                        state: self.mod_state,
                    });
                }
            }
            4 => {
                // axis(time, axis, value)
                let axis = unsafe { (*args.add(1)).u };
                let val_fixed = unsafe { (*args.add(2)).f };
                if axis == 0 {
                    if let Some(win_id) = self.pointer_focus_win {
                        // Wayland positive vertical axis = scroll down; X11 Scroll delta_y > 0 = up.
                        let delta_y = -(val_fixed as f64 / 256.0) * 0.25;
                        self.events.push(X11Event::Scroll {
                            win_id,
                            x: self.pointer_x,
                            y: self.pointer_y,
                            delta_y,
                            state: self.mod_state,
                        });
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) unsafe fn on_keyboard_event(&mut self, _target: *mut c_void, opcode: u32, args: *mut WlArgument) {
        match opcode {
            0 => {
                // keymap(format, fd, size)
                let format = unsafe { (*args.add(0)).u };
                let fd = unsafe { (*args.add(1)).h };
                let size = unsafe { (*args.add(2)).u } as usize;
                if format == WL_KEYBOARD_KEYMAP_FORMAT_XKB_V1 && fd >= 0 && size > 0 {
                    if let Some(ref xkb) = self.xkb_fns {
                        if !self.xkb_ctx.is_null() {
                            let mapped = unsafe {
                                mmap(core::ptr::null_mut(), size, PROT_READ, MAP_PRIVATE, fd, 0)
                            };
                            if mapped != MAP_FAILED && !mapped.is_null() {
                                const XKB_KEYMAP_FORMAT_TEXT_V1: c_int = 1;
                                let km = unsafe {
                                    (xkb.keymap_new_from_string)(
                                        self.xkb_ctx,
                                        mapped as *const c_char,
                                        XKB_KEYMAP_FORMAT_TEXT_V1,
                                        0,
                                    )
                                };
                                unsafe { munmap(mapped, size) };
                                if !km.is_null() {
                                    let st = unsafe { (xkb.state_new)(km) };
                                    if !st.is_null() {
                                        if !self.xkb_state.is_null() {
                                            unsafe { (xkb.state_unref)(self.xkb_state) };
                                        }
                                        if !self.xkb_keymap.is_null() {
                                            unsafe { (xkb.keymap_unref)(self.xkb_keymap) };
                                        }
                                        self.xkb_keymap = km;
                                        self.xkb_state = st;
                                    } else {
                                        unsafe { (xkb.keymap_unref)(km) };
                                    }
                                }
                            }
                        }
                    }
                }
                if fd >= 0 {
                    unsafe { close(fd) };
                }
            }
            1 => {
                // enter(serial, surface, keys)
                let surf = unsafe { (*args.add(1)).o } as usize;
                self.keyboard_focus_win = self.resolve_surface_for_input(surf).map(|(id, _, _)| id);
                if let Some(win_id) = self.keyboard_focus_win {
                    if self.windows.get(&win_id).is_some_and(|w| !w.override_redirect) {
                        self.last_active_toplevel = Some(win_id);
                    }
                }
            }
            2 => {
                // leave(serial, surface)
                let surf = unsafe { (*args.add(1)).o } as usize;
                if self.keyboard_focus_win == self.resolve_surface_for_input(surf).map(|(id, _, _)| id) {
                    self.keyboard_focus_win = None;
                }
            }
            3 => {
                // key(serial, time, key, state)
                let evdev_key = unsafe { (*args.add(2)).u };
                let key_state = unsafe { (*args.add(3)).u };
                let Some(win_id) = self.keyboard_focus_win.or(self.pointer_focus_win) else {
                    return;
                };
                let xkb_keycode = evdev_key.saturating_add(8);
                let (keysym, chars) = self.translate_key(evdev_key, xkb_keycode);
                if key_state == 1 || key_state == 2 {
                    self.events.push(X11Event::KeyDown {
                        win_id,
                        keycode: xkb_keycode,
                        keysym,
                        chars,
                        state: self.mod_state,
                    });
                } else {
                    self.events.push(X11Event::KeyUp {
                        win_id,
                        keycode: xkb_keycode,
                        keysym,
                        chars,
                        state: self.mod_state,
                    });
                }
            }
            4 => {
                // modifiers(serial, mods_depressed, mods_latched, mods_locked, group)
                let depressed = unsafe { (*args.add(1)).u };
                let latched = unsafe { (*args.add(2)).u };
                let locked = unsafe { (*args.add(3)).u };
                let group = unsafe { (*args.add(4)).u };
                if let Some(ref xkb) = self.xkb_fns {
                    if !self.xkb_state.is_null() {
                        unsafe {
                            (xkb.state_update_mask)(
                                self.xkb_state,
                                depressed,
                                latched,
                                locked,
                                0,
                                0,
                                group,
                            );
                        }
                        const XKB_STATE_MODS_EFFECTIVE: c_int = 1 << 3;
                        let mut x11_mods = 0u32;
                        unsafe {
                            if (xkb.state_mod_name_is_active)(
                                self.xkb_state,
                                c"Shift".as_ptr(),
                                XKB_STATE_MODS_EFFECTIVE,
                            ) > 0
                            {
                                x11_mods |= 1 << 0;
                            }
                            if (xkb.state_mod_name_is_active)(
                                self.xkb_state,
                                c"Control".as_ptr(),
                                XKB_STATE_MODS_EFFECTIVE,
                            ) > 0
                            {
                                x11_mods |= 1 << 2;
                            }
                            if (xkb.state_mod_name_is_active)(
                                self.xkb_state,
                                c"Mod1".as_ptr(),
                                XKB_STATE_MODS_EFFECTIVE,
                            ) > 0
                            {
                                x11_mods |= 1 << 3;
                            }
                            if (xkb.state_mod_name_is_active)(
                                self.xkb_state,
                                c"Mod4".as_ptr(),
                                XKB_STATE_MODS_EFFECTIVE,
                            ) > 0
                            {
                                x11_mods |= 1 << 6;
                            }
                        }
                        self.mod_state = x11_mods;
                        return;
                    }
                }
                // Fallback modifier bitmask when libxkbcommon is unavailable.
                self.mod_state = depressed & 0x4d;
            }
            _ => {}
        }
    }

    pub(super) fn translate_key(&self, evdev_key: u32, xkb_keycode: u32) -> (u64, String) {
        if let Some(ref xkb) = self.xkb_fns {
            if !self.xkb_state.is_null() {
                let sym = unsafe { (xkb.state_key_get_one_sym)(self.xkb_state, xkb_keycode) };
                let mut buf = [0u8; 32];
                let n = unsafe {
                    (xkb.state_key_get_utf8)(
                        self.xkb_state,
                        xkb_keycode,
                        buf.as_mut_ptr() as *mut c_char,
                        buf.len(),
                    )
                };
                let len = (n.max(0) as usize).min(buf.len().saturating_sub(1));
                let chars = String::from_utf8_lossy(&buf[..len]).into_owned();
                return (sym as u64, chars);
            }
        }
        evdev_fallback_keysym(evdev_key, (self.mod_state & (1 << 0)) != 0)
    }

    pub(super) unsafe fn on_xdg_wm_base_event(
        &mut self,
        target: *mut c_void,
        opcode: u32,
        args: *mut WlArgument,
    ) {
        if opcode == 0 {
            // ping(serial) -> pong(serial)
            let serial = unsafe { (*args.add(0)).u };
            let mut margs = [WlArgument::uint(serial)];
            unsafe {
                self.marshal(target, XDG_WM_BASE_PONG, core::ptr::null(), 0, &mut margs);
                (self.wl_display_flush)(self.display);
            }
        }
    }

    pub(super) unsafe fn on_xdg_surface_event(
        &mut self,
        target: *mut c_void,
        opcode: u32,
        args: *mut WlArgument,
    ) {
        if opcode != 0 {
            return;
        }
        let serial = unsafe { (*args.add(0)).u };
        let mut margs = [WlArgument::uint(serial)];
        unsafe {
            self.marshal(target, XDG_SURFACE_ACK_CONFIGURE, core::ptr::null(), 0, &mut margs);
        }
        let Some(&win_id) = self.xdg_surface_to_id.get(&(target as usize)) else {
            return;
        };
        let mut emit_resize: Option<(u32, u32)> = None;
        let mut should_commit = false;
        if let Some(win) = self.windows.get_mut(&win_id) {
            win.configured = true;
            let forced = win.pending_config_forced;
            win.pending_config_forced = false;
            if let Some((cfg_w, cfg_h)) = win.pending_config_size.take() {
                if cfg_w > 0 && cfg_h > 0 {
                    let cur_total = (
                        win.content_size.0,
                        win.content_size.1.saturating_add(win.top_inset),
                    );
                    if !should_ignore_stale_configure(
                        (cfg_w, cfg_h),
                        cur_total,
                        forced,
                        &win.recent_committed_sizes,
                    ) {
                        let content_h = cfg_h.saturating_sub(win.top_inset).max(1);
                        let new_sz = (cfg_w, content_h);
                        if win.content_size != new_sz {
                            win.content_size = new_sz;
                            emit_resize = Some(new_sz);
                        }
                    }
                }
            }
            if win.visible {
                should_commit = true;
            }
        }
        if let Some((w, h)) = emit_resize {
            self.events.push(X11Event::Resize { win_id, width: w, height: h });
        }
        self.events.push(X11Event::Expose { win_id });
        if should_commit {
            unsafe { self.commit_window_canvas(win_id) };
        }
    }

    pub(super) unsafe fn on_xdg_toplevel_event(
        &mut self,
        target: *mut c_void,
        opcode: u32,
        args: *mut WlArgument,
    ) {
        let Some(&win_id) = self.xdg_toplevel_to_id.get(&(target as usize)) else {
            return;
        };
        match opcode {
            0 => {
                // configure(width, height, states)
                let w = unsafe { (*args.add(0)).i };
                let h = unsafe { (*args.add(1)).i };
                let states_ptr = unsafe { (*args.add(2)).a };
                let forced = unsafe { toplevel_states_force_size(states_ptr) };
                if w > 0 && h > 0 {
                    if let Some(win) = self.windows.get_mut(&win_id) {
                        win.pending_config_size = Some((w as u32, h as u32));
                        win.pending_config_forced = forced;
                    }
                }
            }
            1 => {
                // close
                self.events.push(X11Event::CloseRequested { win_id });
            }
            _ => {}
        }
    }

    pub(super) unsafe fn on_xdg_popup_event(
        &mut self,
        target: *mut c_void,
        opcode: u32,
        args: *mut WlArgument,
    ) {
        let Some(&win_id) = self.xdg_popup_to_id.get(&(target as usize)) else {
            return;
        };
        match opcode {
            0 => {
                // configure(x, y, width, height)
                let w = unsafe { (*args.add(2)).i };
                let h = unsafe { (*args.add(3)).i };
                if w > 0 && h > 0 {
                    if let Some(win) = self.windows.get_mut(&win_id) {
                        win.pending_config_size = Some((w as u32, h as u32));
                    }
                }
            }
            1 => {
                // popup_done
                self.events.push(X11Event::CloseRequested { win_id });
            }
            _ => {}
        }
    }

    pub(super) unsafe fn on_decoration_event(
        &mut self,
        _target: *mut c_void,
        _opcode: u32,
        _args: *mut WlArgument,
    ) {
    }

    // -- Buffer & Surface management ----------------------------------------

    pub(super) unsafe fn destroy_shm_buffer(&self, buf: ShmBuffer) {
        if !buf.wl_buffer.is_null() {
            unsafe {
                self.marshal(buf.wl_buffer, WL_BUFFER_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            }
        }
        if !buf.ptr.is_null() && buf.size > 0 {
            unsafe { munmap(buf.ptr as *mut c_void, buf.size) };
        }
    }

    pub(super) unsafe fn create_shm_buffer(&self, width: u32, height: u32, opaque: bool) -> Option<ShmBuffer> {
        if self.shm.is_null() || width == 0 || height == 0 {
            return None;
        }
        let stride = width.checked_mul(4)?;
        let size = (stride as usize).checked_mul(height as usize)?;
        let fd = create_shm_fd(size)?;
        let ptr = unsafe { mmap(core::ptr::null_mut(), size, PROT_READ | PROT_WRITE, MAP_SHARED, fd, 0) };
        if ptr == MAP_FAILED || ptr.is_null() {
            unsafe { close(fd) };
            return None;
        }
        let mut pool_args = [
            WlArgument::new_id(),
            WlArgument::fd(fd),
            WlArgument::int(size as i32),
        ];
        let pool = unsafe {
            self.marshal(self.shm, WL_SHM_CREATE_POOL, self.if_shm_pool, 0, &mut pool_args)
        };
        unsafe { close(fd) };
        if pool.is_null() {
            unsafe { munmap(ptr, size) };
            return None;
        }

        let format = if opaque {
            WL_SHM_FORMAT_XRGB8888
        } else {
            WL_SHM_FORMAT_ARGB8888
        };
        let mut buf_args = [
            WlArgument::new_id(),
            WlArgument::int(0),
            WlArgument::int(width as i32),
            WlArgument::int(height as i32),
            WlArgument::int(stride as i32),
            WlArgument::uint(format),
        ];
        let wl_buffer = unsafe {
            self.marshal(pool, WL_SHM_POOL_CREATE_BUFFER, self.if_buffer, 0, &mut buf_args)
        };
        unsafe {
            self.marshal(pool, WL_SHM_POOL_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
        }
        if wl_buffer.is_null() {
            unsafe { munmap(ptr, size) };
            return None;
        }

        let busy = Box::new(AtomicBool::new(false));
        let busy_ptr = &*busy as *const AtomicBool as *const c_void;
        unsafe {
            (self.wl_proxy_add_dispatcher)(
                wl_buffer,
                wl_buffer_release_dispatcher,
                busy_ptr,
                core::ptr::null_mut(),
            );
        }

        Some(ShmBuffer {
            wl_buffer,
            ptr: ptr as *mut u8,
            size,
            width,
            height,
            busy,
            damage: SlotDamage::Full,
        })
    }

    pub(super) fn ensure_canvas(win: &mut WlWindow) {
        let w = win.content_size.0.max(1);
        let h = win.content_size.1.saturating_add(win.top_inset).max(1);
        if win.canvas_w == w && win.canvas_h == h && win.canvas.len() == (w as usize) * (h as usize) * 4 {
            return;
        }
        let mut next = vec![0x20u8; (w as usize) * (h as usize) * 4];
        for px in next.chunks_exact_mut(4) {
            px[0] = 0x20;
            px[1] = 0x20;
            px[2] = 0x20;
            px[3] = 0xff;
        }
        if win.canvas_w > 0 && win.canvas_h > 0 && !win.canvas.is_empty() {
            let copy_w = (w.min(win.canvas_w) as usize) * 4;
            let copy_h = h.min(win.canvas_h) as usize;
            let old_stride = (win.canvas_w as usize) * 4;
            let new_stride = (w as usize) * 4;
            for row in 0..copy_h {
                let s = row * old_stride;
                let d = row * new_stride;
                if s + copy_w <= win.canvas.len() && d + copy_w <= next.len() {
                    next[d..d + copy_w].copy_from_slice(&win.canvas[s..s + copy_w]);
                }
            }
        }
        win.canvas = next;
        win.canvas_w = w;
        win.canvas_h = h;
        win.dirty_rect = None;
        for b in &mut win.buffers {
            b.damage = SlotDamage::Full;
        }
    }

    pub(super) unsafe fn commit_window_canvas(&mut self, win_id: u64) {
        unsafe { self.commit_window_canvas_with_damage(win_id, None) };
    }

    pub(super) unsafe fn commit_window_canvas_with_damage(
        &mut self,
        win_id: u64,
        explicit_damage: Option<&[(i32, i32, i32, i32)]>,
    ) {
        let (wl_surface, xdg_surface, w, h, configured, visible, opaque) = {
            let Some(win) = self.windows.get_mut(&win_id) else {
                return;
            };
            Self::ensure_canvas(win);
            (
                win.wl_surface,
                win.xdg_surface,
                win.canvas_w,
                win.canvas_h,
                win.configured,
                win.visible,
                !win.override_redirect,
            )
        };
        if wl_surface.is_null() || !visible || !configured || w == 0 || h == 0 {
            return;
        }

        // Recycle an idle buffer of matching size, or allocate a fresh one.
        let pick_buffer = |st: &mut Self| -> (Option<usize>, Option<usize>, usize, Vec<ShmBuffer>) {
            let mut chosen_idx: Option<usize> = None;
            let mut fallback_idx: Option<usize> = None;
            let mut to_destroy: Vec<ShmBuffer> = Vec::new();
            let mut matching_count = 0usize;
            if let Some(win) = st.windows.get_mut(&win_id) {
                let mut i = 0;
                while i < win.buffers.len() {
                    let b = &win.buffers[i];
                    if !b.busy.load(Ordering::Acquire) {
                        if b.width == w && b.height == h {
                            chosen_idx = Some(i);
                            break;
                        } else {
                            to_destroy.push(win.buffers.remove(i));
                            continue;
                        }
                    } else if b.width == w && b.height == h {
                        matching_count += 1;
                        if fallback_idx.is_none() {
                            fallback_idx = Some(i);
                        }
                    }
                    i += 1;
                }
            }
            (chosen_idx, fallback_idx, matching_count, to_destroy)
        };

        let (mut chosen_idx, mut fallback_idx, mut matching_count, mut to_destroy) = pick_buffer(self);
        if chosen_idx.is_none() && matching_count > 0 {
            unsafe { self.pump_nonblocking() };
            let still_matches = self.windows.get(&win_id).is_some_and(|win| {
                win.visible && win.configured && win.canvas_w == w && win.canvas_h == h
            });
            if !still_matches {
                for old in to_destroy {
                    unsafe { self.destroy_shm_buffer(old) };
                }
                return;
            }
            let (c2, f2, m2, d2) = pick_buffer(self);
            chosen_idx = c2;
            fallback_idx = f2;
            matching_count = m2;
            to_destroy.extend(d2);
        }
        for old in to_destroy {
            unsafe { self.destroy_shm_buffer(old) };
        }

        const MAX_SHM_BUFFERS_PER_WINDOW: usize = 4;
        let buf_idx = if let Some(idx) = chosen_idx {
            idx
        } else if matching_count >= MAX_SHM_BUFFERS_PER_WINDOW {
            if let Some(idx) = fallback_idx {
                idx
            } else {
                return;
            }
        } else {
            let Some(new_buf) = (unsafe { self.create_shm_buffer(w, h, opaque) }) else {
                return;
            };
            let Some(win) = self.windows.get_mut(&win_id) else {
                unsafe { self.destroy_shm_buffer(new_buf) };
                return;
            };
            win.buffers.push(new_buf);
            win.buffers.len() - 1
        };

        let (wl_buffer, dmg_rect, slot_was_full) = {
            let Some(win) = self.windows.get_mut(&win_id) else {
                return;
            };
            let slot = &mut win.buffers[buf_idx];
            let was_full = matches!(slot.damage, SlotDamage::Full);
            match slot.damage {
                SlotDamage::Clean => {}
                SlotDamage::Full => {
                    let copy_len = slot.size.min(win.canvas.len());
                    unsafe {
                        core::ptr::copy_nonoverlapping(win.canvas.as_ptr(), slot.ptr, copy_len);
                    }
                }
                SlotDamage::Rect(rx, ry, rw, rh) => {
                    let x0 = rx.clamp(0, w as i32) as usize;
                    let x1 = (rx + rw).clamp(0, w as i32) as usize;
                    let y0 = ry.clamp(0, h as i32) as usize;
                    let y1 = (ry + rh).clamp(0, h as i32) as usize;
                    if x0 < x1 && y0 < y1 {
                        let stride = (w as usize) * 4;
                        let row_bytes = (x1 - x0) * 4;
                        let x_off = x0 * 4;
                        for row in y0..y1 {
                            let off = row * stride + x_off;
                            if off + row_bytes <= win.canvas.len() && off + row_bytes <= slot.size {
                                unsafe {
                                    core::ptr::copy_nonoverlapping(
                                        win.canvas.as_ptr().add(off),
                                        slot.ptr.add(off),
                                        row_bytes,
                                    );
                                }
                            }
                        }
                    }
                }
            }
            slot.damage = SlotDamage::Clean;
            slot.busy.store(true, Ordering::Release);
            let dr = win.dirty_rect.take();
            win.dirty = false;
            win.recent_committed_sizes.retain(|&s| s != (w, h));
            win.recent_committed_sizes.push((w, h));
            if win.recent_committed_sizes.len() > 2 {
                win.recent_committed_sizes.remove(0);
            }
            (slot.wl_buffer, dr, was_full)
        };

        unsafe {
            if !xdg_surface.is_null() {
                let mut gargs = [
                    WlArgument::int(0),
                    WlArgument::int(0),
                    WlArgument::int(w as i32),
                    WlArgument::int(h as i32),
                ];
                self.marshal(xdg_surface, XDG_SURFACE_SET_WINDOW_GEOMETRY, core::ptr::null(), 0, &mut gargs);
            }
            let mut aargs = [WlArgument::obj(wl_buffer), WlArgument::int(0), WlArgument::int(0)];
            self.marshal(wl_surface, WL_SURFACE_ATTACH, core::ptr::null(), 0, &mut aargs);
            let dmg_op = if self.compositor_version >= 4 {
                WL_SURFACE_DAMAGE_BUFFER
            } else {
                WL_SURFACE_DAMAGE
            };
            if let Some(rects) = explicit_damage.filter(|r| !slot_was_full && !r.is_empty()) {
                for &(rx, ry, rw, rh) in rects {
                    let mut dargs = [
                        WlArgument::int(rx.clamp(0, w as i32)),
                        WlArgument::int(ry.clamp(0, h as i32)),
                        WlArgument::int(rw.clamp(1, w as i32)),
                        WlArgument::int(rh.clamp(1, h as i32)),
                    ];
                    self.marshal(wl_surface, dmg_op, core::ptr::null(), 0, &mut dargs);
                }
            } else {
                let (dx, dy, dw, dh) = if slot_was_full {
                    (0, 0, w as i32, h as i32)
                } else {
                    dmg_rect.unwrap_or((0, 0, w as i32, h as i32))
                };
                let mut dargs = [
                    WlArgument::int(dx.clamp(0, w as i32)),
                    WlArgument::int(dy.clamp(0, h as i32)),
                    WlArgument::int(dw.clamp(1, w as i32)),
                    WlArgument::int(dh.clamp(1, h as i32)),
                ];
                self.marshal(wl_surface, dmg_op, core::ptr::null(), 0, &mut dargs);
            }
            self.marshal(wl_surface, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
            (self.wl_display_flush)(self.display);
        }
    }

    pub(super) unsafe fn attach_xdg_role(&mut self, win_id: u64) {
        if self.xdg_wm_base.is_null() {
            return;
        }
        let (wl_surface, override_redirect, pos, content_size, top_inset, title, fullscreen_did, popup_parent) = {
            let Some(win) = self.windows.get(&win_id) else {
                return;
            };
            if !win.xdg_surface.is_null() {
                return;
            }
            (
                win.wl_surface,
                win.override_redirect,
                win.pos,
                win.content_size,
                win.top_inset,
                win.title.clone(),
                win.fullscreen_display_id,
                win.popup_parent,
            )
        };
        if wl_surface.is_null() {
            return;
        }

        let mut sargs = [WlArgument::new_id(), WlArgument::obj(wl_surface)];
        let xdg_surface = unsafe {
            self.marshal(
                self.xdg_wm_base,
                XDG_WM_BASE_GET_XDG_SURFACE,
                self.xdg.xdg_surface,
                0,
                &mut sargs,
            )
        };
        if xdg_surface.is_null() {
            return;
        }
        unsafe { self.add_dispatcher(xdg_surface, dispatch_xdg_surface) };
        self.xdg_surface_to_id.insert(xdg_surface as usize, win_id);

        let total_w = content_size.0.max(1) as i32;
        let total_h = content_size.1.saturating_add(top_inset).max(1) as i32;

        let mut xdg_toplevel = core::ptr::null_mut();
        let mut xdg_popup = core::ptr::null_mut();
        let mut decoration = core::ptr::null_mut();

        let is_popup_role = should_use_popup_role(
            fullscreen_did,
            popup_parent.is_some(),
            override_redirect,
            total_w,
            total_h,
        );
        let parent_xdg = if is_popup_role {
            popup_parent
                .and_then(|(pid, rx, ry)| {
                    self.windows
                        .get(&pid)
                        .filter(|pw| !pw.xdg_surface.is_null() && pw.visible)
                        .map(|pw| (pw.xdg_surface, rx, ry))
                })
                .or_else(|| {
                    let parent_id = select_popup_parent_toplevel(
                        self.last_active_toplevel,
                        self.windows
                            .iter()
                            .filter(|&(&id, _)| id != win_id)
                            .map(|(&id, w)| {
                                (id, !w.xdg_surface.is_null(), w.visible, w.override_redirect)
                            }),
                    )?;
                    let pw = self.windows.get(&parent_id)?;
                    Some((
                        pw.xdg_surface,
                        pos.0.saturating_sub(pw.pos.0),
                        pos.1.saturating_sub(pw.pos.1),
                    ))
                })
        } else {
            None
        };

        if let Some((parent_xdg_surface, rel_x, rel_y)) = parent_xdg {
            let mut pargs = [WlArgument::new_id()];
            let positioner = unsafe {
                self.marshal(
                    self.xdg_wm_base,
                    XDG_WM_BASE_CREATE_POSITIONER,
                    self.xdg.xdg_positioner,
                    0,
                    &mut pargs,
                )
            };
            if !positioner.is_null() {
                unsafe {
                    let mut sz = [WlArgument::int(total_w), WlArgument::int(total_h)];
                    self.marshal(positioner, XDG_POSITIONER_SET_SIZE, core::ptr::null(), 0, &mut sz);
                    let mut ar = [
                        WlArgument::int(rel_x),
                        WlArgument::int(rel_y),
                        WlArgument::int(1),
                        WlArgument::int(1),
                    ];
                    self.marshal(positioner, XDG_POSITIONER_SET_ANCHOR_RECT, core::ptr::null(), 0, &mut ar);
                    let mut an = [WlArgument::uint(XDG_POSITIONER_ANCHOR_TOP_LEFT)];
                    self.marshal(positioner, XDG_POSITIONER_SET_ANCHOR, core::ptr::null(), 0, &mut an);
                    let mut gr = [WlArgument::uint(XDG_POSITIONER_GRAVITY_BOTTOM_RIGHT)];
                    self.marshal(positioner, XDG_POSITIONER_SET_GRAVITY, core::ptr::null(), 0, &mut gr);
                    let mut ca = [WlArgument::uint(0x3f)]; // slide + flip + resize adjustments
                    self.marshal(
                        positioner,
                        XDG_POSITIONER_SET_CONSTRAINT_ADJUSTMENT,
                        core::ptr::null(),
                        0,
                        &mut ca,
                    );
                    let mut off = [WlArgument::int(0), WlArgument::int(0)];
                    self.marshal(positioner, XDG_POSITIONER_SET_OFFSET, core::ptr::null(), 0, &mut off);

                    let mut pop_args = [
                        WlArgument::new_id(),
                        WlArgument::obj(parent_xdg_surface),
                        WlArgument::obj(positioner),
                    ];
                    xdg_popup = self.marshal(
                        xdg_surface,
                        XDG_SURFACE_GET_POPUP,
                        self.xdg.xdg_popup,
                        0,
                        &mut pop_args,
                    );
                    self.marshal(
                        positioner,
                        XDG_POSITIONER_DESTROY,
                        core::ptr::null(),
                        WL_MARSHAL_FLAG_DESTROY,
                        &mut [],
                    );
                }
                if !xdg_popup.is_null() {
                    if {
                        static TRACE_GUI: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
                        *TRACE_GUI.get_or_init(|| std::env::var_os("MACRUN_TRACE_GUI").is_some())
                    } {
                        eprintln!(
                            "[macrun-gui] Wayland attach_xdg_popup(id={win_id}, pos=({},{}) rel=({rel_x},{rel_y}), {total_w}x{total_h})",
                            pos.0, pos.1
                        );
                    }
                    unsafe { self.add_dispatcher(xdg_popup, dispatch_xdg_popup) };
                    self.xdg_popup_to_id.insert(xdg_popup as usize, win_id);
                }
            }
        }

        if xdg_popup.is_null() {
            let mut targs = [WlArgument::new_id()];
            xdg_toplevel = unsafe {
                self.marshal(
                    xdg_surface,
                    XDG_SURFACE_GET_TOPLEVEL,
                    self.xdg.xdg_toplevel,
                    0,
                    &mut targs,
                )
            };
            if !xdg_toplevel.is_null() {
                unsafe { self.add_dispatcher(xdg_toplevel, dispatch_xdg_toplevel) };
                self.xdg_toplevel_to_id.insert(xdg_toplevel as usize, win_id);
                if !override_redirect {
                    self.last_active_toplevel = Some(win_id);
                }
                if let Ok(ctitle) = CString::new(title.as_str()) {
                    let mut a = [WlArgument::str(ctitle.as_ptr())];
                    unsafe {
                        self.marshal(xdg_toplevel, XDG_TOPLEVEL_SET_TITLE, core::ptr::null(), 0, &mut a);
                    }
                }
                let mut app_a = [WlArgument::str(c"macrun".as_ptr())];
                unsafe {
                    self.marshal(xdg_toplevel, XDG_TOPLEVEL_SET_APP_ID, core::ptr::null(), 0, &mut app_a);
                }
                if !override_redirect && fullscreen_did.is_none() && !self.decoration_manager.is_null() {
                    let mut dargs = [WlArgument::new_id(), WlArgument::obj(xdg_toplevel)];
                    decoration = unsafe {
                        self.marshal(
                            self.decoration_manager,
                            ZXDG_DECORATION_MANAGER_GET_TOPLEVEL_DECORATION,
                            self.xdg.zxdg_toplevel_decoration_v1,
                            0,
                            &mut dargs,
                        )
                    };
                    if !decoration.is_null() {
                        unsafe {
                            self.add_dispatcher(decoration, dispatch_decoration);
                            let mut mode = [WlArgument::uint(ZXDG_TOPLEVEL_DECORATION_MODE_SERVER_SIDE)];
                            self.marshal(
                                decoration,
                                ZXDG_TOPLEVEL_DECORATION_SET_MODE,
                                core::ptr::null(),
                                0,
                                &mut mode,
                            );
                        }
                    }
                }
                if let Some(did) = fullscreen_did {
                    let out_ptr = self
                        .output_infos
                        .get(did.saturating_sub(1) as usize)
                        .map(|r| r.proxy)
                        .unwrap_or(core::ptr::null_mut());
                    let mut fs_args = [WlArgument::obj(out_ptr)];
                    unsafe {
                        let _ = self.marshal(
                            xdg_toplevel,
                            XDG_TOPLEVEL_SET_FULLSCREEN,
                            core::ptr::null(),
                            0,
                            &mut fs_args,
                        );
                    }
                }
            }
        }

        if let Some(win) = self.windows.get_mut(&win_id) {
            win.xdg_surface = xdg_surface;
            win.xdg_toplevel = xdg_toplevel;
            win.xdg_popup = xdg_popup;
            win.decoration = decoration;
            win.configured = false;
        }

        // Initial empty commit to trigger xdg_surface::configure.
        unsafe {
            self.marshal(wl_surface, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
            (self.wl_display_roundtrip)(self.display);
        }
    }

    pub(super) unsafe fn detach_xdg_role(&mut self, win_id: u64) {
        let Some(win) = self.windows.get_mut(&win_id) else {
            return;
        };
        let deco = core::mem::replace(&mut win.decoration, core::ptr::null_mut());
        let popup = core::mem::replace(&mut win.xdg_popup, core::ptr::null_mut());
        let toplevel = core::mem::replace(&mut win.xdg_toplevel, core::ptr::null_mut());
        let xdg_surf = core::mem::replace(&mut win.xdg_surface, core::ptr::null_mut());
        let wl_surf = win.wl_surface;
        win.configured = false;

        if !popup.is_null() {
            self.xdg_popup_to_id.remove(&(popup as usize));
        }
        if !toplevel.is_null() {
            self.xdg_toplevel_to_id.remove(&(toplevel as usize));
        }
        if !xdg_surf.is_null() {
            self.xdg_surface_to_id.remove(&(xdg_surf as usize));
        }

        unsafe {
            if !deco.is_null() {
                self.marshal(deco, ZXDG_TOPLEVEL_DECORATION_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            }
            if !popup.is_null() {
                self.marshal(popup, XDG_POPUP_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            }
            if !toplevel.is_null() {
                self.marshal(toplevel, XDG_TOPLEVEL_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            }
            if !xdg_surf.is_null() {
                self.marshal(xdg_surf, XDG_SURFACE_DESTROY, core::ptr::null(), WL_MARSHAL_FLAG_DESTROY, &mut []);
            }
            if !wl_surf.is_null() {
                let mut aargs = [WlArgument::obj(core::ptr::null_mut()), WlArgument::int(0), WlArgument::int(0)];
                self.marshal(wl_surf, WL_SURFACE_ATTACH, core::ptr::null(), 0, &mut aargs);
                self.marshal(wl_surf, WL_SURFACE_COMMIT, core::ptr::null(), 0, &mut []);
            }
            (self.wl_display_flush)(self.display);
        }
    }

    pub(super) unsafe fn pump_nonblocking(&mut self) {
        unsafe {
            (self.wl_display_flush)(self.display);
            let _ = (self.wl_display_dispatch_pending)(self.display);
            while (self.wl_display_prepare_read)(self.display) != 0 {
                if (self.wl_display_dispatch_pending)(self.display) < 0 {
                    return;
                }
            }
            let _ = (self.wl_display_flush)(self.display);
            let mut pfd = PollFd {
                fd: self.fd,
                events: POLLIN,
                revents: 0,
            };
            let pr = poll(&raw mut pfd, 1, 0);
            if pr > 0 && (pfd.revents & POLLIN) != 0 {
                let _ = (self.wl_display_read_events)(self.display);
            } else {
                (self.wl_display_cancel_read)(self.display);
            }
            let _ = (self.wl_display_dispatch_pending)(self.display);
            let _ = (self.wl_display_flush)(self.display);
        }
    }
}

/// Basic evdev-to-X11 keysym fallback when `libxkbcommon.so.0` is unavailable.
pub(super) fn evdev_fallback_keysym(evdev_key: u32, shift: bool) -> (u64, String) {
    let special = match evdev_key {
        1 => (0xff1b, "\x1b"),
        14 => (0xff08, "\x7f"),
        15 => (0xff09, "\t"),
        28 => (0xff0d, "\r"),
        57 => (0x0020, " "),
        102 => (0xff50, ""),
        103 => (0xff52, ""),
        104 => (0xff55, ""),
        105 => (0xff51, ""),
        106 => (0xff53, ""),
        107 => (0xff57, ""),
        108 => (0xff54, ""),
        109 => (0xff56, ""),
        111 => (0xffff, ""),
        _ => (0, ""),
    };
    if special.0 != 0 {
        return (special.0, special.1.to_string());
    }
    let ch = match evdev_key {
        2..=11 => {
            let unshifted = b"1234567890"[(evdev_key - 2) as usize] as char;
            let shifted = b"!@#$%^&*()"[(evdev_key - 2) as usize] as char;
            Some(if shift { shifted } else { unshifted })
        }
        16..=25 => {
            let c = b"qwertyuiop"[(evdev_key - 16) as usize] as char;
            Some(if shift { c.to_ascii_uppercase() } else { c })
        }
        30..=38 => {
            let c = b"asdfghjkl"[(evdev_key - 30) as usize] as char;
            Some(if shift { c.to_ascii_uppercase() } else { c })
        }
        44..=50 => {
            let c = b"zxcvbnm"[(evdev_key - 44) as usize] as char;
            Some(if shift { c.to_ascii_uppercase() } else { c })
        }
        12 => Some(if shift { '_' } else { '-' }),
        13 => Some(if shift { '+' } else { '=' }),
        26 => Some(if shift { '{' } else { '[' }),
        27 => Some(if shift { '}' } else { ']' }),
        39 => Some(if shift { ':' } else { ';' }),
        40 => Some(if shift { '"' } else { '\'' }),
        41 => Some(if shift { '~' } else { '`' }),
        43 => Some(if shift { '|' } else { '\\' }),
        51 => Some(if shift { '<' } else { ',' }),
        52 => Some(if shift { '>' } else { '.' }),
        53 => Some(if shift { '?' } else { '/' }),
        _ => None,
    };
    if let Some(c) = ch {
        (c as u64, c.to_string())
    } else {
        (0, String::new())
    }
}

pub(super) fn should_use_popup_role(
    fullscreen_did: Option<u32>,
    has_popup_parent: bool,
    override_redirect: bool,
    total_w: i32,
    total_h: i32,
) -> bool {
    fullscreen_did.is_none()
        && (has_popup_parent || (override_redirect && (total_w < 640 || total_h < 360)))
}

pub(super) fn select_popup_parent_toplevel(
    last_active: Option<u64>,
    candidates: impl IntoIterator<Item = (u64, bool, bool, bool)>,
) -> Option<u64> {
    let mut fallback: Option<u64> = None;
    let mut last_valid = false;
    for (id, has_xdg, visible, override_redirect) in candidates {
        if !has_xdg || !visible || override_redirect {
            continue;
        }
        if last_active == Some(id) {
            last_valid = true;
        }
        fallback = Some(fallback.map_or(id, |prev| prev.max(id)));
    }
    if last_valid {
        last_active
    } else {
        fallback
    }
}
