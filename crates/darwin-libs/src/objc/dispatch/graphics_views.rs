use crate::objc::*;
use super::MsgArgs;

#[allow(unused_variables)]
pub(super) fn dispatch(args: &MsgArgs, handled: &mut bool) -> *mut c_void {
    let MsgArgs {
        self_obj,
        sel,
        sname,
        a1,
        a2,
        a3,
        a4,
        xmm0,
        xmm1,
        xmm2,
        xmm3,
        stack_rect,
    } = *args;
    match sname {
        "initWithAttributes:" => {
            let mut pix: *mut c_void = core::ptr::null_mut();
            let mut npix: c_int = 0;
            let err = darwin_gui::opengl::cgl_choose_pixel_format(
                a1 as *const c_int,
                &raw mut pix,
                &raw mut npix,
            );
            if err == 0 && !pix.is_null() {
                let prev = OPENGL_PIXEL_FORMATS.lock()
                    .insert(
                        self_obj as usize,
                        OpenGLPixelFormatState {
                            cgl_pixfmt: pix as usize,
                            objc_refcount: 1,
                        },
                    );
                if let Some(old) = prev {
                    if old.cgl_pixfmt != 0 && old.cgl_pixfmt != pix as usize {
                        darwin_gui::opengl::cgl_release_pixel_format(old.cgl_pixfmt as *mut c_void);
                    }
                } else {
                    ACTIVE_NSGL_OBJECTS.fetch_add(1, Ordering::Release);
                }
                self_obj
            } else {
                core::ptr::null_mut()
            }
        }
        "initWithCGLPixelFormatObj:" => {
            if a1.is_null() {
                return core::ptr::null_mut();
            }
            darwin_gui::opengl::cgl_retain_pixel_format(a1);
            let prev = OPENGL_PIXEL_FORMATS.lock()
                .insert(
                    self_obj as usize,
                    OpenGLPixelFormatState {
                        cgl_pixfmt: a1 as usize,
                        objc_refcount: 1,
                    },
                );
            if let Some(old) = prev {
                if old.cgl_pixfmt != 0 && old.cgl_pixfmt != a1 as usize {
                    darwin_gui::opengl::cgl_release_pixel_format(old.cgl_pixfmt as *mut c_void);
                }
            } else {
                ACTIVE_NSGL_OBJECTS.fetch_add(1, Ordering::Release);
            }
            self_obj
        }
        "CGLPixelFormatObj" => OPENGL_PIXEL_FORMATS.lock().get(&(self_obj as usize)).map(|st| st.cgl_pixfmt)
            .unwrap_or(0) as *mut c_void,
        "getValues:forAttribute:forVirtualScreen:" => {
            let cgl_pf = OPENGL_PIXEL_FORMATS.lock().get(&(self_obj as usize)).map(|st| st.cgl_pixfmt)
                .unwrap_or(0);
            if cgl_pf != 0 {
                darwin_gui::opengl::cgl_describe_pixel_format(
                    cgl_pf as *mut c_void,
                    a3 as c_int,
                    a2 as c_int,
                    a1 as *mut c_int,
                );
            }
            core::ptr::null_mut()
        }
        "numberOfVirtualScreens" => 1usize as *mut c_void,
        "currentVirtualScreen" => 0usize as *mut c_void,
        "initWithFrame:pixelFormat:" => {
            let r = sanitize_view_rect(stack_rect);
            WINDOW_FRAMES.lock().insert(self_obj as usize, r);
            if !a1.is_null() {
                NSOPENGLVIEW_PIXFMTS.lock().insert(self_obj as usize, a1 as usize);
            }
            self_obj
        }
        "openGLContext" => {
            let v = self_obj as usize;
            if let Some(ctx) = NSOPENGLVIEW_CONTEXTS.lock().get(&v).copied() {
                if ctx != 0 {
                    return ctx as *mut c_void;
                }
            }
            let pf = NSOPENGLVIEW_PIXFMTS.lock().get(&v).copied().unwrap_or(0);
            if pf != 0 {
                let ctx_alloc = objc_alloc((&raw const OBJC_CLASS_NSOPENGLCONTEXT) as *mut c_void);
                let init_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> *mut c_void =
                    unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                let ctx = init_fn(
                    ctx_alloc,
                    sel_register_name(c"initWithFormat:shareContext:".as_ptr()),
                    pf as *mut c_void,
                    core::ptr::null_mut(),
                );
                if !ctx.is_null() {
                    NSOPENGLVIEW_CONTEXTS.lock().insert(v, ctx as usize);
                    let _ = msg_send1(ctx, sel_register_name(c"setView:".as_ptr()), self_obj);
                    return ctx;
                }
            }
            core::ptr::null_mut()
        }
        "setOpenGLContext:" => {
            let v = self_obj as usize;
            if a1.is_null() {
                NSOPENGLVIEW_CONTEXTS.lock().remove(&v);
            } else {
                NSOPENGLVIEW_CONTEXTS.lock().insert(v, a1 as usize);
                let _ = msg_send1(a1, sel_register_name(c"setView:".as_ptr()), self_obj);
            }
            core::ptr::null_mut()
        }
        "clearGLContext" => {
            if let Some(ctx) = NSOPENGLVIEW_CONTEXTS.lock().remove(&(self_obj as usize)) {
                if ctx != 0 {
                    let _ = msg_send0(ctx as *mut c_void, c"clearDrawable");
                }
            }
            core::ptr::null_mut()
        }
        "initWithFormat:shareContext:" => {
            if a1.is_null() {
                return core::ptr::null_mut();
            }
            let cgl_pf = OPENGL_PIXEL_FORMATS.lock().get(&(a1 as usize)).map(|st| st.cgl_pixfmt)
                .unwrap_or(0);
            if cgl_pf == 0 {
                return core::ptr::null_mut();
            }
            let share_cgl = if a2 != 0 {
                OPENGL_CONTEXTS.lock().get(&a2).map(|st| st.cgl_ctx)
                    .unwrap_or(0)
            } else {
                0
            };
            let mut cgl_ctx: *mut c_void = core::ptr::null_mut();
            let err = darwin_gui::opengl::cgl_create_context(
                cgl_pf as *mut c_void,
                share_cgl as *mut c_void,
                &raw mut cgl_ctx,
            );
            if err == 0 && !cgl_ctx.is_null() {
                let _ = retain_nsgl_object(a1);
                let prev = OPENGL_CONTEXTS.lock()
                    .insert(
                        self_obj as usize,
                        OpenGLContextState {
                            cgl_ctx: cgl_ctx as usize,
                            pixel_format_obj: a1 as usize,
                            view_obj: 0,
                            objc_refcount: 1,
                        },
                    );
                if let Some(old) = prev {
                    if old.cgl_ctx != 0 && old.cgl_ctx != cgl_ctx as usize {
                        darwin_gui::opengl::cgl_release_context(old.cgl_ctx as *mut c_void);
                    }
                    if old.pixel_format_obj != 0 {
                        let _ = release_nsgl_object(old.pixel_format_obj as *mut c_void);
                    }
                } else {
                    ACTIVE_NSGL_OBJECTS.fetch_add(1, Ordering::Release);
                }
                self_obj
            } else {
                core::ptr::null_mut()
            }
        }
        "initWithCGLContextObj:" => {
            if a1.is_null() {
                return core::ptr::null_mut();
            }
            darwin_gui::opengl::cgl_retain_context(a1);
            if darwin_gui::opengl::cgl_get_context_retain_count(a1) == 0 {
                return core::ptr::null_mut();
            }
            let prev = OPENGL_CONTEXTS.lock()
                .insert(
                    self_obj as usize,
                    OpenGLContextState {
                        cgl_ctx: a1 as usize,
                        pixel_format_obj: 0,
                        view_obj: 0,
                        objc_refcount: 1,
                    },
                );
            if let Some(old) = prev {
                if old.cgl_ctx != 0 && old.cgl_ctx != a1 as usize {
                    darwin_gui::opengl::cgl_release_context(old.cgl_ctx as *mut c_void);
                }
                if old.pixel_format_obj != 0 {
                    let _ = release_nsgl_object(old.pixel_format_obj as *mut c_void);
                }
            } else {
                ACTIVE_NSGL_OBJECTS.fetch_add(1, Ordering::Release);
            }
            self_obj
        }
        "CGLContextObj" => OPENGL_CONTEXTS.lock().get(&(self_obj as usize)).map(|st| st.cgl_ctx)
            .unwrap_or(0) as *mut c_void,
        "pixelFormat" => {
            if let Some(pf) = METAL_LAYERS.lock().get(&(self_obj as usize)).map(|s| s.pixel_format) {
                return pf as *mut c_void;
            }
            let st_opt = OPENGL_CONTEXTS.lock().get(&(self_obj as usize)).copied();
            let Some(st) = st_opt else {
                return NSOPENGLVIEW_PIXFMTS
                    .lock()
                    .get(&(self_obj as usize))
                    .copied()
                    .unwrap_or(0) as *mut c_void;
            };
            if st.pixel_format_obj != 0 {
                return st.pixel_format_obj as *mut c_void;
            }
            if st.cgl_ctx == 0 {
                return core::ptr::null_mut();
            }
            let cgl_pf = darwin_gui::opengl::cgl_get_pixel_format(st.cgl_ctx as *mut c_void);
            if cgl_pf.is_null() {
                return core::ptr::null_mut();
            }
            let pf_obj = objc_alloc((&raw const OBJC_CLASS_NSOPENGLPIXELFORMAT) as *mut c_void);
            if pf_obj.is_null() {
                return core::ptr::null_mut();
            }
            darwin_gui::opengl::cgl_retain_pixel_format(cgl_pf);
            OPENGL_PIXEL_FORMATS.lock()
                .insert(
                    pf_obj as usize,
                    OpenGLPixelFormatState {
                        cgl_pixfmt: cgl_pf as usize,
                        objc_refcount: 1,
                    },
                );
            ACTIVE_NSGL_OBJECTS.fetch_add(1, Ordering::Release);
            if let Some(ctx_st) = OPENGL_CONTEXTS.lock().get_mut(&(self_obj as usize))
            {
                ctx_st.pixel_format_obj = pf_obj as usize;
            }
            pf_obj
        }
        "setView:" => {
            let new_view = a1 as usize;
            let update_info = OPENGL_CONTEXTS
                .lock()
                .get_mut(&(self_obj as usize))
                .map(|st| {
                    let old_view = st.view_obj;
                    st.view_obj = new_view;
                    (old_view, st.cgl_ctx)
                });
            if let Some((old_view, cgl_ctx)) = update_info {
                if old_view != 0 && old_view != new_view {
                    if let Some(vec) = VIEW_GL_CONTEXTS.lock().get_mut(&old_view)
                    {
                        vec.retain(|&c| c != self_obj as usize);
                    }
                }
                if new_view == 0 {
                    if cgl_ctx != 0 {
                        darwin_gui::opengl::cgl_clear_drawable(cgl_ctx as *mut c_void);
                    }
                } else {
                    {
                        let mut guard = VIEW_GL_CONTEXTS.lock();
                        let vec = guard
                            .entry(new_view)
                            .or_insert_with(Vec::new);
                        if !vec.contains(&(self_obj as usize)) {
                            vec.push(self_obj as usize);
                        }
                    }
                    if cgl_ctx != 0 {
                        if let Some((win_id, x, y, w, h)) = view_window_and_x11_rect(new_view) {
                            darwin_gui::opengl::cgl_set_view_window(
                                cgl_ctx as *mut c_void,
                                win_id,
                                x,
                                y,
                                w,
                                h,
                            );
                            darwin_gui::opengl::cgl_set_view_hidden(
                                cgl_ctx as *mut c_void,
                                is_view_or_ancestor_hidden(new_view),
                            );
                        }
                    }
                }
            }
            if update_info.is_none() {
                VIEW_CTRL_VIEWS.lock()
                    .insert(self_obj as usize, new_view);
            }
            core::ptr::null_mut()
        }
        "view" => {
            if let Some(v) = OPENGL_CONTEXTS.lock().get(&(self_obj as usize)).map(|st| st.view_obj)
            {
                v as *mut c_void
            } else {
                ensure_view_controller_loaded(self_obj)
            }
        }
        "clearDrawable" => {
            let clear_info = OPENGL_CONTEXTS
                .lock()
                .get_mut(&(self_obj as usize))
                .map(|st| {
                    let old_view = st.view_obj;
                    st.view_obj = 0;
                    (old_view, st.cgl_ctx)
                });
            if let Some((old_view, cgl_ctx)) = clear_info {
                if old_view != 0 {
                    if let Some(vec) = VIEW_GL_CONTEXTS.lock().get_mut(&old_view)
                    {
                        vec.retain(|&c| c != self_obj as usize);
                    }
                }
                if cgl_ctx != 0 {
                    darwin_gui::opengl::cgl_clear_drawable(cgl_ctx as *mut c_void);
                }
            }
            core::ptr::null_mut()
        }
        "makeCurrentContext" => {
            let cgl_ctx = OPENGL_CONTEXTS.lock().get(&(self_obj as usize)).map(|st| st.cgl_ctx)
                .unwrap_or(0);
            if cgl_ctx != 0 {
                darwin_gui::opengl::cgl_set_current_context(cgl_ctx as *mut c_void);
                CURRENT_NSGL_CONTEXT.with(|c| c.set(self_obj as usize));
            }
            core::ptr::null_mut()
        }
        "clearCurrentContext" => {
            if is_nsgl_context_receiver(self_obj) {
                CURRENT_NSGL_CONTEXT.with(|c| c.set(0));
                darwin_gui::opengl::cgl_set_current_context(core::ptr::null_mut());
            }
            core::ptr::null_mut()
        }
        "currentContext" => {
            if !is_nsgl_context_receiver(self_obj) {
                return CURRENT_NS_GRAPHICS_CTX.with(|c| c.get()) as *mut c_void;
            }
            let cgl_cur = darwin_gui::opengl::cgl_get_current_context() as usize;
            if cgl_cur == 0 {
                CURRENT_NSGL_CONTEXT.with(|c| c.set(0));
                return core::ptr::null_mut();
            }
            let ns_cur = CURRENT_NSGL_CONTEXT.with(|c| c.get());
            let resolved = {
                let map = OPENGL_CONTEXTS.lock();
                if ns_cur != 0 && map.get(&ns_cur).is_some_and(|st| st.cgl_ctx == cgl_cur) {
                    ns_cur
                } else {
                    map.iter()
                        .find_map(|(&k, st)| if st.cgl_ctx == cgl_cur { Some(k) } else { None })
                        .unwrap_or(0)
                }
            };
            let resolved = if resolved != 0 {
                resolved
            } else {
                let ns_obj = objc_alloc((&raw const OBJC_CLASS_NSOPENGLCONTEXT) as *mut c_void);
                if !ns_obj.is_null() {
                    darwin_gui::opengl::cgl_retain_context(cgl_cur as *mut c_void);
                    OPENGL_CONTEXTS.lock().insert(
                        ns_obj as usize,
                        OpenGLContextState {
                            cgl_ctx: cgl_cur,
                            pixel_format_obj: 0,
                            view_obj: 0,
                            objc_refcount: 1,
                        },
                    );
                    ACTIVE_NSGL_OBJECTS.fetch_add(1, Ordering::Relaxed);
                }
                ns_obj as usize
            };
            CURRENT_NSGL_CONTEXT.with(|c| c.set(resolved));
            resolved as *mut c_void
        }
        "setCurrentContext:" => {
            CURRENT_NS_GRAPHICS_CTX.with(|c| c.set(a1 as usize));
            core::ptr::null_mut()
        }
        "graphicsContextWithCGContext:flipped:" | "graphicsContextWithGraphicsPort:flipped:" => {
            let gctx = Box::into_raw(Box::new(NsGraphicsContextObj {
                isa: &raw const OBJC_CLASS_NSGRAPHICSCONTEXT,
                cg_ctx: a1,
                flipped: (a2 & 0xff) != 0,
            }));
            gctx as *mut c_void
        }
        "CGContext" | "graphicsPort" => {
            if !self_obj.is_null() {
                unsafe { (*(self_obj as *const NsGraphicsContextObj)).cg_ctx }
            } else {
                core::ptr::null_mut()
            }
        }
        "saveGraphicsState" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                darwin_gui::coregraphics::cg_context_save_gstate(ctx);
            }
            core::ptr::null_mut()
        }
        "restoreGraphicsState" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                darwin_gui::coregraphics::cg_context_restore_gstate(ctx);
            }
            core::ptr::null_mut()
        }
        "clearColor" => alloc_ns_color([0.0, 0.0, 0.0, 0.0]),
        "blackColor" => alloc_ns_color([0.0, 0.0, 0.0, 1.0]),
        "whiteColor" => alloc_ns_color([1.0, 1.0, 1.0, 1.0]),
        "darkGrayColor" => alloc_ns_color([0.33, 0.33, 0.33, 1.0]),
        "grayColor" => alloc_ns_color([0.5, 0.5, 0.5, 1.0]),
        "lightGrayColor" => alloc_ns_color([0.67, 0.67, 0.67, 1.0]),
        "redColor" => alloc_ns_color([1.0, 0.23, 0.19, 1.0]),
        "greenColor" => alloc_ns_color([0.2, 0.78, 0.35, 1.0]),
        "blueColor" | "systemBlueColor" => alloc_ns_color([0.04, 0.52, 1.0, 1.0]),
        "yellowColor" => alloc_ns_color([1.0, 0.84, 0.04, 1.0]),
        "orangeColor" => alloc_ns_color([1.0, 0.62, 0.04, 1.0]),
        "purpleColor" => alloc_ns_color([0.75, 0.35, 0.95, 1.0]),
        "controlBackgroundColor" | "windowBackgroundColor" => alloc_ns_color([0.16, 0.16, 0.17, 1.0]),
        "textBackgroundColor" => alloc_ns_color([0.12, 0.12, 0.13, 1.0]),
        "labelColor" | "controlTextColor" => alloc_ns_color([0.92, 0.92, 0.94, 1.0]),
        "secondaryLabelColor" => alloc_ns_color([0.65, 0.65, 0.68, 1.0]),
        "separatorColor" | "gridColor" => alloc_ns_color([0.30, 0.30, 0.32, 1.0]),
        "colorWithRed:green:blue:alpha:"
        | "colorWithCalibratedRed:green:blue:alpha:"
        | "colorWithSRGBRed:green:blue:alpha:"
        | "colorWithDeviceRed:green:blue:alpha:"
        | "colorWithDisplayP3Red:green:blue:alpha:" => {
            let r = if xmm0.is_finite() { xmm0.clamp(0.0, 1.0) } else { 0.0 };
            let g = if xmm1.is_finite() { xmm1.clamp(0.0, 1.0) } else { 0.0 };
            let b = if xmm2.is_finite() { xmm2.clamp(0.0, 1.0) } else { 0.0 };
            let a = if xmm3.is_finite() { xmm3.clamp(0.0, 1.0) } else { 1.0 };
            alloc_ns_color([r, g, b, a])
        }
        "colorWithWhite:alpha:"
        | "colorWithCalibratedWhite:alpha:"
        | "colorWithDeviceWhite:alpha:"
        | "colorWithGenericGamma22White:alpha:" => {
            let w = if xmm0.is_finite() { xmm0.clamp(0.0, 1.0) } else { 0.0 };
            let a = if xmm1.is_finite() { xmm1.clamp(0.0, 1.0) } else { 1.0 };
            alloc_ns_color([w, w, w, a])
        }
        "colorNamed:" | "colorNamed:bundle:" => {
            if let Some(name) = cf::read_cf_string(a1) {
                let colors = cached_car_colors();
                if let Some(&rgba) = colors.get(&name) {
                    return alloc_ns_color(rgba);
                }
                // Try common dark-mode suffix fallback
                if let Some(&rgba) = colors.get(&format!("{name}-dark")) {
                    return alloc_ns_color(rgba);
                }
            }
            alloc_ns_color([0.22, 0.22, 0.24, 1.0])
        }
        "drawAtPoint:withAttributes:" | "drawAtPoint:" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                let text = cf::read_cf_string(self_obj).unwrap_or_else(|| {
                    let s = msg_send0(self_obj, c"string");
                    cf::read_cf_string(s).unwrap_or_default()
                });
                if !text.is_empty() {
                    let x = if xmm0.is_finite() { xmm0 } else { 0.0 };
                    let y = if xmm1.is_finite() { xmm1 } else { 0.0 };
                    darwin_gui::coregraphics::cg_context_draw_text(
                        ctx,
                        x,
                        y + 12.0,
                        12.5,
                        [0.92, 0.92, 0.94, 1.0],
                        &text,
                    );
                }
            }
            core::ptr::null_mut()
        }
        "drawInRect:withAttributes:"
        | "drawInRect:"
        | "drawWithRect:options:attributes:"
        | "drawWithRect:options:attributes:context:"
        | "drawWithRect:options:"
        | "drawWithRect:options:context:" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                let text = cf::read_cf_string(self_obj).unwrap_or_else(|| {
                    let s = msg_send0(self_obj, c"string");
                    cf::read_cf_string(s).unwrap_or_default()
                });
                if !text.is_empty() {
                    let x = stack_rect.origin.x + 2.0;
                    let y = stack_rect.origin.y + (stack_rect.size.height * 0.5).max(12.0);
                    darwin_gui::coregraphics::cg_context_draw_text(
                        ctx,
                        x,
                        y,
                        12.5,
                        [0.92, 0.92, 0.94, 1.0],
                        &text,
                    );
                }
            }
            core::ptr::null_mut()
        }
        "colorWithAlphaComponent:" => {
            let mut rgba = read_ns_color_rgba(self_obj).unwrap_or([0.5, 0.5, 0.5, 1.0]);
            if xmm0.is_finite() {
                rgba[3] = xmm0.clamp(0.0, 1.0);
            }
            alloc_ns_color(rgba)
        }
        "colorUsingColorSpace:" => self_obj,
        "colorWithPatternImage:" => {
            alloc_ns_color([0.16, 0.16, 0.18, 1.0])
        }
        "setFill" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                if let Some([r, g, b, a]) = read_ns_color_rgba(self_obj) {
                    darwin_gui::coregraphics::cg_context_set_rgb_fill_color(ctx, r, g, b, a);
                }
            }
            core::ptr::null_mut()
        }
        "setStroke" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                if let Some([r, g, b, a]) = read_ns_color_rgba(self_obj) {
                    darwin_gui::coregraphics::cg_context_set_rgb_stroke_color(ctx, r, g, b, a);
                }
            }
            core::ptr::null_mut()
        }
        "drawSwatchInRect:" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                if let Some([r, g, b, a]) = read_ns_color_rgba(self_obj) {
                    darwin_gui::coregraphics::cg_context_save_gstate(ctx);
                    darwin_gui::coregraphics::cg_context_set_rgb_fill_color(ctx, r, g, b, a);
                    darwin_gui::coregraphics::cg_context_fill_rect(ctx, stack_rect);
                    darwin_gui::coregraphics::cg_context_restore_gstate(ctx);
                }
            }
            core::ptr::null_mut()
        }
        "initWithStartingColor:endingColor:" => {
            if !self_obj.is_null() {
                let c0 = read_ns_color_rgba(a1).unwrap_or([0.22, 0.22, 0.25, 1.0]);
                let c1 = read_ns_color_rgba(a2 as *const c_void).unwrap_or([0.15, 0.15, 0.18, 1.0]);
                NS_GRADIENTS.lock()
                    .insert(self_obj as usize, vec![(0.0, c0), (1.0, c1)]);
            }
            self_obj
        }
        "initWithColors:" | "initWithColors:atLocations:colorSpace:" => {
            if !self_obj.is_null() && !a1.is_null() {
                let count = cf::cf_array_get_count(a1).max(0) as usize;
                let mut stops = Vec::with_capacity(count);
                let has_locs = sname == "initWithColors:atLocations:colorSpace:" && a2 != 0;
                for i in 0..count.min(64) {
                    let col = cf::cf_array_get_value_at_index(a1, i as isize);
                    let rgba = read_ns_color_rgba(col).unwrap_or([0.2, 0.2, 0.22, 1.0]);
                    let loc = if has_locs {
                        unsafe { *(a2 as *const f64).add(i) }
                    } else if count <= 1 {
                        0.0
                    } else {
                        i as f64 / (count - 1) as f64
                    };
                    stops.push((loc.clamp(0.0, 1.0), rgba));
                }
                if !stops.is_empty() {
                    NS_GRADIENTS.lock()
                        .insert(self_obj as usize, stops);
                }
            }
            self_obj
        }
        "drawInRect:angle:" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                let stops = NS_GRADIENTS.lock().get(&(self_obj as usize)).cloned()
                    .unwrap_or_else(|| vec![(0.0, [0.22, 0.22, 0.25, 1.0]), (1.0, [0.15, 0.15, 0.18, 1.0])]);
                let mut comps = Vec::with_capacity(stops.len() * 4);
                let mut locs = Vec::with_capacity(stops.len());
                for (loc, rgba) in &stops {
                    locs.push(*loc);
                    comps.extend_from_slice(rgba);
                }
                let grad = darwin_gui::coregraphics::cg_gradient_create_with_color_components(
                    core::ptr::null(),
                    comps.as_ptr(),
                    locs.as_ptr(),
                    stops.len(),
                );
                if !grad.is_null() {
                    let angle_rad = if xmm0.is_finite() { xmm0.to_radians() } else { 0.0 };
                    let cx = stack_rect.origin.x + stack_rect.size.width * 0.5;
                    let cy = stack_rect.origin.y + stack_rect.size.height * 0.5;
                    let (sa, ca) = angle_rad.sin_cos();
                    let half_span = (stack_rect.size.width * 0.5 * ca.abs()
                        + stack_rect.size.height * 0.5 * sa.abs())
                        .max(0.5);
                    let start = darwin_gui::coregraphics::CGPoint {
                        x: cx - ca * half_span,
                        y: cy - sa * half_span,
                    };
                    let end = darwin_gui::coregraphics::CGPoint {
                        x: cx + ca * half_span,
                        y: cy + sa * half_span,
                    };
                    darwin_gui::coregraphics::cg_context_save_gstate(ctx);
                    darwin_gui::coregraphics::cg_context_clip_to_rect(ctx, stack_rect);
                    darwin_gui::coregraphics::cg_context_draw_linear_gradient(ctx, grad, start, end, 3);
                    darwin_gui::coregraphics::cg_context_restore_gstate(ctx);
                    darwin_gui::coregraphics::cg_gradient_release(grad);
                }
            }
            core::ptr::null_mut()
        }
        "CGColor" => {
            let [r, g, b, a] = read_ns_color_rgba(self_obj).unwrap_or([0.2, 0.2, 0.2, 1.0]);
            darwin_gui::coregraphics::cg_color_create_generic_rgb(r, g, b, a)
        }
        "fillRect:" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                darwin_gui::coregraphics::cg_context_fill_rect(ctx, stack_rect);
            }
            core::ptr::null_mut()
        }
        "strokeRect:" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                darwin_gui::coregraphics::cg_context_stroke_rect(ctx, stack_rect);
            }
            core::ptr::null_mut()
        }
        "bezierPathWithRect:" | "bezierPathWithRoundedRect:xRadius:yRadius:" => {
            let obj = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSBEZIERPATH) as *mut c_void);
            if !obj.is_null() {
                let (rx, ry) = if sname == "bezierPathWithRoundedRect:xRadius:yRadius:" {
                    (
                        if xmm0.is_finite() { xmm0.max(0.0) } else { 0.0 },
                        if xmm1.is_finite() { xmm1.max(0.0) } else { 0.0 },
                    )
                } else {
                    (0.0, 0.0)
                };
                BEZIER_PATH_RECTS.lock()
                    .insert(
                        obj as usize,
                        BezierPathInfo {
                            rect: stack_rect,
                            rx,
                            ry,
                            line_width: 1.0,
                        },
                    );
            }
            obj
        }
        "bezierPath" => {
            let obj = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSBEZIERPATH) as *mut c_void);
            if !obj.is_null() {
                BEZIER_PATHS.lock().insert(obj as usize, BezierPathState::default());
            }
            obj
        }
        "bezierPathWithOvalInRect:" => {
            let obj = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSBEZIERPATH) as *mut c_void);
            if !obj.is_null() {
                let mut st = BezierPathState::default();
                st.ops.push(BezierOp::Oval(stack_rect));
                BEZIER_PATHS.lock().insert(obj as usize, st);
            }
            obj
        }
        "elementCount" => {
            let n = BEZIER_PATHS
                .lock()
                .get(&(self_obj as usize))
                .map(|s| s.ops.len())
                .or_else(|| {
                    BEZIER_PATH_RECTS
                        .lock()
                        .get(&(self_obj as usize))
                        .map(|_| 5usize)
                })
                .unwrap_or(0);
            n as *mut c_void
        }
        "containsPoint:" => {
            let px = xmm0;
            let py = xmm1;
            if let Some(info) = BEZIER_PATH_RECTS.lock().get(&(self_obj as usize)).copied() {
                let inside = px >= info.rect.origin.x
                    && px <= info.rect.origin.x + info.rect.size.width
                    && py >= info.rect.origin.y
                    && py <= info.rect.origin.y + info.rect.size.height;
                return (if inside { 1usize } else { 0usize }) as *mut c_void;
            }
            if let Some(st) = BEZIER_PATHS.lock().get(&(self_obj as usize)).cloned() {
                let mut pts: Vec<(f64, f64)> = Vec::new();
                let mut cur = (0.0f64, 0.0f64);
                for op in st.ops {
                    match op {
                        BezierOp::MoveTo(x, y) => {
                            cur = (x, y);
                            pts.push(cur);
                        }
                        BezierOp::LineTo(x, y) => {
                            cur = (x, y);
                            pts.push(cur);
                        }
                        BezierOp::CurveTo(x1, y1, x2, y2, x3, y3) => {
                            let (x0, y0) = cur;
                            for i in 1..=16 {
                                let t = i as f64 / 16.0;
                                let mt = 1.0 - t;
                                let x = mt*mt*mt*x0 + 3.0*mt*mt*t*x1 + 3.0*mt*t*t*x2 + t*t*t*x3;
                                let y = mt*mt*mt*y0 + 3.0*mt*mt*t*y1 + 3.0*mt*t*t*y2 + t*t*t*y3;
                                pts.push((x, y));
                            }
                            cur = (x3, y3);
                        }
                        BezierOp::Oval(r) => {
                            let cx = r.origin.x + r.size.width * 0.5;
                            let cy = r.origin.y + r.size.height * 0.5;
                            let rx = (r.size.width * 0.5).abs();
                            let ry = (r.size.height * 0.5).abs();
                            if rx > 0.0 && ry > 0.0 {
                                let dx = (px - cx) / rx;
                                let dy = (py - cy) / ry;
                                if dx * dx + dy * dy <= 1.0 {
                                    return 1usize as *mut c_void;
                                }
                            }
                        }
                        BezierOp::ClosePath | BezierOp::Arc { .. } => {}
                    }
                }
                if pts.len() >= 3 {
                    let mut inside = false;
                    let n = pts.len();
                    for i in 0..n {
                        let (ax, ay) = pts[i];
                        let (bx, by) = pts[(i + 1) % n];
                        if ((ay > py) != (by > py))
                            && (px < (bx - ax) * (py - ay) / (by - ay) + ax)
                        {
                            inside = !inside;
                        }
                    }
                    return (if inside { 1usize } else { 0usize }) as *mut c_void;
                }
            }
            core::ptr::null_mut()
        }
        "closePath" => {
            BEZIER_PATHS
                .lock()
                .entry(self_obj as usize)
                .or_default()
                .ops
                .push(BezierOp::ClosePath);
            core::ptr::null_mut()
        }
        "addClip" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                if replay_bezier_path_to_cg(self_obj as usize, ctx).is_some() {
                    darwin_gui::coregraphics::cg_context_clip(ctx);
                } else if let Some(info) = BEZIER_PATH_RECTS.lock().get(&(self_obj as usize)).copied() {
                    darwin_gui::coregraphics::cg_context_clip_to_rect(ctx, info.rect);
                }
            }
            core::ptr::null_mut()
        }
        "lockFocus" => {
            ns_image_lock_focus(self_obj);
            core::ptr::null_mut()
        }
        "unlockFocus" => {
            ns_image_unlock_focus();
            core::ptr::null_mut()
        }
        "displayRectIgnoringOpacity:inContext:" => {
            fn display_view_in_ctx(view: usize, cg: *mut c_void, is_root: bool) {
                if view == 0 || !is_valid_ptr(view) {
                    return;
                }
                if VIEW_HIDDEN.lock().get(&view).copied().unwrap_or(false) {
                    return;
                }
                let frame = WINDOW_FRAMES
                    .lock()
                    .get(&view)
                    .copied()
                    .unwrap_or(darwin_gui::coregraphics::CGRect {
                        origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                        size: darwin_gui::coregraphics::CGSize { width: 0.0, height: 0.0 },
                    });
                darwin_gui::coregraphics::cg_context_save_gstate(cg);
                if !is_root {
                    darwin_gui::coregraphics::cg_context_translate_ctm(
                        cg,
                        frame.origin.x,
                        frame.origin.y,
                    );
                }
                let dr_sel = sel_register_name(c"drawRect:".as_ptr());
                let imp = resolve_macho_imp(view as *mut c_void, dr_sel);
                if imp != 0 {
                    let bounds = darwin_gui::coregraphics::CGRect {
                        origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                        size: frame.size,
                    };
                    let f: extern "C" fn(
                        *mut c_void,
                        *const c_char,
                        darwin_gui::coregraphics::CGRect,
                    ) = unsafe { core::mem::transmute(imp) };
                    f(view as *mut c_void, dr_sel, bounds);
                } else if frame.size.width > 1.0 && frame.size.height > 1.0 {
                    // Built-in AppKit control rendering when no custom drawRect: is overridden.
                    let cname = obj_class_label(view as *mut c_void);
                    let w = frame.size.width;
                    let h = frame.size.height;
                    if cname == "NSProgressIndicator" {
                        let val = CONTROL_NUMERIC_VALUES.lock().get(&view).copied().unwrap_or(0.0);
                        let (min_opt, max_opt) = CONTROL_MIN_MAX.lock().get(&view).copied().unwrap_or((None, None));
                        let min_v = min_opt.unwrap_or(0.0);
                        let max_v = max_opt.unwrap_or(100.0);
                        let frac = if max_v > min_v {
                            ((val - min_v) / (max_v - min_v)).clamp(0.0, 1.0)
                        } else {
                            0.0
                        };
                        let th = 6.0;
                        let ty = (h - th) * 0.5;
                        darwin_gui::coregraphics::cg_context_set_rgb_fill_color(cg, 0.16, 0.21, 0.29, 0.85);
                        darwin_gui::coregraphics::cg_context_fill_rect(
                            cg,
                            darwin_gui::coregraphics::CGRect {
                                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: ty },
                                size: darwin_gui::coregraphics::CGSize { width: w, height: th },
                            },
                        );
                        darwin_gui::coregraphics::cg_context_set_rgb_fill_color(cg, 0.04, 0.40, 0.80, 1.0);
                        darwin_gui::coregraphics::cg_context_fill_rect(
                            cg,
                            darwin_gui::coregraphics::CGRect {
                                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: ty },
                                size: darwin_gui::coregraphics::CGSize { width: w * frac, height: th },
                            },
                        );
                    } else if cname == "NSTextField" {
                        let text = NIB_VIEW_META
                            .lock()
                            .get(&view)
                            .map(|m| m.title.clone())
                            .unwrap_or_default();
                        if !text.is_empty() {
                            let cf_s = cf::create_cf_string_from_str(&text);
                            let font = darwin_gui::coretext::ct_font_create_with_name(
                                cf::create_cf_string_from_str("Helvetica-Bold"),
                                16.0,
                                core::ptr::null(),
                            );
                            if !cf_s.is_null() && !font.is_null() {
                                let k_font = cf::create_cf_string_from_str("NSFont");
                                let k_col = cf::create_cf_string_from_str("CTForegroundColor");
                                let col = darwin_gui::coregraphics::cg_color_create_generic_rgb(
                                    0.80, 0.80, 0.82, 1.0,
                                );
                                let keys = [k_font as *const c_void, k_col as *const c_void];
                                let vals = [font as *const c_void, col as *const c_void];
                                let dict = cf::cf_dictionary_create(
                                    core::ptr::null(),
                                    keys.as_ptr(),
                                    vals.as_ptr(),
                                    2,
                                    core::ptr::null(),
                                    core::ptr::null(),
                                );
                                let astr = cf::cf_attributed_string_create(core::ptr::null(), cf_s, dict);
                                let line = darwin_gui::coretext::ct_line_create_with_attributed_string(astr);
                                if !line.is_null() {
                                    darwin_gui::coregraphics::cg_context_set_text_position(cg, 2.0, 6.0);
                                    darwin_gui::coretext::ct_line_draw(line, cg);
                                }
                            }
                        }
                    }
                }
                let subs = VIEW_SUBVIEWS
                    .lock()
                    .get(&view)
                    .cloned()
                    .unwrap_or_default();
                for sub in subs {
                    display_view_in_ctx(sub, cg, false);
                }
                darwin_gui::coregraphics::cg_context_restore_gstate(cg);
            }
            let prev = CURRENT_NS_GRAPHICS_CTX.with(|c| {
                let p = c.get();
                if !a1.is_null() {
                    c.set(a1 as usize);
                }
                p
            });
            let cg = current_cg_context();
            if !cg.is_null() {
                display_view_in_ctx(self_obj as usize, cg, true);
            }
            CURRENT_NS_GRAPHICS_CTX.with(|c| c.set(prev));
            core::ptr::null_mut()
        }
        "TIFFRepresentation" => ns_image_tiff_representation(self_obj),
        "imageWithSystemSymbolName:accessibilityDescription:" => ns_image_system_symbol(a1),
        "setLineWidth:" => {
            if xmm0.is_finite() && xmm0 >= 0.0 {
                if let Some(info) = BEZIER_PATH_RECTS.lock().get_mut(&(self_obj as usize)) {
                    info.line_width = xmm0;
                }
                BEZIER_PATHS
                    .lock()
                    .entry(self_obj as usize)
                    .or_default()
                    .line_width = xmm0;
            }
            core::ptr::null_mut()
        }
        "fill" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                if replay_bezier_path_to_cg(self_obj as usize, ctx).is_some() {
                    darwin_gui::coregraphics::cg_context_fill_path(ctx);
                } else if let Some(info) = BEZIER_PATH_RECTS.lock().get(&(self_obj as usize)).copied()
                {
                    if info.rx > 0.0 || info.ry > 0.0 {
                        let p = darwin_gui::coregraphics::cg_path_create_with_rounded_rect(
                            info.rect,
                            info.rx,
                            info.ry,
                            core::ptr::null(),
                        );
                        if !p.is_null() {
                            darwin_gui::coregraphics::cg_context_begin_path(ctx);
                            darwin_gui::coregraphics::cg_context_add_path(ctx, p);
                            darwin_gui::coregraphics::cg_context_fill_path(ctx);
                            darwin_gui::coregraphics::cg_path_release(p);
                        }
                    } else {
                        darwin_gui::coregraphics::cg_context_fill_rect(ctx, info.rect);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "stroke" => {
            let ctx = current_cg_context();
            if !ctx.is_null() {
                if let Some(lw) = replay_bezier_path_to_cg(self_obj as usize, ctx) {
                    darwin_gui::coregraphics::cg_context_save_gstate(ctx);
                    darwin_gui::coregraphics::cg_context_set_line_width(ctx, lw);
                    darwin_gui::coregraphics::cg_context_stroke_path(ctx);
                    darwin_gui::coregraphics::cg_context_restore_gstate(ctx);
                } else if let Some(info) = BEZIER_PATH_RECTS.lock().get(&(self_obj as usize)).copied()
                {
                    darwin_gui::coregraphics::cg_context_save_gstate(ctx);
                    darwin_gui::coregraphics::cg_context_set_line_width(ctx, info.line_width);
                    if info.rx > 0.0 || info.ry > 0.0 {
                        let p = darwin_gui::coregraphics::cg_path_create_with_rounded_rect(
                            info.rect,
                            info.rx,
                            info.ry,
                            core::ptr::null(),
                        );
                        if !p.is_null() {
                            darwin_gui::coregraphics::cg_context_begin_path(ctx);
                            darwin_gui::coregraphics::cg_context_add_path(ctx, p);
                            darwin_gui::coregraphics::cg_context_stroke_path(ctx);
                            darwin_gui::coregraphics::cg_path_release(p);
                        }
                    } else {
                        darwin_gui::coregraphics::cg_context_stroke_rect(ctx, info.rect);
                    }
                    darwin_gui::coregraphics::cg_context_restore_gstate(ctx);
                }
            }
            core::ptr::null_mut()
        }
        "flushBuffer" => {
            let cgl_ctx = OPENGL_CONTEXTS.lock().get(&(self_obj as usize)).map(|st| st.cgl_ctx)
                .unwrap_or(0);
            if cgl_ctx != 0 {
                darwin_gui::opengl::cgl_flush_drawable(cgl_ctx as *mut c_void);
            }
            core::ptr::null_mut()
        }
        "getRectsBeingDrawn:count:" => {
            let rect_ptr = CURRENT_DRAW_RECT.with(|cell| cell.get());
            unsafe {
                if (*rect_ptr).size.width <= 0.0 || (*rect_ptr).size.height <= 0.0 {
                    let fallback = WINDOW_FRAMES
                        .lock()
                        .get(&(self_obj as usize))
                        .copied()
                        .or_else(|| {
                            VIEW_TO_WINDOW
                                .lock()
                                .get(&(self_obj as usize))
                                .copied()
                                .map(window_frame_or_default)
                        })
                        .unwrap_or(darwin_gui::coregraphics::CGRect {
                            origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                            size: darwin_gui::coregraphics::CGSize { width: 0.0, height: 0.0 },
                        });
                    *rect_ptr = darwin_gui::coregraphics::CGRect {
                        origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                        size: fallback.size,
                    };
                }
                if !a1.is_null() {
                    *(a1 as *mut *const darwin_gui::coregraphics::CGRect) = rect_ptr;
                }
                if a2 != 0 {
                    *(a2 as *mut isize) = 1;
                }
            }
            core::ptr::null_mut()
        }
        "needsToDrawRect:" => 1usize as *mut c_void,
        "setValues:forParameter:" => {
            let cgl_ctx = OPENGL_CONTEXTS.lock().get(&(self_obj as usize)).map(|st| st.cgl_ctx)
                .unwrap_or(0);
            if cgl_ctx != 0 {
                darwin_gui::opengl::cgl_set_parameter(
                    cgl_ctx as *mut c_void,
                    a2 as c_int,
                    a1 as *const c_int,
                );
            }
            core::ptr::null_mut()
        }
        "getValues:forParameter:" => {
            let cgl_ctx = OPENGL_CONTEXTS.lock().get(&(self_obj as usize)).map(|st| st.cgl_ctx)
                .unwrap_or(0);
            if cgl_ctx != 0 {
                darwin_gui::opengl::cgl_get_parameter(
                    cgl_ctx as *mut c_void,
                    a2 as c_int,
                    a1 as *mut c_int,
                );
            }
            core::ptr::null_mut()
        }
        "setSubviews:" => {
            let parent = self_obj as usize;
            if let Some(old) = VIEW_SUBVIEWS.lock().remove(&parent)
            {
                let mut sg = VIEW_TO_SUPER.lock();
                { let smap = &mut *sg;
                    for c in old {
                        if smap.get(&c).copied() == Some(parent) {
                            smap.remove(&c);
                        }
                    }
                }
            }
            if !a1.is_null() {
                let n = cf::cf_array_get_count(a1).clamp(0, 512);
                for i in 0..n {
                    let ch = cf::cf_array_get_value_at_index(a1, i) as usize;
                    if ch != 0 {
                        add_subview_impl(parent, ch, None);
                    }
                }
            }
            if let Some(win) = VIEW_TO_WINDOW.lock().get(&parent).copied()
            {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "addSubview:" | "addArrangedSubview:" => {
            add_subview_impl(self_obj as usize, a1 as usize, None);
            layout_stack_view(self_obj as usize);
            if let Some(win) = VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied()
            {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "insertArrangedSubview:atIndex:" => {
            add_subview_impl(self_obj as usize, a1 as usize, None);
            let idx = a2;
            if let Some(vec) = VIEW_SUBVIEWS.lock().get_mut(&(self_obj as usize))
            {
                if let Some(pos) = vec.iter().position(|&v| v == a1 as usize) {
                    let v = vec.remove(pos);
                    let target_pos = idx.min(vec.len());
                    vec.insert(target_pos, v);
                }
            }
            let is_split = NIB_VIEW_META.lock().get(&(self_obj as usize))
                .is_some_and(|m| m.class_name.contains("SplitView"));
            if is_split {
                let _ = msg_send0(self_obj, c"adjustSubviews");
            } else {
                layout_stack_view(self_obj as usize);
            }
            if let Some(win) = VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied()
            {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "removeArrangedSubview:" => {
            let win_opt = VIEW_TO_WINDOW.lock().get(&(a1 as usize)).copied()
                .or_else(|| {
                    VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied()
                });
            remove_from_superview_impl(a1 as usize);
            let is_split = NIB_VIEW_META.lock().get(&(self_obj as usize))
                .is_some_and(|m| m.class_name.contains("SplitView"));
            if is_split {
                let _ = msg_send0(self_obj, c"adjustSubviews");
            } else {
                layout_stack_view(self_obj as usize);
            }
            if let Some(win) = win_opt {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "addSubview:positioned:relativeTo:" => {
            add_subview_impl(self_obj as usize, a1 as usize, Some((a2 as isize, a3)));
            if let Some(win) = VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied()
            {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "removeFromSuperview" | "removeFromSuperviewWithoutNeedingDisplay" => {
            let win_opt = VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied();
            remove_from_superview_impl(self_obj as usize);
            if let Some(win) = win_opt {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "replaceSubview:with:" => {
            let old_v = a1 as usize;
            let new_v = a2;
            if old_v != 0 {
                remove_from_superview_impl(old_v);
            }
            if new_v != 0 {
                add_subview_impl(self_obj as usize, new_v, None);
            }
            if let Some(win) = VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied()
            {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "superview" => {
            let direct = VIEW_TO_SUPER
                .lock()
                .get(&(self_obj as usize))
                .copied()
                .unwrap_or(0);
            if direct != 0 {
                direct as *mut c_void
            } else {
                window_frame_view_for_content_view(self_obj as usize).unwrap_or(0) as *mut c_void
            }
        }
        "enclosingScrollView" => {
            let guard = VIEW_TO_SUPER.lock();
            let mut cur = self_obj as usize;
            for _ in 0..16 {
                let Some(parent) = guard.get(&cur).copied() else {
                    break;
                };
                if parent == 0 {
                    break;
                }
                let cls = obj_class_label(parent as *mut c_void);
                if cls.contains("ScrollView") {
                    return parent as *mut c_void;
                }
                cur = parent;
            }
            core::ptr::null_mut()
        }
        "tile" => {
            let sv = self_obj as usize;
            let sv_sz = WINDOW_FRAMES.lock().get(&sv).copied()
                .map(|r| r.size);
            if let Some(sz) = sv_sz {
                if sz.width > 0.0 && sz.height > 0.0 {
                    let children: Vec<usize> = VIEW_SUBVIEWS.lock().get(&sv).cloned()
                        .unwrap_or_default();
                    for ch in children {
                        let cls = obj_class_label(ch as *mut c_void);
                        if cls.contains("ClipView") {
                            let old_sz = WINDOW_FRAMES.lock().get(&ch).copied()
                                .map(|r| r.size)
                                .unwrap_or_default();
                            WINDOW_FRAMES.lock()
                                .insert(
                                    ch,
                                    darwin_gui::coregraphics::CGRect {
                                        origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                                        size: sz,
                                    },
                                );
                            propagate_view_resize(ch, old_sz, sz);
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "hasVerticalScroller" => {
            let v = SCROLL_VIEW_FLAGS.lock().get(&(self_obj as usize)).map(|f| f.0)
                .unwrap_or(true);
            (if v { 1usize } else { 0usize }) as *mut c_void
        }
        "hasHorizontalScroller" => {
            let v = SCROLL_VIEW_FLAGS.lock().get(&(self_obj as usize)).map(|f| f.1)
                .unwrap_or(false);
            (if v { 1usize } else { 0usize }) as *mut c_void
        }
        "setHasVerticalScroller:" => {
            let b = (a1 as usize & 0xff) != 0;
            let mut g = SCROLL_VIEW_FLAGS.lock();
            let e = g.entry(self_obj as usize).or_insert((true, false));
            e.0 = b;
            core::ptr::null_mut()
        }
        "setHasHorizontalScroller:" => {
            let b = (a1 as usize & 0xff) != 0;
            let mut g = SCROLL_VIEW_FLAGS.lock();
            let e = g.entry(self_obj as usize).or_insert((true, false));
            e.1 = b;
            core::ptr::null_mut()
        }
        "verticalScroller" | "horizontalScroller" => {
            let is_vert = sname == "verticalScroller";
            let mut g = SCROLL_VIEW_SCROLLERS.lock();
            let e = g.entry(self_obj as usize).or_insert((0, 0));
            let slot = if is_vert { &mut e.0 } else { &mut e.1 };
            if *slot == 0 {
                let sc = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSSCROLLER) as *mut c_void);
                *slot = sc as usize;
            }
            *slot as *mut c_void
        }
        "documentView" => {
            let sv = self_obj as usize;
            if let Some(doc) = SCROLL_DOCUMENT_VIEWS.lock().get(&sv).copied().filter(|&p| p != 0) {
                return doc as *mut c_void;
            }
            // Fallback: check clip view or first subview of NSScrollView.
            let clip = SCROLL_CLIP_VIEWS.lock().get(&sv).copied().unwrap_or(0);
            if clip != 0 {
                if let Some(doc) = SCROLL_DOCUMENT_VIEWS.lock().get(&clip).copied().filter(|&p| p != 0) {
                    return doc as *mut c_void;
                }
                if let Some(first) = VIEW_SUBVIEWS.lock().get(&clip).and_then(|v| v.first().copied()) {
                    return first as *mut c_void;
                }
            }
            VIEW_SUBVIEWS
                .lock()
                .get(&sv)
                .and_then(|v| v.first().copied())
                .unwrap_or(0) as *mut c_void
        }
        "setDocumentView:" => {
            let sv = self_obj as usize;
            let doc = a1 as usize;
            let clip = ensure_scroll_clip_view(sv);
            let old_doc = SCROLL_DOCUMENT_VIEWS.lock().get(&sv).copied().unwrap_or(0);
            if old_doc != 0 && old_doc != doc && clip != 0 {
                VIEW_SUBVIEWS.lock().entry(clip).and_modify(|v| v.retain(|&x| x != old_doc));
                VIEW_TO_SUPER.lock().remove(&old_doc);
            }
            if doc != 0 {
                SCROLL_DOCUMENT_VIEWS.lock().insert(sv, doc);
                if clip != 0 {
                    SCROLL_DOCUMENT_VIEWS.lock().insert(clip, doc);
                    add_subview_impl(clip, doc, None);
                } else {
                    add_subview_impl(sv, doc, None);
                }
            } else {
                SCROLL_DOCUMENT_VIEWS.lock().remove(&sv);
                if clip != 0 {
                    SCROLL_DOCUMENT_VIEWS.lock().remove(&clip);
                }
            }
            if let Some(win) = VIEW_TO_WINDOW.lock().get(&sv).copied() {
                mark_window_dirty(win);
            }
            core::ptr::null_mut()
        }
        "autohidesScrollers" => {
            let v = SCROLL_AUTOHIDES_SCROLLERS
                .lock()
                .get(&(self_obj as usize))
                .copied()
                .unwrap_or(true);
            (if v { 1usize } else { 0usize }) as *mut c_void
        }
        "setAutohidesScrollers:" => {
            SCROLL_AUTOHIDES_SCROLLERS
                .lock()
                .insert(self_obj as usize, (a1 as usize & 0xff) != 0);
            core::ptr::null_mut()
        }
        "viewWithTag:" => {
            let want = a1 as isize;
            let root = self_obj as usize;
            let mut stack = vec![root];
            let mut seen = HashSet::new();
            while let Some(v) = stack.pop() {
                if v == 0 || !seen.insert(v) {
                    continue;
                }
                let tag = VIEW_TAGS
                    .lock()
                    .get(&v)
                    .copied()
                    .unwrap_or_else(|| menubar::item_tag(v));
                if tag == want {
                    return v as *mut c_void;
                }
                if let Some(kids) = VIEW_SUBVIEWS.lock().get(&v).cloned() {
                    for k in kids.into_iter().rev() {
                        stack.push(k);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "layout" | "layoutSubtreeIfNeeded" => {
            let v = self_obj as usize;
            if is_valid_ptr(v) {
                let sz = WINDOW_FRAMES.lock().get(&v).copied()
                    .map(|r| r.size);
                if let Some(sz) = sz {
                    if sz.width > 0.0 && sz.height > 0.0 {
                        propagate_view_resize(v, sz, sz);
                    }
                }
                if sname == "layoutSubtreeIfNeeded" {
                    let kids: Vec<usize> = VIEW_SUBVIEWS.lock().get(&v).cloned()
                        .unwrap_or_default();
                    let lay_sel = sel_register_name(c"layout".as_ptr());
                    for k in kids {
                        if is_valid_ptr(k) {
                            let imp = resolve_macho_imp(k as *mut c_void, lay_sel);
                            if imp != 0 {
                                let f: extern "C" fn(*mut c_void, *const c_char) =
                                    unsafe { core::mem::transmute(imp) };
                                f(k as *mut c_void, lay_sel);
                            }
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "updateConstraints" | "updateConstraintsForSubtreeIfNeeded" => {
            if sname == "updateConstraintsForSubtreeIfNeeded" && is_valid_ptr(self_obj as usize) {
                let kids: Vec<usize> = VIEW_SUBVIEWS.lock().get(&(self_obj as usize)).cloned()
                    .unwrap_or_default();
                let uc_sel = sel_register_name(c"updateConstraints".as_ptr());
                for k in kids {
                    if is_valid_ptr(k) {
                        let imp = resolve_macho_imp(k as *mut c_void, uc_sel);
                        if imp != 0 {
                            let f: extern "C" fn(*mut c_void, *const c_char) =
                                unsafe { core::mem::transmute(imp) };
                            f(k as *mut c_void, uc_sel);
                        }
                    }
                }
            }
            core::ptr::null_mut()
        }
        "wantsUpdateLayer" => core::ptr::null_mut(),
        "updateLayer" => core::ptr::null_mut(),
        "viewWillDraw"
        | "addTrackingArea:"
        | "setPostsFrameChangedNotifications:"
        | "setLayerContentsRedrawPolicy:"
        | "setAppearance:"
        | "setContentsFormat:"
        | "setDrawsAsynchronously:"
        | "setAccessibilityParent:" => core::ptr::null_mut(),
        "setAlphaValue:" => {
            WINDOW_ALPHA.lock().insert(self_obj as usize, xmm0);
            if let Some(wid) = win_id_for_window(self_obj as usize) {
                if xmm0 <= 0.001 {
                    darwin_gui::x11_backend::hide_window(wid);
                } else if WINDOW_VISIBLE
                    .lock()
                    .get(&(self_obj as usize))
                    .copied()
                    .unwrap_or(false)
                {
                    darwin_gui::x11_backend::show_window(wid);
                }
            }
            core::ptr::null_mut()
        }
        "trackingAreas" => {
            cf::cf_array_create(core::ptr::null(), core::ptr::null(), 0, core::ptr::null())
        }
        "inputContext" | "accessibilityParent" => core::ptr::null_mut(),
        "initWithRect:options:owner:userInfo:" => self_obj,
        "sRGBColorSpace" => objc_alloc((&raw const OBJC_CLASS_NSCOLORSPACE) as *mut c_void),
        "appearanceNamed:" => objc_alloc((&raw const OBJC_CLASS_NSAPPEARANCE) as *mut c_void),
        "subviews" | "arrangedSubviews" => {
            let mut subs: Vec<*const c_void> = VIEW_SUBVIEWS.lock().get(&(self_obj as usize))
                .map(|v| v.iter().map(|&p| p as *const c_void).collect())
                .unwrap_or_default();
            if sname == "subviews" {
                let frame_win = FRAME_VIEW_TO_WINDOW.lock().get(&(self_obj as usize)).copied();
                if let Some(win) = frame_win {
                    if let Some(cv) = WINDOW_VIEWS.lock().get(&win).copied() {
                        let cv_ptr = cv as *const c_void;
                        if cv != 0 && !subs.contains(&cv_ptr) {
                            subs.push(cv_ptr);
                        }
                    }
                }
            }
            cf::cf_array_create(
                core::ptr::null(),
                subs.as_ptr(),
                subs.len() as isize,
                core::ptr::null(),
            )
        }
        "setWantsBestResolutionOpenGLSurface:" => {
            if !is_objc_class(self_obj) {
                VIEW_BEST_RES_GL.lock()
                    .insert(self_obj as usize, (a1 as usize & 0xff) != 0);
            }
            core::ptr::null_mut()
        }
        "wantsBestResolutionOpenGLSurface" => {
            let wants = VIEW_BEST_RES_GL.lock().get(&(self_obj as usize)).copied()
                .unwrap_or(false);
            (if wants { 1usize } else { 0usize }) as *mut c_void
        }
        "retain" => objc_retain(self_obj),
        "release" => {
            objc_release(self_obj);
            core::ptr::null_mut()
        }
        "dealloc" => {
            if !dealloc_nsgl_object(self_obj) && !is_objc_class(self_obj) {
                cleanup_deallocated_objc_object(self_obj as usize);
            }
            core::ptr::null_mut()
        }
        "copy" => {
            if self_obj.is_null() {
                return core::ptr::null_mut();
            }
            if is_objc_block(self_obj) {
                return crate::dispatch::block_copy(self_obj);
            }
            if is_ns_menu(self_obj) {
                let dst = objc_alloc((&raw const OBJC_CLASS_NSMENU) as *mut c_void);
                if !dst.is_null() {
                    menubar::clone_menu_into(self_obj as usize, dst as usize, || {
                        objc_alloc((&raw const OBJC_CLASS_NSMENUITEM) as *mut c_void) as usize
                    });
                    return dst;
                }
            }
            let set_clone = MUTABLE_SETS.lock().get(&(self_obj as usize)).cloned();
            if let Some(items) = set_clone {
                let dst = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
                if !dst.is_null() {
                    MUTABLE_SETS.lock()
                        .insert(dst as usize, items);
                }
                return dst;
            }
            let tid = cf::cf_get_type_id(self_obj);
            if tid == cf::cf_array_get_type_id() {
                return cf::cf_array_create_mutable_copy(core::ptr::null(), 0, self_obj);
            }
            if tid == cf::cf_dictionary_get_type_id() {
                let n = cf::cf_dictionary_get_count(self_obj).max(0) as usize;
                let mut keys = vec![core::ptr::null::<c_void>(); n];
                let mut vals = vec![core::ptr::null::<c_void>(); n];
                if n > 0 {
                    cf::cf_dictionary_get_keys_and_values(
                        self_obj,
                        keys.as_mut_ptr(),
                        vals.as_mut_ptr(),
                    );
                }
                return cf::cf_dictionary_create(
                    core::ptr::null(),
                    keys.as_ptr(),
                    vals.as_ptr(),
                    n as isize,
                    core::ptr::null(),
                    core::ptr::null(),
                );
            }
            self_obj
        }
        "self" | "autorelease" => self_obj,
        _ => {
            *handled = false;
            core::ptr::null_mut()
        }
    }
}

pub(super) const SELECTORS: &[&str] = &[
    "initWithAttributes:",
    "initWithCGLPixelFormatObj:",
    "CGLPixelFormatObj",
    "getValues:forAttribute:forVirtualScreen:",
    "numberOfVirtualScreens",
    "initWithFormat:shareContext:",
    "initWithCGLContextObj:",
    "CGLContextObj",
    "pixelFormat",
    "setView:",
    "view",
    "clearDrawable",
    "makeCurrentContext",
    "clearCurrentContext",
    "currentContext",
    "setCurrentContext:",
    "graphicsContextWithCGContext:flipped:",
    "graphicsContextWithGraphicsPort:flipped:",
    "CGContext",
    "graphicsPort",
    "saveGraphicsState",
    "restoreGraphicsState",
    "clearColor",
    "blackColor",
    "whiteColor",
    "darkGrayColor",
    "grayColor",
    "lightGrayColor",
    "redColor",
    "greenColor",
    "blueColor",
    "systemBlueColor",
    "yellowColor",
    "orangeColor",
    "purpleColor",
    "controlBackgroundColor",
    "windowBackgroundColor",
    "textBackgroundColor",
    "labelColor",
    "controlTextColor",
    "secondaryLabelColor",
    "separatorColor",
    "gridColor",
    "colorWithRed:green:blue:alpha:",
    "colorWithCalibratedRed:green:blue:alpha:",
    "colorWithSRGBRed:green:blue:alpha:",
    "colorWithDeviceRed:green:blue:alpha:",
    "colorWithDisplayP3Red:green:blue:alpha:",
    "colorWithWhite:alpha:",
    "colorWithCalibratedWhite:alpha:",
    "colorWithDeviceWhite:alpha:",
    "colorWithGenericGamma22White:alpha:",
    "colorNamed:",
    "colorNamed:bundle:",
    "drawAtPoint:withAttributes:",
    "drawAtPoint:",
    "drawInRect:withAttributes:",
    "drawInRect:",
    "drawWithRect:options:attributes:",
    "drawWithRect:options:attributes:context:",
    "drawWithRect:options:",
    "drawWithRect:options:context:",
    "colorWithAlphaComponent:",
    "colorUsingColorSpace:",
    "colorWithPatternImage:",
    "setFill",
    "setStroke",
    "drawSwatchInRect:",
    "initWithStartingColor:endingColor:",
    "initWithColors:",
    "initWithColors:atLocations:colorSpace:",
    "drawInRect:angle:",
    "CGColor",
    "fillRect:",
    "strokeRect:",
    "bezierPath",
    "bezierPathWithOvalInRect:",
    "elementCount",
    "containsPoint:",
    "closePath",
    "addClip",
    "lockFocus",
    "unlockFocus",
    "displayRectIgnoringOpacity:inContext:",
    "TIFFRepresentation",
    "imageWithSystemSymbolName:accessibilityDescription:",
    "bezierPathWithRect:",
    "bezierPathWithRoundedRect:xRadius:yRadius:",
    "setLineWidth:",
    "fill",
    "stroke",
    "flushBuffer",
    "getRectsBeingDrawn:count:",
    "needsToDrawRect:",
    "setValues:forParameter:",
    "getValues:forParameter:",
    "setSubviews:",
    "addSubview:",
    "addArrangedSubview:",
    "insertArrangedSubview:atIndex:",
    "removeArrangedSubview:",
    "addSubview:positioned:relativeTo:",
    "removeFromSuperview",
    "removeFromSuperviewWithoutNeedingDisplay",
    "replaceSubview:with:",
    "superview",
    "enclosingScrollView",
    "tile",
    "hasVerticalScroller",
    "hasHorizontalScroller",
    "setHasVerticalScroller:",
    "setHasHorizontalScroller:",
    "verticalScroller",
    "horizontalScroller",
    "documentView",
    "setDocumentView:",
    "autohidesScrollers",
    "setAutohidesScrollers:",
    "viewWithTag:",
    "layout",
    "layoutSubtreeIfNeeded",
    "updateConstraints",
    "updateConstraintsForSubtreeIfNeeded",
    "wantsUpdateLayer",
    "updateLayer",
    "viewWillDraw",
    "trackingAreas",
    "addTrackingArea:",
    "setPostsFrameChangedNotifications:",
    "setLayerContentsRedrawPolicy:",
    "setAppearance:",
    "setContentsFormat:",
    "setDrawsAsynchronously:",
    "setAlphaValue:",
    "accessibilityParent",
    "setAccessibilityParent:",
    "inputContext",
    "initWithRect:options:owner:userInfo:",
    "sRGBColorSpace",
    "appearanceNamed:",
    "subviews",
    "arrangedSubviews",
    "setWantsBestResolutionOpenGLSurface:",
    "wantsBestResolutionOpenGLSurface",
    "currentVirtualScreen",
    "initWithFrame:pixelFormat:",
    "openGLContext",
    "setOpenGLContext:",
    "clearGLContext",
    "retain",
    "release",
    "dealloc",
    "copy",
    "self",
    "autorelease",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn get_rects_being_drawn_and_needs_to_draw_rect() {
        let sel_get = sel_register_name(c"getRectsBeingDrawn:count:".as_ptr());
        let sel_needs = sel_register_name(c"needsToDrawRect:".as_ptr());
        let mut handled = true;

        let active = darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
            size: darwin_gui::coregraphics::CGSize { width: 735.0, height: 245.0 },
        };
        let prev = CURRENT_DRAW_RECT.with(|cell| unsafe {
            let p = *cell.get();
            *cell.get() = active;
            p
        });

        let mut list: *const darwin_gui::coregraphics::CGRect = core::ptr::null();
        let mut count: isize = 0;
        let args = MsgArgs {
            self_obj: 0x1000 as *mut c_void,
            sel: sel_get,
            sname: "getRectsBeingDrawn:count:",
            a1: (&raw mut list) as *mut c_void,
            a2: (&raw mut count) as usize,
            a3: 0,
            a4: 0,
            xmm0: 0.0,
            xmm1: 0.0,
            xmm2: 0.0,
            xmm3: 0.0,
            stack_rect: darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                size: darwin_gui::coregraphics::CGSize { width: 0.0, height: 0.0 },
            },
        };
        dispatch(&args, &mut handled);
        assert!(handled);
        assert_eq!(count, 1);
        assert!(!list.is_null());
        unsafe {
            assert_eq!((*list).origin.x, 0.0);
            assert_eq!((*list).origin.y, 0.0);
            assert_eq!((*list).size.width, 735.0);
            assert_eq!((*list).size.height, 245.0);
        }

        CURRENT_DRAW_RECT.with(|cell| unsafe {
            *cell.get() = prev;
        });

        let mut handled2 = true;
        let args2 = MsgArgs {
            sel: sel_needs,
            sname: "needsToDrawRect:",
            a1: core::ptr::null_mut(),
            a2: 0,
            ..args
        };
        let ret = dispatch(&args2, &mut handled2);
        assert!(handled2);
        assert_eq!(ret as usize, 1);
    }
}
