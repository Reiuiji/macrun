use super::*;

// ============================================================================
// CTLine (`CFAttributedStringRef` shaping, metrics, and rasterization)
// ============================================================================

pub(super) const CT_LINE_MAGIC: u64 = 0x4354_4c49_4e45_315f;

pub(super) struct CtLineObj {
    pub(super) magic: u64,
    pub(super) text: String,
    pub(super) glyphs: Vec<u16>,
    pub(super) positions: Vec<CGPoint>,
    pub(super) font: *mut c_void,
    pub(super) fg_rgba: Option<[f64; 4]>,
    pub(super) width: f64,
    pub(super) ascent: f64,
    pub(super) descent: f64,
    pub(super) leading: f64,
}

pub(super) unsafe fn as_ct_line<'a>(p: *const c_void) -> Option<&'a CtLineObj> {
    if !valid_ptr(p) {
        return None;
    }
    let o = unsafe { &*(p as *const CtLineObj) };
    if o.magic == CT_LINE_MAGIC {
        Some(o)
    } else {
        None
    }
}

pub extern "C" fn ct_line_get_type_id() -> u64 {
    0x4354_4c6e
}

pub extern "C" fn ct_line_create_with_attributed_string(attr_string: *const c_void) -> *mut c_void {
    let (text_opt, font_opt, fg_rgba) = cf_attr_bridge()
        .and_then(|b| (b.read_attr_string)(attr_string))
        .unwrap_or((None, None, None));
    let text = text_opt
        .or_else(|| cf_bridge().and_then(|b| (b.read_cf_string)(attr_string)))
        .unwrap_or_default();

    let font = if let Some(f) = font_opt.and_then(|fp| unsafe { as_ct_font(fp) }) {
        alloc_font_for(&f.family, f.size, f.bold, f.italic, f.face_idx)
    } else {
        alloc_font_for("Adwaita Sans", 13.0, false, false, None)
    };

    let (ascent, descent, leading) = face_vertical_metrics(font);
    let chars: Vec<u16> = text.encode_utf16().collect();
    let mut glyphs = Vec::new();
    let mut positions = Vec::new();
    let mut width = 0.0f64;

    if !chars.is_empty() {
        glyphs.resize(chars.len(), 0);
        let _ = ct_font_get_glyphs_for_chars(
            font,
            chars.as_ptr(),
            glyphs.as_mut_ptr(),
            chars.len() as isize,
        );
        let mut advances = vec![CGSize::default(); chars.len()];
        width = ct_font_get_advances_for_glyphs(
            font,
            0,
            glyphs.as_ptr(),
            advances.as_mut_ptr(),
            chars.len() as isize,
        );
        positions.reserve(chars.len());
        let mut pen_x = 0.0f64;
        for adv in &advances {
            positions.push(CGPoint { x: pen_x, y: 0.0 });
            pen_x += adv.width;
        }
    }

    Box::into_raw(Box::new(CtLineObj {
        magic: CT_LINE_MAGIC,
        text,
        glyphs,
        positions,
        font,
        fg_rgba,
        width,
        ascent,
        descent,
        leading,
    })) as *mut c_void
}

pub extern "C" fn ct_line_draw(line: *const c_void, context: *mut c_void) {
    let Some(l) = (unsafe { as_ct_line(line) }) else {
        return;
    };
    if context.is_null() || l.glyphs.is_empty() {
        return;
    }
    if let Some([r, g, b, a]) = l.fg_rgba {
        cg_context_save_gstate(context);
        cg_context_set_rgb_fill_color(context, r, g, b, a);
    }
    ct_font_draw_glyphs(
        l.font,
        l.glyphs.as_ptr(),
        l.positions.as_ptr(),
        l.glyphs.len(),
        context,
    );
    if l.fg_rgba.is_some() {
        cg_context_restore_gstate(context);
    }
    advance_text_position(context, l.width);
}

pub extern "C" fn ct_line_get_typographic_bounds(
    line: *const c_void,
    ascent: *mut f64,
    descent: *mut f64,
    leading: *mut f64,
) -> f64 {
    let Some(l) = (unsafe { as_ct_line(line) }) else {
        if !ascent.is_null() {
            unsafe { *ascent = 0.0 };
        }
        if !descent.is_null() {
            unsafe { *descent = 0.0 };
        }
        if !leading.is_null() {
            unsafe { *leading = 0.0 };
        }
        return 0.0;
    };
    if !ascent.is_null() {
        unsafe { *ascent = l.ascent };
    }
    if !descent.is_null() {
        unsafe { *descent = l.descent };
    }
    if !leading.is_null() {
        unsafe { *leading = l.leading };
    }
    l.width
}

pub extern "C" fn ct_line_get_bounds_with_options(
    line: *const c_void,
    _options: usize,
) -> CGRect {
    let Some(l) = (unsafe { as_ct_line(line) }) else {
        return CGRect::default();
    };
    if l.text.is_empty() {
        return CGRect::default();
    }
    CGRect {
        origin: CGPoint {
            x: 0.0,
            y: -l.descent,
        },
        size: CGSize {
            width: l.width,
            height: l.ascent + l.descent,
        },
    }
}
