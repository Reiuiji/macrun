//! Core AppKit selector completions (`NSColor` components/blending, `NSWindow` child windows &
//! min/max size/centering, `NSLayoutConstraint` accessors, `NSTableView`/`NSOutlineView` geometry
//! & columns, `NSPopUpButton` item ops, `NSTabView` identifier ops, `NSResponder` chain,
//! `NSViewController` children, `NSSplitView` collapse queries).

use super::*;

pub(in crate::objc) static WINDOW_CHILD_WINDOWS: crate::StateMap<usize, Vec<usize>> =
    crate::StateMap::new();
pub(in crate::objc) static WINDOW_PARENT_WINDOW: crate::StateMap<usize, usize> =
    crate::StateMap::new();
pub(in crate::objc) static WINDOW_MIN_SIZE: crate::StateMap<usize, darwin_gui::coregraphics::CGSize> =
    crate::StateMap::new();
pub(in crate::objc) static WINDOW_MAX_SIZE: crate::StateMap<usize, darwin_gui::coregraphics::CGSize> =
    crate::StateMap::new();
pub(in crate::objc) static CONSTRAINT_PRIORITIES: crate::StateMap<usize, f32> =
    crate::StateMap::new();
pub(in crate::objc) static RESPONDER_NEXT: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(in crate::objc) static VC_CHILDREN: crate::StateMap<usize, Vec<usize>> = crate::StateMap::new();

pub(in crate::objc) fn cleanup_appkit_core_ext(ptr: usize) {
    WINDOW_CHILD_WINDOWS.lock().remove(&ptr);
    WINDOW_PARENT_WINDOW.lock().remove(&ptr);
    WINDOW_MIN_SIZE.lock().remove(&ptr);
    WINDOW_MAX_SIZE.lock().remove(&ptr);
    CONSTRAINT_PRIORITIES.lock().remove(&ptr);
    RESPONDER_NEXT.lock().remove(&ptr);
    VC_CHILDREN.lock().remove(&ptr);
}

// ============================================================================
// NSColor component getters & blending (x86_64 SysV float ABI)
// ============================================================================

pub(in crate::objc) fn color_rgba_for_obj(self_obj: *mut c_void) -> [f64; 4] {
    NSCOLOR_RGBA
        .lock()
        .get(&(self_obj as usize))
        .copied()
        .unwrap_or([0.0, 0.0, 0.0, 1.0])
}

pub(in crate::objc) extern "C" fn objc_color_red_component(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> f64 {
    color_rgba_for_obj(self_obj)[0]
}

pub(in crate::objc) extern "C" fn objc_color_green_component(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> f64 {
    color_rgba_for_obj(self_obj)[1]
}

pub(in crate::objc) extern "C" fn objc_color_blue_component(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> f64 {
    color_rgba_for_obj(self_obj)[2]
}

pub(in crate::objc) extern "C" fn objc_color_alpha_component(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> f64 {
    color_rgba_for_obj(self_obj)[3]
}

pub(in crate::objc) extern "C" fn objc_color_blended_with_fraction(
    self_obj: *mut c_void,
    _sel: *const c_char,
    fraction: f64,
    other: *mut c_void,
) -> *mut c_void {
    let t = if fraction.is_finite() {
        fraction.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let a = color_rgba_for_obj(self_obj);
    let b = color_rgba_for_obj(other);
    let mixed = [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
        a[3] + (b[3] - a[3]) * t,
    ];
    let out = objc_alloc((&raw const OBJC_CLASS_NSCOLOR) as *mut c_void);
    if !out.is_null() {
        NSCOLOR_RGBA.lock().insert(out as usize, mixed);
    }
    out
}

// ============================================================================
// NSWindow minSize / maxSize / center & child windows
// ============================================================================

pub(in crate::objc) extern "C" fn objc_window_min_size(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> darwin_gui::coregraphics::CGSize {
    WINDOW_MIN_SIZE
        .lock()
        .get(&(self_obj as usize))
        .copied()
        .unwrap_or(darwin_gui::coregraphics::CGSize {
            width: 0.0,
            height: 0.0,
        })
}

pub(in crate::objc) extern "C" fn objc_window_set_min_size(
    self_obj: *mut c_void,
    _sel: *const c_char,
    sz: darwin_gui::coregraphics::CGSize,
) {
    if !self_obj.is_null() {
        WINDOW_MIN_SIZE.lock().insert(self_obj as usize, sz);
    }
}

pub(in crate::objc) extern "C" fn objc_window_max_size(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> darwin_gui::coregraphics::CGSize {
    WINDOW_MAX_SIZE
        .lock()
        .get(&(self_obj as usize))
        .copied()
        .unwrap_or(darwin_gui::coregraphics::CGSize {
            width: 10000.0,
            height: 10000.0,
        })
}

pub(in crate::objc) extern "C" fn objc_window_set_max_size(
    self_obj: *mut c_void,
    _sel: *const c_char,
    sz: darwin_gui::coregraphics::CGSize,
) {
    if !self_obj.is_null() {
        WINDOW_MAX_SIZE.lock().insert(self_obj as usize, sz);
    }
}

pub(in crate::objc) fn window_center_impl(nswin: usize) {
    if nswin == 0 {
        return;
    }
    let (sw, sh) = darwin_gui::x11_backend::screen_dimensions();
    let mut fr = window_frame_or_default(nswin);
    fr.origin.x = ((sw - fr.size.width) * 0.5).max(0.0);
    fr.origin.y = ((sh - fr.size.height) * 0.5).max(0.0);
    WINDOW_FRAMES.lock().insert(nswin, fr);
    if let Some(wid) = win_id_for_window(nswin) {
        let inset = darwin_gui::x11_backend::window_top_inset(wid);
        let (x11_x, x11_y) = cocoa_rect_to_x11_pos(fr, inset);
        darwin_gui::x11_backend::set_window_frame(
            wid,
            x11_x,
            x11_y,
            fr.size.width.max(1.0) as u32,
            fr.size.height.max(1.0) as u32,
        );
    }
}

// ============================================================================
// NSLayoutConstraint float getters/setters
// ============================================================================

pub(in crate::objc) extern "C" fn objc_constraint_multiplier(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> f64 {
    LAYOUT_CONSTRAINTS
        .lock()
        .get(&(self_obj as usize))
        .map(|c| c.multiplier)
        .unwrap_or(1.0)
}

pub(in crate::objc) extern "C" fn objc_constraint_priority(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> f32 {
    CONSTRAINT_PRIORITIES
        .lock()
        .get(&(self_obj as usize))
        .copied()
        .unwrap_or(1000.0)
}

pub(in crate::objc) extern "C" fn objc_constraint_set_priority(
    self_obj: *mut c_void,
    _sel: *const c_char,
    prio: f32,
) {
    if !self_obj.is_null() && prio.is_finite() {
        CONSTRAINT_PRIORITIES
            .lock()
            .insert(self_obj as usize, prio.clamp(0.0, 1000.0));
    }
}

// ============================================================================
// NSTableView / NSOutlineView geometry & hit testing
// ============================================================================

pub(in crate::objc) fn table_rect_of_row(tv: usize, row: isize) -> darwin_gui::coregraphics::CGRect {
    let r = row.max(0) as f64;
    let w = WINDOW_FRAMES
        .lock()
        .get(&tv)
        .map(|f| f.size.width)
        .filter(|&w| w > 1.0)
        .unwrap_or(400.0);
    darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: r * 24.0 },
        size: darwin_gui::coregraphics::CGSize { width: w, height: 24.0 },
    }
}

pub(in crate::objc) fn table_rect_of_column(
    tv: usize,
    col: isize,
) -> darwin_gui::coregraphics::CGRect {
    let ci = col.max(0) as usize;
    let cols = TABLE_COLUMN_OBJS.lock().get(&tv).cloned().unwrap_or_default();
    let mut x = 0.0f64;
    let mut cw = 120.0f64;
    for (i, &(_, _, _, w)) in cols.iter().enumerate() {
        let eff_w = if w > 1.0 { w } else { 120.0 };
        if i == ci {
            cw = eff_w;
            break;
        }
        x += eff_w;
    }
    let h = WINDOW_FRAMES
        .lock()
        .get(&tv)
        .map(|f| f.size.height)
        .filter(|&h| h > 1.0)
        .unwrap_or(300.0);
    darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint { x, y: 0.0 },
        size: darwin_gui::coregraphics::CGSize { width: cw, height: h },
    }
}

pub(in crate::objc) extern "C" fn objc_table_row_at_point(
    self_obj: *mut c_void,
    _sel: *const c_char,
    pt: darwin_gui::coregraphics::CGPoint,
) -> isize {
    if self_obj.is_null() || !pt.y.is_finite() || pt.y < 0.0 {
        return -1;
    }
    let row = (pt.y / 24.0).floor() as isize;
    let count = TABLE_ROW_COUNT
        .lock()
        .get(&(self_obj as usize))
        .copied()
        .or_else(|| OUTLINE_ROW_ITEMS.lock().get(&(self_obj as usize)).map(|v| v.len()))
        .unwrap_or(0) as isize;
    if row >= 0 && row < count { row } else { -1 }
}

pub(in crate::objc) extern "C" fn objc_table_column_at_point(
    self_obj: *mut c_void,
    _sel: *const c_char,
    pt: darwin_gui::coregraphics::CGPoint,
) -> isize {
    if self_obj.is_null() || !pt.x.is_finite() || pt.x < 0.0 {
        return -1;
    }
    let cols = TABLE_COLUMN_OBJS
        .lock()
        .get(&(self_obj as usize))
        .cloned()
        .unwrap_or_default();
    let mut x = 0.0f64;
    for (i, &(_, _, _, w)) in cols.iter().enumerate() {
        let eff_w = if w > 1.0 { w } else { 120.0 };
        if pt.x >= x && pt.x < x + eff_w {
            return i as isize;
        }
        x += eff_w;
    }
    -1
}

pub(in crate::objc) extern "C" fn objc_outline_indentation_per_level(
    _self_obj: *mut c_void,
    _sel: *const c_char,
) -> f64 {
    16.0
}

// ============================================================================
// NSAffineTransform, NSGradient, NSShadow, NSParagraphStyle, AppKit extended
// ============================================================================

/// `[m11, m12, m21, m22, tX, tY]`
pub(in crate::objc) static AFFINE_TRANSFORMS: crate::StateMap<usize, [f64; 6]> =
    crate::StateMap::new();
pub(in crate::objc) static SHADOW_BLUR_RADIUS: crate::StateMap<usize, f64> =
    crate::StateMap::new();
pub(in crate::objc) static SHADOW_COLOR: crate::StateMap<usize, usize> =
    crate::StateMap::new();
pub(in crate::objc) static PARAGRAPH_ALIGNMENT: crate::StateMap<usize, isize> =
    crate::StateMap::new();
pub(in crate::objc) static PARAGRAPH_LINE_SPACING: crate::StateMap<usize, f64> =
    crate::StateMap::new();
pub(in crate::objc) static SEGMENTED_COUNTS: crate::StateMap<usize, isize> =
    crate::StateMap::new();
pub(in crate::objc) static COLOR_WELL_COLORS: crate::StateMap<usize, usize> =
    crate::StateMap::new();
pub(in crate::objc) static VC_PARENT: crate::StateMap<usize, usize> =
    crate::StateMap::new();

pub(in crate::objc) extern "C" fn objc_affine_transform_point(
    self_obj: *mut c_void,
    _sel: *const c_char,
    pt: darwin_gui::coregraphics::CGPoint,
) -> darwin_gui::coregraphics::CGPoint {
    let m = AFFINE_TRANSFORMS
        .lock()
        .get(&(self_obj as usize))
        .copied()
        .unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    darwin_gui::coregraphics::CGPoint {
        x: m[0] * pt.x + m[2] * pt.y + m[4],
        y: m[1] * pt.x + m[3] * pt.y + m[5],
    }
}

pub(in crate::objc) extern "C" fn objc_shadow_blur_radius(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> f64 {
    SHADOW_BLUR_RADIUS
        .lock()
        .get(&(self_obj as usize))
        .copied()
        .unwrap_or(0.0)
}

pub(in crate::objc) extern "C" fn objc_paragraph_line_spacing(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> f64 {
    PARAGRAPH_LINE_SPACING
        .lock()
        .get(&(self_obj as usize))
        .copied()
        .unwrap_or(0.0)
}
