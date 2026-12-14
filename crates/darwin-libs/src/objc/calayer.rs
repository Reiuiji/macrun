//! QuartzCore `CALayer` sublayer hierarchy, recursive software compositor, and
//! 60 Hz `CABasicAnimation` interpolation engine.

use super::*;

#[derive(Clone)]
pub(in crate::objc) struct CaBasicAnimState {
    pub(in crate::objc) key_path: String,
    pub(in crate::objc) from_val: Option<f64>,
    pub(in crate::objc) to_val: Option<f64>,
    pub(in crate::objc) duration: f64,
    pub(in crate::objc) start_time: f64,
}

impl Default for CaBasicAnimState {
    fn default() -> Self {
        Self {
            key_path: String::new(),
            from_val: None,
            to_val: None,
            duration: 0.25,
            start_time: 0.0,
        }
    }
}

pub(in crate::objc) static CA_ANIMATIONS: crate::StateMap<usize, CaBasicAnimState> =
    crate::StateMap::new();
pub(in crate::objc) static LAYER_ANIMATIONS: crate::StateMap<usize, HashMap<String, usize>> =
    crate::StateMap::new();

pub(in crate::objc) fn cleanup_calayer_state(ptr: usize) {
    CA_ANIMATIONS.lock().remove(&ptr);
    LAYER_ANIMATIONS.lock().remove(&ptr);
}

pub(in crate::objc) fn calayer_remove_from_superlayer(layer: usize) {
    if layer == 0 {
        return;
    }
    let sup = CA_LAYERS
        .lock()
        .get(&layer)
        .map(|s| s.superlayer)
        .unwrap_or(0);
    if sup != 0 {
        if let Some(sup_st) = CA_LAYERS.lock().get_mut(&sup) {
            sup_st.sublayers.retain(|&c| c != layer);
        }
    }
    if let Some(st) = CA_LAYERS.lock().get_mut(&layer) {
        st.superlayer = 0;
    }
}

pub(in crate::objc) fn calayer_insert_sublayer(parent: usize, child: usize, idx: Option<usize>) {
    if parent == 0 || child == 0 || parent == child {
        return;
    }
    calayer_remove_from_superlayer(child);
    {
        let mut g = CA_LAYERS.lock();
        let st = g.entry(parent).or_default();
        st.sublayers.retain(|&c| c != child);
        match idx {
            Some(i) => {
                let pos = i.min(st.sublayers.len());
                st.sublayers.insert(pos, child);
            }
            None => st.sublayers.push(child),
        }
        g.entry(child).or_default().superlayer = parent;
    }
    mark_layer_dirty(parent);
}

/// Step all active `CABasicAnimation`s attached to `CALayer`s at `now_secs`.
/// Returns the number of layers whose properties were updated.
pub(in crate::objc) fn step_layer_animations(now_secs: f64) -> usize {
    let entries: Vec<(usize, String, usize)> = {
        let g = LAYER_ANIMATIONS.lock();
        let mut v = Vec::new();
        for (&layer, map) in g.iter() {
            for (key, &anim) in map.iter() {
                v.push((layer, key.clone(), anim));
            }
        }
        v
    };
    if entries.is_empty() {
        return 0;
    }
    let mut updated = 0usize;
    let mut finished: Vec<(usize, String)> = Vec::new();

    for (layer, anim_key, anim_ptr) in entries {
        let Some(anim) = CA_ANIMATIONS.lock().get(&anim_ptr).cloned() else {
            finished.push((layer, anim_key));
            continue;
        };
        let dur = if anim.duration > 1e-6 { anim.duration } else { 1e-6 };
        let t = ((now_secs - anim.start_time) / dur).clamp(0.0, 1.0);
        let to_v = anim.to_val.unwrap_or(1.0);
        let from_v = anim.from_val.unwrap_or(0.0);
        let val = from_v + (to_v - from_v) * t;
        {
            let mut g = CA_LAYERS.lock();
            let st = g.entry(layer).or_default();
            match anim.key_path.as_str() {
                "opacity" => st.opacity = val.clamp(0.0, 1.0),
                "cornerRadius" => st.corner_radius = val.max(0.0),
                "borderWidth" => st.border_width = val.max(0.0),
                "shadowOpacity" => st.shadow_opacity = val.clamp(0.0, 1.0),
                "shadowRadius" => st.shadow_radius = val.max(0.0),
                "position.x" => st.position.x = val,
                "position.y" => st.position.y = val,
                _ => {}
            }
        }
        mark_layer_dirty(layer);
        updated += 1;
        if t >= 1.0 {
            finished.push((layer, anim_key));
        }
    }

    if !finished.is_empty() {
        let mut g = LAYER_ANIMATIONS.lock();
        for (layer, key) in finished {
            if let Some(m) = g.get_mut(&layer) {
                m.remove(&key);
            }
        }
    }
    updated
}

/// Recursively composite a `CALayer` and its sublayers into `cg_ctx`.
pub(in crate::objc) fn composite_calayer_tree(
    layer: usize,
    cg_ctx: *mut c_void,
    parent_x: f64,
    parent_y: f64,
    parent_opacity: f64,
    depth: usize,
) {
    if depth > 16 || layer == 0 || cg_ctx.is_null() {
        return;
    }
    let st = CA_LAYERS.lock().get(&layer).cloned().unwrap_or_default();
    let eff_opacity = (parent_opacity * st.opacity).clamp(0.0, 1.0);
    if eff_opacity <= 0.001 {
        return;
    }
    let bounds = if st.bounds.size.width > 0.0 || st.bounds.size.height > 0.0 {
        st.bounds
    } else {
        WINDOW_FRAMES
            .lock()
            .get(&layer)
            .copied()
            .unwrap_or(darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                size: darwin_gui::coregraphics::CGSize { width: 0.0, height: 0.0 },
            })
    };
    let lx = parent_x + st.position.x - bounds.size.width * st.anchor_point.x;
    let ly = parent_y + st.position.y - bounds.size.height * st.anchor_point.y;
    let rect = darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint { x: lx, y: ly },
        size: bounds.size,
    };

    darwin_gui::coregraphics::cg_context_save_gstate(cg_ctx);
    if st.masks_to_bounds && rect.size.width > 0.0 && rect.size.height > 0.0 {
        darwin_gui::coregraphics::cg_context_clip_to_rect(cg_ctx, rect);
    }

    if let Some([r, g, b, a]) = st.bg_rgba {
        if rect.size.width > 0.0 && rect.size.height > 0.0 {
            darwin_gui::coregraphics::cg_context_set_rgb_fill_color(
                cg_ctx,
                (r as f64) / 255.0,
                (g as f64) / 255.0,
                (b as f64) / 255.0,
                ((a as f64) / 255.0) * eff_opacity,
            );
            if st.corner_radius > 0.0 {
                let p = darwin_gui::coregraphics::cg_path_create_with_rounded_rect(
                    rect,
                    st.corner_radius,
                    st.corner_radius,
                    core::ptr::null(),
                );
                if !p.is_null() {
                    darwin_gui::coregraphics::cg_context_begin_path(cg_ctx);
                    darwin_gui::coregraphics::cg_context_add_path(cg_ctx, p);
                    darwin_gui::coregraphics::cg_context_fill_path(cg_ctx);
                    darwin_gui::coregraphics::cg_path_release(p);
                }
            } else {
                darwin_gui::coregraphics::cg_context_fill_rect(cg_ctx, rect);
            }
        }
    }

    if st.contents_cgimage != 0 && rect.size.width > 0.0 && rect.size.height > 0.0 {
        darwin_gui::coregraphics::cg_context_draw_image(
            cg_ctx,
            rect,
            st.contents_cgimage as *const c_void,
        );
    }

    if st.border_width > 0.0 && rect.size.width > 0.0 && rect.size.height > 0.0 {
        if let Some([r, g, b, a]) = st.border_rgba {
            darwin_gui::coregraphics::cg_context_set_rgb_stroke_color(
                cg_ctx,
                (r as f64) / 255.0,
                (g as f64) / 255.0,
                (b as f64) / 255.0,
                ((a as f64) / 255.0) * eff_opacity,
            );
            darwin_gui::coregraphics::cg_context_set_line_width(cg_ctx, st.border_width);
            darwin_gui::coregraphics::cg_context_stroke_rect(cg_ctx, rect);
        }
    }

    // Invoke `drawLayer:inContext:` on delegate if implemented.
    let del = LAYER_DELEGATES.lock().get(&layer).copied().unwrap_or(0);
    if del != 0 && is_valid_ptr(del) {
        let dl_sel = sel_register_name(c"drawLayer:inContext:".as_ptr());
        let imp = resolve_macho_imp(del as *mut c_void, dl_sel);
        if imp != 0 {
            darwin_gui::coregraphics::cg_context_save_gstate(cg_ctx);
            darwin_gui::coregraphics::cg_context_translate_ctm(cg_ctx, lx, ly);
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) =
                unsafe { core::mem::transmute(imp) };
            f(del as *mut c_void, dl_sel, layer as *mut c_void, cg_ctx);
            darwin_gui::coregraphics::cg_context_restore_gstate(cg_ctx);
        }
    }

    for sub in st.sublayers {
        composite_calayer_tree(sub, cg_ctx, lx, ly, eff_opacity, depth + 1);
    }
    darwin_gui::coregraphics::cg_context_restore_gstate(cg_ctx);
}

pub(in crate::objc) extern "C" fn objc_calayer_position(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> darwin_gui::coregraphics::CGPoint {
    CA_LAYERS
        .lock()
        .get(&(self_obj as usize))
        .map(|s| s.position)
        .unwrap_or(darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 })
}

pub(in crate::objc) extern "C" fn objc_calayer_set_position(
    self_obj: *mut c_void,
    _sel: *const c_char,
    pt: darwin_gui::coregraphics::CGPoint,
) {
    if !self_obj.is_null() {
        CA_LAYERS
            .lock()
            .entry(self_obj as usize)
            .or_default()
            .position = pt;
        mark_layer_dirty(self_obj as usize);
    }
}

pub(in crate::objc) extern "C" fn objc_calayer_anchor_point(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> darwin_gui::coregraphics::CGPoint {
    CA_LAYERS
        .lock()
        .get(&(self_obj as usize))
        .map(|s| s.anchor_point)
        .unwrap_or(darwin_gui::coregraphics::CGPoint { x: 0.5, y: 0.5 })
}

pub(in crate::objc) extern "C" fn objc_calayer_set_anchor_point(
    self_obj: *mut c_void,
    _sel: *const c_char,
    pt: darwin_gui::coregraphics::CGPoint,
) {
    if !self_obj.is_null() {
        CA_LAYERS
            .lock()
            .entry(self_obj as usize)
            .or_default()
            .anchor_point = pt;
        mark_layer_dirty(self_obj as usize);
    }
}

pub(in crate::objc) extern "C" fn objc_ca_anim_set_duration(
    self_obj: *mut c_void,
    _sel: *const c_char,
    dur: f64,
) {
    if !self_obj.is_null() {
        CA_ANIMATIONS
            .lock()
            .entry(self_obj as usize)
            .or_default()
            .duration = if dur.is_finite() && dur >= 0.0 { dur } else { 0.25 };
    }
}

pub(in crate::objc) extern "C" fn objc_calayer_opacity(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> f32 {
    CA_LAYERS
        .lock()
        .get(&(self_obj as usize))
        .map(|s| s.opacity as f32)
        .unwrap_or(1.0)
}
