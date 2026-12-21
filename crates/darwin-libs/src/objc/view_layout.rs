use super::*;

pub(super) fn view_is_flipped(view: *mut c_void) -> bool {
    if view.is_null() || is_objc_class(view) {
        return false;
    }
    let sel = sel_register_name(c"isFlipped".as_ptr());
    let imp = resolve_macho_imp(view, sel);
    if imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char) -> u8 =
            unsafe { core::mem::transmute(imp) };
        f(view, sel) != 0
    } else {
        false
    }
}

pub(super) fn height_for_view(view: *mut c_void) -> Option<f64> {
    let win = VIEW_TO_WINDOW.lock().get(&(view as usize)).copied();
    let frames = WINDOW_FRAMES.lock();
    { let map = &*frames;
        // Prefer owning window height first so stale initWithFrame fallbacks never shift Y coords
        if let Some(w) = win {
            if let Some(r) = map.get(&w) {
                return Some(r.size.height);
            }
        }
        if let Some(r) = map.get(&(view as usize)) {
            return Some(r.size.height);
        }
    }
    None
}

pub(super) fn view_owning_window(view: usize) -> Option<usize> {
    if view == 0 {
        return None;
    }
    if let Some(w) = VIEW_TO_WINDOW.lock().get(&view).copied()
    {
        return Some(w);
    }
    let chain: Vec<usize> = {
        let guard = VIEW_TO_SUPER.lock();
        let mut list = Vec::new();
        let mut seen = HashSet::new();
        let mut cur = view;
        for _ in 0..64 {
            if !seen.insert(cur) {
                break;
            }
            list.push(cur);
            if let Some(sup) = guard.get(&cur).copied() {
                if sup == 0 {
                    break;
                }
                cur = sup;
            } else {
                break;
            }
        }
        list
    };
    {
        let vw = VIEW_TO_WINDOW.lock();
        { let map = &*vw;
            for &v in &chain {
                if let Some(&w) = map.get(&v) {
                    return Some(w);
                }
            }
        }
    }
    let root = *chain.last()?;
    WINDOW_VIEWS.lock().iter().find_map(|(&w, &cv)| if cv == root { Some(w) } else { None })
}

pub(super) fn collect_view_subtree(root: usize) -> Vec<usize> {
    if root == 0 {
        return Vec::new();
    }
    let guard = VIEW_SUBVIEWS.lock();
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    let mut stack = vec![root];
    while let Some(v) = stack.pop() {
        if !seen.insert(v) {
            continue;
        }
        out.push(v);
        if let Some(children) = guard.get(&v) {
            for &c in children.iter().rev() {
                if !seen.contains(&c) {
                    stack.push(c);
                }
            }
        }
    }
    out
}

pub(super) fn is_view_or_ancestor_hidden(view: usize) -> bool {
    if view == 0 {
        return false;
    }
    let chain: Vec<usize> = {
        let guard = VIEW_TO_SUPER.lock();
        let mut list = Vec::new();
        let mut seen = HashSet::new();
        let mut cur = view;
        for _ in 0..64 {
            if !seen.insert(cur) {
                break;
            }
            list.push(cur);
            if let Some(sup) = guard.get(&cur).copied() {
                if sup == 0 {
                    break;
                }
                cur = sup;
            } else {
                break;
            }
        }
        list
    };
    let hidden = VIEW_HIDDEN.lock();
    { let map = &*hidden;
        for v in chain {
            if map.get(&v).copied() == Some(true) {
                return true;
            }
        }
    }
    false
}

pub(super) fn view_has_superview(view: usize) -> bool {
    VIEW_TO_SUPER.lock().get(&view).copied()
        .is_some_and(|s| s != 0)
}

/// Returns the synthetic `NSThemeFrame`-equivalent root frame view for a window's `contentView`.
/// Kept outside `VIEW_TO_SUPER`/`VIEW_SUBVIEWS` so internal layout/paint walks remain rooted at `contentView`.
pub(super) fn window_frame_view_for_content_view(view: usize) -> Option<usize> {
    if view == 0 {
        return None;
    }
    let win = VIEW_TO_WINDOW.lock().get(&view).copied()?;
    if WINDOW_VIEWS.lock().get(&win).copied() != Some(view) {
        return None;
    }
    if let Some(fv) = WINDOW_FRAME_VIEWS.lock().get(&win).copied() {
        return Some(fv);
    }
    let fv = objc_alloc((&raw const OBJC_CLASS_NSVIEW) as *mut c_void) as usize;
    if fv == 0 {
        return None;
    }
    WINDOW_FRAME_VIEWS.lock().insert(win, fv);
    FRAME_VIEW_TO_WINDOW.lock().insert(fv, win);
    VIEW_TO_WINDOW.lock().insert(fv, win);
    Some(fv)
}

pub(super) fn view_content_top_down_rect(view: usize) -> Option<(usize, f64, f64, f64, f64)> {
    let owning_win = view_owning_window(view)?;
    let content_view = view_for_window(owning_win);
    let chain: Vec<usize> = {
        let guard = VIEW_TO_SUPER.lock();
        let mut list = Vec::new();
        let mut seen = HashSet::new();
        let mut cur = view;
        for _ in 0..64 {
            if !seen.insert(cur) {
                break;
            }
            list.push(cur);
            if Some(cur) == content_view {
                break;
            }
            if let Some(sup) = guard.get(&cur).copied() {
                if sup == 0 {
                    break;
                }
                cur = sup;
            } else {
                break;
            }
        }
        list
    };

    let frames: HashMap<usize, darwin_gui::coregraphics::CGRect> = {
        let guard = WINDOW_FRAMES.lock();
        let mut snap = HashMap::new();
        { let map = &*guard;
            for &v in &chain {
                if let Some(&r) = map.get(&v) {
                    snap.insert(v, r);
                }
            }
            if let Some(cv) = content_view {
                if let Some(&r) = map.get(&cv) {
                    snap.insert(cv, r);
                }
            }
            if let Some(&r) = map.get(&owning_win) {
                snap.insert(owning_win, r);
            }
        }
        snap
    };

    if chain.len() == 1 {
        let r = if Some(view) == content_view {
            frames
                .get(&view)
                .copied()
                .or_else(|| frames.get(&owning_win).copied())
                .unwrap_or_else(|| window_frame_or_default(owning_win))
        } else {
            frames
                .get(&view)
                .copied()
                .or_else(|| frames.get(&owning_win).copied())
                .unwrap_or_else(|| window_frame_or_default(owning_win))
        };
        return Some((owning_win, 0.0, 0.0, r.size.width, r.size.height));
    }

    let vf = frames.get(&view).copied().unwrap_or_default();
    let mut x = 0.0f64;
    let mut y = 0.0f64;
    for i in 0..(chain.len() - 1) {
        let child = chain[i];
        let sup = chain[i + 1];
        let cf = frames.get(&child).copied().unwrap_or_default();
        let sf = frames
            .get(&sup)
            .copied()
            .or_else(|| {
                if Some(sup) == content_view {
                    frames.get(&owning_win).copied()
                } else {
                    None
                }
            })
            .unwrap_or_else(|| window_frame_or_default(owning_win));
        let flipped = view_is_flipped(sup as *mut c_void);
        x += cf.origin.x;
        y += if flipped {
            cf.origin.y
        } else {
            sf.size.height - (cf.origin.y + cf.size.height)
        };
    }
    Some((owning_win, x, y, vf.size.width, vf.size.height))
}

pub(super) fn view_window_and_x11_rect(view: usize) -> Option<(u64, i32, i32, u32, u32)> {
    let (owning_win, x, y, w, h) = view_content_top_down_rect(view)?;
    let win_id = win_id_for_window(owning_win)?;
    Some((
        win_id,
        x.round() as i32,
        y.round() as i32,
        w.max(1.0).round() as u32,
        h.max(1.0).round() as u32,
    ))
}

pub(super) fn gl_contexts_for_view(view: usize) -> Vec<usize> {
    let nsgl_ctxs: Vec<usize> = VIEW_GL_CONTEXTS.lock().get(&view).cloned()
        .unwrap_or_default();
    if nsgl_ctxs.is_empty() {
        return Vec::new();
    }
    let guard = OPENGL_CONTEXTS.lock();
    let map = &*guard;
    nsgl_ctxs
        .into_iter()
        .filter_map(|ns| map.get(&ns).map(|st| st.cgl_ctx))
        .filter(|&c| c != 0)
        .collect()
}

pub(super) fn sync_view_subtree_gl_rects(root_view: usize) {
    let views = collect_view_subtree(root_view);
    for v in views {
        let cgl_ctxs = gl_contexts_for_view(v);
        if cgl_ctxs.is_empty() {
            continue;
        }
        if let Some((_win_id, x, y, w, h)) = view_window_and_x11_rect(v) {
            for cgl_ctx in cgl_ctxs {
                darwin_gui::opengl::cgl_update_view_rect(cgl_ctx as *mut c_void, x, y, w, h);
            }
        }
    }
}

pub(super) fn sync_subtree_gl_hidden(root_view: usize) {
    let views = collect_view_subtree(root_view);
    for v in views {
        let cgl_ctxs = gl_contexts_for_view(v);
        if cgl_ctxs.is_empty() {
            continue;
        }
        let hidden = is_view_or_ancestor_hidden(v);
        for cgl_ctx in cgl_ctxs {
            darwin_gui::opengl::cgl_set_view_hidden(cgl_ctx as *mut c_void, hidden);
        }
    }
}

pub(super) fn attach_subtree_to_window(root_view: usize, nswin: usize) {
    let views = collect_view_subtree(root_view);
    if views.is_empty() {
        return;
    }
    {
        let mut guard = VIEW_TO_WINDOW.lock();
        let map = &mut *guard;
        for &v in &views {
            map.insert(v, nswin);
        }
    }
    let did_move_sel = sel_register_name(c"viewDidMoveToWindow".as_ptr());
    for &v in &views {
        let imp = resolve_macho_imp(v as *mut c_void, did_move_sel);
        if imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char) =
                unsafe { core::mem::transmute(imp) };
            f(v as *mut c_void, did_move_sel);
        }
    }
    for &v in &views {
        webkit::on_webview_attached_to_window(v, nswin);
        let cgl_ctxs = gl_contexts_for_view(v);
        if cgl_ctxs.is_empty() {
            continue;
        }
        if let Some((win_id, x, y, w, h)) = view_window_and_x11_rect(v) {
            let hidden = is_view_or_ancestor_hidden(v);
            for cgl_ctx in cgl_ctxs {
                darwin_gui::opengl::cgl_set_view_window(cgl_ctx as *mut c_void, win_id, x, y, w, h);
                darwin_gui::opengl::cgl_set_view_hidden(cgl_ctx as *mut c_void, hidden);
            }
        }
    }
}

pub(super) fn detach_subtree_from_window(root_view: usize) {
    let views = collect_view_subtree(root_view);
    if views.is_empty() {
        return;
    }
    let had_win = {
        let mut guard = VIEW_TO_WINDOW.lock();
        let mut any = false;
        { let map = &mut *guard;
            for &v in &views {
                if map.remove(&v).is_some() {
                    any = true;
                }
            }
        }
        any
    };
    for &v in &views {
        clear_mouse_down_view_if(v);
        webkit::on_webview_detached_from_window(v);
        let cgl_ctxs = gl_contexts_for_view(v);
        for cgl_ctx in cgl_ctxs {
            darwin_gui::opengl::cgl_clear_drawable(cgl_ctx as *mut c_void);
        }
    }
    if had_win {
        let did_move_sel = sel_register_name(c"viewDidMoveToWindow".as_ptr());
        for &v in &views {
            let imp = resolve_macho_imp(v as *mut c_void, did_move_sel);
            if imp != 0 {
                let f: extern "C" fn(*mut c_void, *const c_char) =
                    unsafe { core::mem::transmute(imp) };
                f(v as *mut c_void, did_move_sel);
            }
        }
    }
}

pub(super) fn add_subview_impl(superview: usize, subview: usize, positioning: Option<(isize, usize)>) {
    if superview == 0
        || subview == 0
        || superview == subview
        || is_objc_class(superview as *const c_void)
        || is_objc_class(subview as *const c_void)
    {
        return;
    }
    let old_super = {
        let mut guard = VIEW_TO_SUPER.lock();
        let map = &mut *guard;
        let prev = map.get(&subview).copied();
        map.insert(subview, superview);
        prev
    };
    if let Some(prev) = old_super {
        if prev != 0 && prev != superview {
            if let Some(vec) = VIEW_SUBVIEWS.lock().get_mut(&prev)
            {
                vec.retain(|&v| v != subview);
            }
        }
    }
    {
        let mut guard = VIEW_SUBVIEWS.lock();
        let map = &mut *guard;
        let vec = map.entry(superview).or_insert_with(Vec::new);
        vec.retain(|&v| v != subview);
        match positioning {
            Some((place, other_view)) => {
                if other_view != 0 {
                    if let Some(pos) = vec.iter().position(|&v| v == other_view) {
                        let insert_idx = if place < 0 { pos } else { pos + 1 };
                        vec.insert(insert_idx, subview);
                    } else {
                        vec.push(subview);
                    }
                } else if place < 0 {
                    vec.insert(0, subview);
                } else {
                    vec.push(subview);
                }
            }
            None => vec.push(subview),
        }
    }
    if let Some(win) = view_owning_window(superview) {
        attach_subtree_to_window(subview, win);
    } else {
        detach_subtree_from_window(subview);
    }
}

pub(super) fn remove_from_superview_impl(view: usize) {
    if view == 0 || is_objc_class(view as *const c_void) {
        return;
    }
    let old_super = VIEW_TO_SUPER.lock().remove(&view);
    if let Some(sup) = old_super {
        if let Some(vec) = VIEW_SUBVIEWS.lock().get_mut(&sup)
        {
            vec.retain(|&v| v != view);
        }
    }
    detach_subtree_from_window(view);
}

pub(super) fn retain_nsgl_object(obj: *mut c_void) -> bool {
    let addr = obj as usize;
    if !is_valid_ptr(addr) || ACTIVE_NSGL_OBJECTS.load(Ordering::Acquire) == 0 {
        return false;
    }
    {
        let mut guard = OPENGL_PIXEL_FORMATS.lock();
        if let Some(st) = guard.get_mut(&addr) {
            st.objc_refcount = st.objc_refcount.saturating_add(1);
            return true;
        }
    }
    {
        let mut guard = OPENGL_CONTEXTS.lock();
        if let Some(st) = guard.get_mut(&addr) {
            st.objc_refcount = st.objc_refcount.saturating_add(1);
            return true;
        }
    }
    false
}

pub(super) fn release_nsgl_object(obj: *mut c_void) -> bool {
    let addr = obj as usize;
    if !is_valid_ptr(addr) || ACTIVE_NSGL_OBJECTS.load(Ordering::Acquire) == 0 {
        return false;
    }
    {
        let mut found = false;
        let mut should_dealloc = false;
        {
            let mut guard = OPENGL_PIXEL_FORMATS.lock();
            if let Some(st) = guard.get_mut(&addr) {
                found = true;
                if st.objc_refcount > 1 {
                    st.objc_refcount -= 1;
                } else if st.objc_refcount == 1 {
                    st.objc_refcount = 0;
                    should_dealloc = true;
                }
            }
        }
        if found {
            if should_dealloc {
                let send_fn: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
                    unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                send_fn(obj, sel_register_name(c"dealloc".as_ptr()));
            }
            return true;
        }
    }
    {
        let mut found = false;
        let mut should_dealloc = false;
        {
            let mut guard = OPENGL_CONTEXTS.lock();
            if let Some(st) = guard.get_mut(&addr) {
                found = true;
                if st.objc_refcount > 1 {
                    st.objc_refcount -= 1;
                } else if st.objc_refcount == 1 {
                    st.objc_refcount = 0;
                    should_dealloc = true;
                }
            }
        }
        if found {
            if should_dealloc {
                let send_fn: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
                    unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                send_fn(obj, sel_register_name(c"dealloc".as_ptr()));
            }
            return true;
        }
    }
    false
}

pub(super) fn dealloc_nsgl_object(obj: *mut c_void) -> bool {
    let addr = obj as usize;
    if !is_valid_ptr(addr) || ACTIVE_NSGL_OBJECTS.load(Ordering::Acquire) == 0 {
        return false;
    }
    let ctx_st = OPENGL_CONTEXTS.lock().remove(&addr);
    if let Some(st) = ctx_st {
        ACTIVE_NSGL_OBJECTS.fetch_sub(1, Ordering::AcqRel);
        if st.view_obj != 0 {
            if let Some(vec) = VIEW_GL_CONTEXTS.lock().get_mut(&st.view_obj)
            {
                vec.retain(|&c| c != addr);
            }
        }
        CURRENT_NSGL_CONTEXT.with(|c| {
            if c.get() == addr {
                c.set(0);
            }
        });
        if st.cgl_ctx != 0 {
            if darwin_gui::opengl::cgl_get_current_context() as usize == st.cgl_ctx {
                darwin_gui::opengl::cgl_set_current_context(core::ptr::null_mut());
            }
            darwin_gui::opengl::cgl_clear_drawable(st.cgl_ctx as *mut c_void);
            darwin_gui::opengl::cgl_release_context(st.cgl_ctx as *mut c_void);
        }
        if st.pixel_format_obj != 0 {
            release_nsgl_object(st.pixel_format_obj as *mut c_void);
        }
        return true;
    }

    let pf_st = OPENGL_PIXEL_FORMATS.lock().remove(&addr);
    if let Some(st) = pf_st {
        ACTIVE_NSGL_OBJECTS.fetch_sub(1, Ordering::AcqRel);
        if st.cgl_pixfmt != 0 {
            darwin_gui::opengl::cgl_release_pixel_format(st.cgl_pixfmt as *mut c_void);
        }
        return true;
    }
    false
}

pub(super) fn is_nsgl_context_receiver(obj: *const c_void) -> bool {
    if !is_valid_ptr(obj as usize) {
        return false;
    }
    let target = (&raw const OBJC_CLASS_NSOPENGLCONTEXT) as *const c_void;
    if obj == target {
        return true;
    }
    if OPENGL_CONTEXTS.with(|m| m.contains_key(&(obj as usize)))
    {
        return true;
    }
    if objc_opt_is_kind_of_class(obj, target) != 0 {
        return true;
    }
    let mut cur = obj as *const MachOObjcClass;
    for _ in 0..16 {
        if !is_valid_ptr(cur as usize) {
            break;
        }
        if cur as *const c_void == target {
            return true;
        }
        let next = unsafe { (*cur).superclass };
        if next == cur {
            break;
        }
        cur = next;
    }
    false
}

pub(super) fn is_nsgl_pixfmt_receiver(obj: *const c_void) -> bool {
    if !is_valid_ptr(obj as usize) {
        return false;
    }
    let target = (&raw const OBJC_CLASS_NSOPENGLPIXELFORMAT) as *const c_void;
    if obj == target {
        return true;
    }
    if OPENGL_PIXEL_FORMATS.with(|m| m.contains_key(&(obj as usize)))
    {
        return true;
    }
    objc_opt_is_kind_of_class(obj, target) != 0
}

pub(super) extern "C" fn objc_event_mouse_location(
    _self_obj: *mut c_void,
    _sel: *const c_char,
) -> darwin_gui::coregraphics::CGPoint {
    *LAST_SCREEN_MOUSE.lock().unwrap()
}

pub(super) fn convert_point_impl(
    self_obj: *mut c_void,
    pt: darwin_gui::coregraphics::CGPoint,
    other_view: *mut c_void,
    to_other: bool,
) -> darwin_gui::coregraphics::CGPoint {
    if self_obj == other_view {
        return pt;
    }
    let (from_view, to_view) = if to_other {
        (self_obj as usize, other_view as usize)
    } else {
        (other_view as usize, self_obj as usize)
    };
    let win_from = if from_view != 0 {
        view_owning_window(from_view)
    } else {
        None
    };
    let win_to = if to_view != 0 {
        view_owning_window(to_view)
    } else {
        None
    };

    if from_view != 0 && to_view != 0 {
        let same_win = win_from.is_some() && win_from == win_to;
        if same_win && (view_has_superview(from_view) || view_has_superview(to_view)) {
            if let (Some((_, fx, fy, _fw, fh)), Some((_, tx, ty, _tw, th))) = (
                view_content_top_down_rect(from_view),
                view_content_top_down_rect(to_view),
            ) {
                let wx = fx + pt.x;
                let wy = if view_is_flipped(from_view as *mut c_void) {
                    fy + pt.y
                } else {
                    fy + (fh - pt.y)
                };
                let px = wx - tx;
                let py = if view_is_flipped(to_view as *mut c_void) {
                    wy - ty
                } else {
                    th - (wy - ty)
                };
                return darwin_gui::coregraphics::CGPoint { x: px, y: py };
            }
        }
        // Windowless view-tree coordinate conversion: walk VIEW_TO_SUPER to root.
        let view_root_top_down = |start: usize| -> (usize, f64, f64, f64) {
            let mut cur = start;
            let mut ox = 0.0f64;
            let mut oy = 0.0f64;
            let own_h = height_for_view(start as *mut c_void).unwrap_or(0.0);
            for _ in 0..64 {
                let sup = VIEW_TO_SUPER.lock().get(&cur).copied().unwrap_or(0);
                if sup == 0 || sup == cur {
                    break;
                }
                let frame = WINDOW_FRAMES.lock().get(&cur).copied();
                if let Some(f) = frame {
                    let sup_flipped = view_is_flipped(sup as *mut c_void);
                    let sup_h = height_for_view(sup as *mut c_void).unwrap_or(0.0);
                    ox += f.origin.x;
                    oy += if sup_flipped {
                        f.origin.y
                    } else {
                        sup_h - f.origin.y - f.size.height
                    };
                }
                cur = sup;
            }
            (cur, ox, oy, own_h)
        };
        if from_view != 0 && to_view != 0 {
            let (r_from, fx, fy, fh) = view_root_top_down(from_view);
            let (r_to, tx, ty, th) = view_root_top_down(to_view);
            if r_from == r_to {
                let f_flipped = view_is_flipped(from_view as *mut c_void);
                let t_flipped = view_is_flipped(to_view as *mut c_void);
                let rx = fx + pt.x;
                let ry = fy + if f_flipped { pt.y } else { fh - pt.y };
                return darwin_gui::coregraphics::CGPoint {
                    x: rx - tx,
                    y: if t_flipped { ry - ty } else { th - (ry - ty) },
                };
            }
        }
        let self_flipped = view_is_flipped(self_obj);
        let other_flipped = view_is_flipped(other_view);
        if self_flipped != other_flipped {
            if let Some(h) = height_for_view(self_obj).or_else(|| height_for_view(other_view)) {
                return darwin_gui::coregraphics::CGPoint {
                    x: pt.x,
                    y: h - pt.y,
                };
            }
        }
        return pt;
    }

    // One side is nil (window base coordinates).
    if let Some(w) = win_from.or(win_to) {
        let win_h = window_frame_or_default(w).size.height;
        let (wx, wy) = if from_view == 0 {
            (pt.x, win_h - pt.y)
        } else if view_has_superview(from_view) {
            if let Some((_, fx, fy, _fw, fh)) = view_content_top_down_rect(from_view) {
                let flipped = view_is_flipped(from_view as *mut c_void);
                (fx + pt.x, if flipped { fy + pt.y } else { fy + (fh - pt.y) })
            } else {
                return pt;
            }
        } else {
            let h = height_for_view(from_view as *mut c_void).unwrap_or(win_h);
            let flipped = view_is_flipped(from_view as *mut c_void);
            (pt.x, if flipped { pt.y } else { h - pt.y })
        };

        if to_view == 0 {
            return darwin_gui::coregraphics::CGPoint {
                x: wx,
                y: win_h - wy,
            };
        } else if view_has_superview(to_view) {
            if let Some((_, tx, ty, _tw, th)) = view_content_top_down_rect(to_view) {
                let flipped = view_is_flipped(to_view as *mut c_void);
                return darwin_gui::coregraphics::CGPoint {
                    x: wx - tx,
                    y: if flipped { wy - ty } else { th - (wy - ty) },
                };
            }
        } else {
            let h = height_for_view(to_view as *mut c_void).unwrap_or(win_h);
            let flipped = view_is_flipped(to_view as *mut c_void);
            return darwin_gui::coregraphics::CGPoint {
                x: wx,
                y: if flipped { wy } else { h - wy },
            };
        }
    }
    pt
}

pub(super) extern "C" fn objc_convert_point_to_view(
    self_obj: *mut c_void,
    _sel: *const c_char,
    pt: darwin_gui::coregraphics::CGPoint,
    other_view: *mut c_void,
) -> darwin_gui::coregraphics::CGPoint {
    convert_point_impl(self_obj, pt, other_view, true)
}

pub(super) extern "C" fn objc_convert_point_from_view(
    self_obj: *mut c_void,
    _sel: *const c_char,
    pt: darwin_gui::coregraphics::CGPoint,
    other_view: *mut c_void,
) -> darwin_gui::coregraphics::CGPoint {
    convert_point_impl(self_obj, pt, other_view, false)
}

pub(super) fn convert_rect_impl(
    self_obj: usize,
    rect: darwin_gui::coregraphics::CGRect,
    other_view: usize,
    to_other: bool,
) -> darwin_gui::coregraphics::CGRect {
    let rx = if rect.origin.x.is_finite() { rect.origin.x } else { 0.0 };
    let ry = if rect.origin.y.is_finite() { rect.origin.y } else { 0.0 };
    let rw = if rect.size.width.is_finite() { rect.size.width } else { 0.0 };
    let rh = if rect.size.height.is_finite() { rect.size.height } else { 0.0 };
    let clean = darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint { x: rx, y: ry },
        size: darwin_gui::coregraphics::CGSize { width: rw, height: rh },
    };
    if self_obj == other_view {
        return clean;
    }
    let (from_view, to_view) = if to_other {
        (self_obj, other_view)
    } else {
        (other_view, self_obj)
    };
    let win_from = if from_view != 0 {
        view_owning_window(from_view)
    } else {
        None
    };
    let win_to = if to_view != 0 {
        view_owning_window(to_view)
    } else {
        None
    };
    let Some(w) = win_from.or(win_to) else {
        if from_view != 0 && to_view != 0 {
            let f1 = view_is_flipped(from_view as *mut c_void);
            let f2 = view_is_flipped(to_view as *mut c_void);
            if f1 != f2 {
                if let Some(h) = height_for_view(from_view as *mut c_void)
                    .or_else(|| height_for_view(to_view as *mut c_void))
                {
                    return darwin_gui::coregraphics::CGRect {
                        origin: darwin_gui::coregraphics::CGPoint {
                            x: rx,
                            y: h - (ry + rh),
                        },
                        size: clean.size,
                    };
                }
            }
        }
        return clean;
    };

    let win_h = window_frame_or_default(w).size.height;
    let (wx, wy) = if from_view == 0 {
        (rx, win_h - (ry + rh))
    } else if view_has_superview(from_view) {
        if let Some((_, vx, vy, _vw, vh)) = view_content_top_down_rect(from_view) {
            let flipped = view_is_flipped(from_view as *mut c_void);
            (
                vx + rx,
                if flipped {
                    vy + ry
                } else {
                    vy + (vh - (ry + rh))
                },
            )
        } else {
            return clean;
        }
    } else {
        let vh = height_for_view(from_view as *mut c_void).unwrap_or(win_h);
        let flipped = view_is_flipped(from_view as *mut c_void);
        (rx, if flipped { ry } else { vh - (ry + rh) })
    };

    let (dx, dy) = if to_view == 0 {
        (wx, win_h - (wy + rh))
    } else if view_has_superview(to_view) {
        if let Some((_, ox, oy, _ow, oh)) = view_content_top_down_rect(to_view) {
            let flipped = view_is_flipped(to_view as *mut c_void);
            (
                wx - ox,
                if flipped {
                    wy - oy
                } else {
                    oh - (wy - oy + rh)
                },
            )
        } else {
            return clean;
        }
    } else {
        let oh = height_for_view(to_view as *mut c_void).unwrap_or(win_h);
        let flipped = view_is_flipped(to_view as *mut c_void);
        (wx, if flipped { wy } else { oh - (wy + rh) })
    };

    darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint { x: dx, y: dy },
        size: clean.size,
    }
}

thread_local! {
    static RESIZE_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

pub(super) fn view_is_flipped_effective(view: usize) -> bool {
    if view == 0 || !is_valid_ptr(view) {
        return false;
    }
    let sel = sel_register_name(c"isFlipped".as_ptr());
    let imp = resolve_macho_imp(view as *mut c_void, sel);
    if imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char) -> u8 =
            unsafe { core::mem::transmute(imp) };
        return f(view as *mut c_void, sel) != 0;
    }
    NIB_VIEW_META.lock().get(&view)
        .is_some_and(|m| {
            m.class_name.contains("SplitView")
                || m.class_name.contains("ClipView")
                || m.class_name.contains("TableView")
                || m.class_name.contains("OutlineView")
        })
}

pub(super) fn solve_container_layout(container: usize) {
    if container == 0 {
        return;
    }
    let children: Vec<usize> = VIEW_SUBVIEWS.lock().get(&container).cloned()
        .unwrap_or_default();
    let cons = crate::layout::active_constraints_for_container(container, &children);
    if cons.is_empty() {
        return;
    }
    let container_size = WINDOW_FRAMES.lock().get(&container).copied()
        .map(|r| r.size)
        .unwrap_or(darwin_gui::coregraphics::CGSize { width: 0.0, height: 0.0 });
    if container_size.width <= 0.0 || container_size.height <= 0.0 {
        return;
    }
    let flipped = view_is_flipped_effective(container);
    let mut changed: Vec<(usize, darwin_gui::coregraphics::CGSize, darwin_gui::coregraphics::CGSize)> = Vec::new();
    {
        let mut guard = WINDOW_FRAMES.lock();
        let map = &mut *guard;
        let old_child_sizes: Vec<(usize, darwin_gui::coregraphics::CGSize)> = children
            .iter()
            .filter_map(|&ch| map.get(&ch).map(|r| (ch, r.size)))
            .collect();
        crate::layout::solve_constraints_auto_layout(container, container_size, flipped, &cons, map);
        for (ch, old_sz) in old_child_sizes {
            if let Some(nr) = map.get(&ch) {
                if (nr.size.width - old_sz.width).abs() > 0.25
                    || (nr.size.height - old_sz.height).abs() > 0.25
                {
                    changed.push((ch, old_sz, nr.size));
                }
            }
        }
    }
    for (ch, old_sz, new_sz) in changed {
        propagate_view_resize(ch, old_sz, new_sz);
    }
}

pub(super) fn default_resize_subviews(
    view: usize,
    old_size: darwin_gui::coregraphics::CGSize,
    new_size: darwin_gui::coregraphics::CGSize,
) {
    let props = crate::layout::get_view_layout_props(view);
    let children: Vec<usize> = VIEW_SUBVIEWS.lock().get(&view).cloned()
        .unwrap_or_default();
    if children.is_empty() {
        return;
    }
    let mut resized_children: Vec<(usize, darwin_gui::coregraphics::CGSize, darwin_gui::coregraphics::CGSize)> =
        Vec::new();
    let is_scroll = NIB_VIEW_META.lock().get(&view)
        .is_some_and(|m| m.class_name.contains("ScrollView"));
    if props.autoresizes_subviews && old_size.width > 0.5 && old_size.height > 0.5 {
        let mut guard = WINDOW_FRAMES.lock();
        let map = &mut *guard;
        for &ch in &children {
            if is_scroll {
                let is_clip = NIB_VIEW_META.lock().get(&ch)
                    .is_some_and(|m| m.class_name.contains("ClipView"));
                if is_clip {
                    if let Some(old_rect) = map.get(&ch).copied() {
                        let new_rect = darwin_gui::coregraphics::CGRect {
                            origin: old_rect.origin,
                            size: darwin_gui::coregraphics::CGSize {
                                width: (new_size.width - old_rect.origin.x * 2.0).max(0.0),
                                height: (new_size.height - old_rect.origin.y * 2.0).max(0.0),
                            },
                        };
                        map.insert(ch, new_rect);
                        if (new_rect.size.width - old_rect.size.width).abs() > 0.25
                            || (new_rect.size.height - old_rect.size.height).abs() > 0.25
                        {
                            resized_children.push((ch, old_rect.size, new_rect.size));
                        }
                        continue;
                    }
                }
            }
            let cprops = crate::layout::get_view_layout_props(ch);
            if !cprops.translates_autoresizing_mask {
                continue;
            }
            if cprops.autoresizing_mask == 0 {
                continue;
            }
            if let Some(old_rect) = map.get(&ch).copied() {
                let new_rect = crate::layout::autoresizing_resize_rect(
                    old_rect,
                    old_size,
                    new_size,
                    cprops.autoresizing_mask,
                );
                map.insert(ch, new_rect);
                if (new_rect.size.width - old_rect.size.width).abs() > 0.25
                    || (new_rect.size.height - old_rect.size.height).abs() > 0.25
                {
                    resized_children.push((ch, old_rect.size, new_rect.size));
                }
            }
        }
    }
    for (ch, old_ch, new_ch) in resized_children {
        propagate_view_resize(ch, old_ch, new_ch);
    }
    solve_container_layout(view);
}

pub(super) fn propagate_view_resize(
    view: usize,
    old_size: darwin_gui::coregraphics::CGSize,
    new_size: darwin_gui::coregraphics::CGSize,
) {
    if view == 0 || !is_valid_ptr(view) {
        return;
    }
    if (old_size.width - new_size.width).abs() < 0.25
        && (old_size.height - new_size.height).abs() < 0.25
    {
        return;
    }
    let depth = RESIZE_DEPTH.with(|d| d.get());
    if depth >= 12 {
        return;
    }
    RESIZE_DEPTH.with(|d| d.set(depth + 1));

    let is_split = NIB_VIEW_META.lock().get(&view)
        .is_some_and(|m| m.class_name.contains("SplitView"));

    let mut handled_by_guest = false;
    if is_split {
        let del = WINDOW_DELEGATES.lock().get(&view).copied()
            .unwrap_or(0);
        if del != 0 && is_valid_ptr(del) {
            let sel = sel_register_name(c"splitView:resizeSubviewsWithOldSize:".as_ptr());
            let imp = resolve_macho_imp(del as *mut c_void, sel);
            if imp != 0 {
                let f: extern "C" fn(
                    *mut c_void,
                    *const c_char,
                    *mut c_void,
                    darwin_gui::coregraphics::CGSize,
                ) = unsafe { core::mem::transmute(imp) };
                f(del as *mut c_void, sel, view as *mut c_void, old_size);
                handled_by_guest = true;
            }
        }
    }
    if !handled_by_guest {
        let sel = sel_register_name(c"resizeSubviewsWithOldSize:".as_ptr());
        let imp = resolve_macho_imp(view as *mut c_void, sel);
        if imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, darwin_gui::coregraphics::CGSize) =
                unsafe { core::mem::transmute(imp) };
            f(view as *mut c_void, sel, old_size);
            handled_by_guest = true;
        }
    }
    if !handled_by_guest {
        default_resize_subviews(view, old_size, new_size);
    }

    RESIZE_DEPTH.with(|d| d.set(depth));
}

pub(super) extern "C" fn objc_resize_subviews_with_old_size(
    self_obj: *mut c_void,
    _sel: *const c_char,
    old_size: darwin_gui::coregraphics::CGSize,
) {
    if self_obj.is_null() || is_objc_class(self_obj) {
        return;
    }
    let new_size = WINDOW_FRAMES.lock().get(&(self_obj as usize)).copied()
        .map(|r| r.size)
        .unwrap_or(old_size);
    default_resize_subviews(self_obj as usize, old_size, new_size);
}

pub(super) extern "C" fn objc_resize_with_old_superview_size(
    self_obj: *mut c_void,
    _sel: *const c_char,
    old_super: darwin_gui::coregraphics::CGSize,
) {
    if self_obj.is_null() || is_objc_class(self_obj) {
        return;
    }
    let v = self_obj as usize;
    let sup = VIEW_TO_SUPER.lock().get(&v).copied()
        .unwrap_or(0);
    if sup == 0 {
        return;
    }
    let props = crate::layout::get_view_layout_props(v);
    if !props.translates_autoresizing_mask || props.autoresizing_mask == 0 {
        return;
    }
    let (new_super, old_rect) = {
        let g = WINDOW_FRAMES.lock();
        let map = &*g;
        let Some(sr) = map.get(&sup).copied() else { return };
        let Some(cr) = map.get(&v).copied() else { return };
        (sr.size, cr)
    };
    let new_rect = crate::layout::autoresizing_resize_rect(
        old_rect,
        old_super,
        new_super,
        props.autoresizing_mask,
    );
    WINDOW_FRAMES.lock()
        .insert(v, new_rect);
    if (new_rect.size.width - old_rect.size.width).abs() > 0.25
        || (new_rect.size.height - old_rect.size.height).abs() > 0.25
    {
        propagate_view_resize(v, old_rect.size, new_rect.size);
    }
}

pub(super) extern "C" fn objc_constraint_constant(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    if self_obj.is_null() || is_objc_class(self_obj) {
        return 0.0;
    }
    crate::layout::get_constraint(self_obj as usize)
        .map(|c| c.constant)
        .unwrap_or(0.0)
}

pub(super) extern "C" fn objc_set_frame_size(
    self_obj: *mut c_void,
    _sel: *const c_char,
    size: darwin_gui::coregraphics::CGSize,
) {
    if self_obj.is_null() || is_objc_class(self_obj) {
        return;
    }
    let w = if size.width.is_finite() {
        size.width.clamp(0.0, 16384.0)
    } else {
        0.0
    };
    let h = if size.height.is_finite() {
        size.height.clamp(0.0, 16384.0)
    } else {
        0.0
    };
    let old_size = {
        let mut guard = WINDOW_FRAMES.lock();
        let map = &mut *guard;
        let prev = map.get(&(self_obj as usize)).map(|r| r.size);
        let entry = map
            .entry(self_obj as usize)
            .or_insert(darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                size: darwin_gui::coregraphics::CGSize {
                    width: w,
                    height: h,
                },
            });
        entry.size.width = w;
        entry.size.height = h;
        prev
    };
    if let Some(prev) = old_size {
        propagate_view_resize(
            self_obj as usize,
            prev,
            darwin_gui::coregraphics::CGSize { width: w, height: h },
        );
    }
    sync_view_subtree_gl_rects(self_obj as usize);
}

pub(super) extern "C" fn objc_set_frame_origin(
    self_obj: *mut c_void,
    _sel: *const c_char,
    origin: darwin_gui::coregraphics::CGPoint,
) {
    if self_obj.is_null() || is_objc_class(self_obj) {
        return;
    }
    let x = if origin.x.is_finite() { origin.x } else { 0.0 };
    let y = if origin.y.is_finite() { origin.y } else { 0.0 };
    let updated = {
        let mut guard = WINDOW_FRAMES.lock();
        let map = &mut *guard;
        let entry = map
            .entry(self_obj as usize)
            .or_insert(darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x, y },
                size: darwin_gui::coregraphics::CGSize {
                    width: 0.0,
                    height: 0.0,
                },
            });
        entry.origin.x = x;
        entry.origin.y = y;
        *entry
    };
    if let Some(wid) = win_id_for_window(self_obj as usize) {
        let inset = darwin_gui::x11_backend::window_top_inset(wid);
        let (x11_x, x11_y) = cocoa_rect_to_x11_pos(updated, inset);
        darwin_gui::x11_backend::set_window_frame(
            wid,
            x11_x,
            x11_y,
            updated.size.width.max(1.0) as u32,
            updated.size.height.max(1.0) as u32,
        );
    }
    sync_view_subtree_gl_rects(self_obj as usize);
}

pub(super) extern "C" fn objc_dragging_location(
    _self_obj: *mut c_void,
    _sel: *const c_char,
) -> darwin_gui::coregraphics::CGPoint {
    ACTIVE_DRAG
        .lock()
        .unwrap()
        .as_ref()
        .map(|d| d.location_in_window)
        .unwrap_or(darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 })
}

pub(super) extern "C" fn objc_image_size(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> darwin_gui::coregraphics::CGSize {
    IMAGE_SIZES.lock().get(&(self_obj as usize)).copied()
        .unwrap_or(darwin_gui::coregraphics::CGSize {
            width: 32.0,
            height: 32.0,
        })
}

pub(super) fn ensure_scroll_clip_view(scroll_view: usize) -> usize {
    if scroll_view == 0 {
        return 0;
    }
    if let Some(existing) = SCROLL_CLIP_VIEWS.lock().get(&scroll_view).copied().filter(|&p| p != 0) {
        return existing;
    }
    let clip_cls = objc_look_up_class(c"NSClipView".as_ptr()) as *mut c_void;
    let cls = if clip_cls.is_null() {
        (&raw const OBJC_CLASS_NSVIEW) as *mut c_void
    } else {
        clip_cls
    };
    let clip = objc_alloc(cls) as usize;
    if clip != 0 {
        SCROLL_CLIP_VIEWS.lock().insert(scroll_view, clip);
        let sv_frame = WINDOW_FRAMES.lock().get(&scroll_view).copied();
        if let Some(sv_frame) = sv_frame {
            WINDOW_FRAMES.lock().insert(
                clip,
                darwin_gui::coregraphics::CGRect {
                    origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                    size: sv_frame.size,
                },
            );
        }
        add_subview_impl(scroll_view, clip, None);
    }
    clip
}

pub(super) extern "C" fn objc_scroll_to_point(
    self_obj: *mut c_void,
    _sel: *const c_char,
    pt: darwin_gui::coregraphics::CGPoint,
) {
    let v = self_obj as usize;
    if v == 0 {
        return;
    }
    let x = if pt.x.is_finite() { pt.x } else { 0.0 };
    let y = if pt.y.is_finite() { pt.y } else { 0.0 };
    SCROLL_ORIGINS.lock().insert(v, (x, y));
    if let Some(sup) = VIEW_TO_SUPER.lock().get(&v).copied().filter(|&p| p != 0) {
        if SCROLL_CLIP_VIEWS.lock().get(&sup).copied() == Some(v) {
            SCROLL_ORIGINS.lock().insert(sup, (x, y));
        }
    }
    if let Some(clip) = SCROLL_CLIP_VIEWS.lock().get(&v).copied().filter(|&p| p != 0) {
        SCROLL_ORIGINS.lock().insert(clip, (x, y));
    }
    if let Some(win) = VIEW_TO_WINDOW.lock().get(&v).copied() {
        mark_window_dirty(win);
    }
}

pub(super) extern "C" fn objc_scroll_magnification(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> f64 {
    SCROLL_MAGNIFICATION
        .lock()
        .get(&(self_obj as usize))
        .copied()
        .unwrap_or(1.0)
}

pub(super) extern "C" fn objc_scroll_set_magnification(
    self_obj: *mut c_void,
    _sel: *const c_char,
    mag: f64,
) {
    if self_obj.is_null() {
        return;
    }
    let clamped = if mag.is_finite() && mag > 0.0 { mag } else { 1.0 };
    SCROLL_MAGNIFICATION
        .lock()
        .insert(self_obj as usize, clamped);
}

/// `-[NSView hitTest:(NSPoint)point]` — `point` is in the receiver's superview coordinate space.
pub(super) extern "C" fn objc_view_hit_test(
    self_obj: *mut c_void,
    _sel: *const c_char,
    pt: darwin_gui::coregraphics::CGPoint,
) -> *mut c_void {
    let root = self_obj as usize;
    if root == 0 || !pt.x.is_finite() || !pt.y.is_finite() {
        return core::ptr::null_mut();
    }
    if VIEW_HIDDEN.lock().get(&root).copied().unwrap_or(false) {
        return core::ptr::null_mut();
    }
    let frame = WINDOW_FRAMES
        .lock()
        .get(&root)
        .copied()
        .unwrap_or(darwin_gui::coregraphics::CGRect {
            origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
            size: darwin_gui::coregraphics::CGSize {
                width: 0.0,
                height: 0.0,
            },
        });
    if pt.x < frame.origin.x
        || pt.y < frame.origin.y
        || pt.x > frame.origin.x + frame.size.width
        || pt.y > frame.origin.y + frame.size.height
    {
        return core::ptr::null_mut();
    }
    let local_pt = darwin_gui::coregraphics::CGPoint {
        x: pt.x - frame.origin.x,
        y: pt.y - frame.origin.y,
    };
    let subs = VIEW_SUBVIEWS
        .lock()
        .get(&root)
        .cloned()
        .unwrap_or_default();
    for sub in subs.into_iter().rev() {
        let hit = objc_view_hit_test(sub as *mut c_void, _sel, local_pt);
        if !hit.is_null() {
            return hit;
        }
    }
    self_obj
}
