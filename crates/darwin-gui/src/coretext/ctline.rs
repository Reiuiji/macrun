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
    pub(super) advances: Vec<CGSize>,
    pub(super) font: *mut c_void,
    pub(super) fg_rgba: Option<[f64; 4]>,
    pub(super) fg_cg_color: *mut c_void,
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
    let mut advances = Vec::new();
    let mut width = 0.0f64;

    if !chars.is_empty() {
        glyphs.resize(chars.len(), 0);
        let _ = ct_font_get_glyphs_for_chars(
            font,
            chars.as_ptr(),
            glyphs.as_mut_ptr(),
            chars.len() as isize,
        );
        advances = vec![CGSize::default(); chars.len()];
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

    let fg_cg_color = fg_rgba
        .map(|[r, g, b, a]| crate::coregraphics::cg_color_create_generic_rgb(r, g, b, a))
        .unwrap_or(core::ptr::null_mut());
    Box::into_raw(Box::new(CtLineObj {
        magic: CT_LINE_MAGIC,
        text,
        glyphs,
        positions,
        advances,
        font,
        fg_rgba,
        fg_cg_color,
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

// ============================================================================
// Multi-Line `CTFramesetter` & `CTFrame` Rich Text Layout
// ============================================================================

const CT_FRAMESETTER_MAGIC: u64 = 0x4354_4653_4554_315f;
const CT_FRAME_MAGIC: u64 = 0x4354_4652_414d_4531;

pub(super) struct CtFramesetterObj {
    magic: u64,
    text: String,
    font: *mut c_void,
    fg_rgba: Option<[f64; 4]>,
    ascent: f64,
    descent: f64,
    leading: f64,
}

pub(super) struct CtFrameObj {
    magic: u64,
    lines: Vec<*mut c_void>,
    origins: Vec<CGPoint>,
    bounds: CGRect,
}

unsafe fn as_ct_framesetter<'a>(p: *const c_void) -> Option<&'a CtFramesetterObj> {
    if !valid_ptr(p) {
        return None;
    }
    let o = unsafe { &*(p as *const CtFramesetterObj) };
    if o.magic == CT_FRAMESETTER_MAGIC {
        Some(o)
    } else {
        None
    }
}

unsafe fn as_ct_frame<'a>(p: *const c_void) -> Option<&'a CtFrameObj> {
    if !valid_ptr(p) {
        return None;
    }
    let o = unsafe { &*(p as *const CtFrameObj) };
    if o.magic == CT_FRAME_MAGIC {
        Some(o)
    } else {
        None
    }
}

fn build_ct_line_from_parts(
    text: String,
    font: *mut c_void,
    fg_rgba: Option<[f64; 4]>,
    ascent: f64,
    descent: f64,
    leading: f64,
) -> *mut c_void {
    let chars: Vec<u16> = text.encode_utf16().collect();
    let mut glyphs = Vec::new();
    let mut positions = Vec::new();
    let mut advances = Vec::new();
    let mut width = 0.0f64;
    if !chars.is_empty() {
        glyphs.resize(chars.len(), 0);
        let _ = ct_font_get_glyphs_for_chars(
            font,
            chars.as_ptr(),
            glyphs.as_mut_ptr(),
            chars.len() as isize,
        );
        advances = vec![CGSize::default(); chars.len()];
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
    let fg_cg_color = fg_rgba
        .map(|[r, g, b, a]| crate::coregraphics::cg_color_create_generic_rgb(r, g, b, a))
        .unwrap_or(core::ptr::null_mut());
    Box::into_raw(Box::new(CtLineObj {
        magic: CT_LINE_MAGIC,
        text,
        glyphs,
        positions,
        advances,
        font,
        fg_rgba,
        fg_cg_color,
        width,
        ascent,
        descent,
        leading,
    })) as *mut c_void
}

fn measure_run_width(text: &str, font: *mut c_void) -> f64 {
    let chars: Vec<u16> = text.encode_utf16().collect();
    if chars.is_empty() {
        return 0.0;
    }
    let mut glyphs = vec![0u16; chars.len()];
    let _ = ct_font_get_glyphs_for_chars(
        font,
        chars.as_ptr(),
        glyphs.as_mut_ptr(),
        chars.len() as isize,
    );
    let mut advances = vec![CGSize::default(); chars.len()];
    ct_font_get_advances_for_glyphs(
        font,
        0,
        glyphs.as_ptr(),
        advances.as_mut_ptr(),
        chars.len() as isize,
    )
}

fn wrap_paragraphs(text: &str, font: *mut c_void, max_width: f64) -> Vec<String> {
    let unlimited = !max_width.is_finite() || max_width <= 0.0 || max_width > 1e6;
    let mut lines = Vec::new();
    for para in text.split('\n') {
        if para.is_empty() {
            lines.push(String::new());
            continue;
        }
        if unlimited || measure_run_width(para, font) <= max_width {
            lines.push(para.to_string());
            continue;
        }
        let mut cur = String::new();
        for word in para.split_whitespace() {
            if cur.is_empty() {
                cur.push_str(word);
            } else {
                let cand = format!("{cur} {word}");
                if measure_run_width(&cand, font) <= max_width {
                    cur = cand;
                } else {
                    lines.push(cur);
                    cur = word.to_string();
                }
            }
        }
        if !cur.is_empty() {
            lines.push(cur);
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

pub extern "C" fn ct_framesetter_create_with_attr_str(attr_str: *const c_void) -> *mut c_void {
    let (text_opt, font_opt, fg_rgba) = cf_attr_bridge()
        .and_then(|b| (b.read_attr_string)(attr_str))
        .unwrap_or((None, None, None));
    let text = text_opt
        .or_else(|| cf_bridge().and_then(|b| (b.read_cf_string)(attr_str)))
        .unwrap_or_default();
    let font = if let Some(f) = font_opt.and_then(|fp| unsafe { as_ct_font(fp) }) {
        alloc_font_for(&f.family, f.size, f.bold, f.italic, f.face_idx)
    } else {
        alloc_font_for("Adwaita Sans", 13.0, false, false, None)
    };
    let (ascent, descent, leading) = face_vertical_metrics(font);
    Box::into_raw(Box::new(CtFramesetterObj {
        magic: CT_FRAMESETTER_MAGIC,
        text,
        font,
        fg_rgba,
        ascent,
        descent,
        leading,
    })) as *mut c_void
}

pub extern "C" fn ct_framesetter_suggest_frame_size(
    framesetter: *const c_void,
    range: CFRangeCt,
    _frame_attrs: *const c_void,
    constraints: CGSize,
    fit_range: *mut CFRangeCt,
) -> CGSize {
    let Some(fs) = (unsafe { as_ct_framesetter(framesetter) }) else {
        return CGSize::default();
    };
    let slice = slice_cf_range(&fs.text, range);
    let wrapped = wrap_paragraphs(slice, fs.font, constraints.width);
    let font_sz = ct_font_get_size(fs.font);
    let line_h = (fs.ascent + fs.descent + fs.leading).max(font_sz * 1.2).max(14.0);
    let mut max_w = 0.0f64;
    let mut used_lines = 0usize;
    let max_h = if constraints.height > 0.0 && constraints.height.is_finite() {
        constraints.height
    } else {
        f64::INFINITY
    };
    for ln in &wrapped {
        if ((used_lines + 1) as f64) * line_h > max_h && used_lines > 0 {
            break;
        }
        max_w = max_w.max(measure_run_width(ln, fs.font));
        used_lines += 1;
    }
    if !fit_range.is_null() {
        unsafe {
            *fit_range = CFRangeCt {
                location: range.location.max(0),
                length: slice.encode_utf16().count() as isize,
            };
        }
    }
    CGSize {
        width: if constraints.width > 0.0 && constraints.width.is_finite() {
            max_w.min(constraints.width)
        } else {
            max_w
        },
        height: (used_lines.max(1) as f64) * line_h,
    }
}

fn slice_cf_range(text: &str, range: CFRangeCt) -> &str {
    if range.length <= 0 && range.location <= 0 {
        return text;
    }
    let start = (range.location.max(0) as usize).min(text.len());
    if range.length <= 0 {
        &text[start..]
    } else {
        let end = (start + range.length as usize).min(text.len());
        &text[start..end]
    }
}

pub extern "C" fn ct_framesetter_create_frame(
    framesetter: *const c_void,
    range: CFRangeCt,
    path: *const c_void,
    _frame_attrs: *const c_void,
) -> *mut c_void {
    let Some(fs) = (unsafe { as_ct_framesetter(framesetter) }) else {
        return core::ptr::null_mut();
    };
    let bounds = crate::coregraphics::cg_path_bounding_rect(path).unwrap_or(CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: CGSize {
            width: 400.0,
            height: 400.0,
        },
    });
    let slice = slice_cf_range(&fs.text, range);
    let wrapped = wrap_paragraphs(slice, fs.font, bounds.size.width);
    let font_sz = ct_font_get_size(fs.font);
    let line_h = (fs.ascent + fs.descent + fs.leading).max(font_sz * 1.2).max(14.0);
    let mut lines = Vec::new();
    let mut origins = Vec::new();
    let mut y = bounds.size.height - (fs.ascent + (line_h - (fs.ascent + fs.descent)) * 0.5);
    for ln in wrapped {
        if y < -fs.descent && !lines.is_empty() {
            break;
        }
        let line_ptr = build_ct_line_from_parts(
            ln,
            fs.font,
            fs.fg_rgba,
            fs.ascent,
            fs.descent,
            fs.leading,
        );
        lines.push(line_ptr);
        origins.push(CGPoint { x: 0.0, y });
        y -= line_h;
    }
    Box::into_raw(Box::new(CtFrameObj {
        magic: CT_FRAME_MAGIC,
        lines,
        origins,
        bounds,
    })) as *mut c_void
}

pub extern "C" fn ct_frame_get_lines(frame: *const c_void) -> *mut c_void {
    let Some(fr) = (unsafe { as_ct_frame(frame) }) else {
        return core::ptr::null_mut();
    };
    let ptrs: Vec<*const c_void> = fr.lines.iter().map(|&p| p as *const c_void).collect();
    if let Some(b) = cf_bridge() {
        (b.create_cf_array)(&ptrs)
    } else {
        core::ptr::null_mut()
    }
}

pub extern "C" fn ct_frame_get_line_origins(
    frame: *const c_void,
    range: CFRangeCt,
    origins: *mut crate::coregraphics::CGPoint,
) {
    if origins.is_null() {
        return;
    }
    let Some(fr) = (unsafe { as_ct_frame(frame) }) else {
        return;
    };
    let start = range.location.max(0) as usize;
    let count = if range.length <= 0 {
        fr.origins.len().saturating_sub(start)
    } else {
        (range.length as usize).min(fr.origins.len().saturating_sub(start))
    };
    for i in 0..count {
        unsafe {
            *origins.add(i) = fr.origins[start + i];
        }
    }
}

pub extern "C" fn ct_frame_draw(frame: *const c_void, context: *mut c_void) {
    let Some(fr) = (unsafe { as_ct_frame(frame) }) else {
        return;
    };
    if context.is_null() {
        return;
    }
    cg_context_save_gstate(context);
    for (&line, &org) in fr.lines.iter().zip(fr.origins.iter()) {
        crate::coregraphics::cg_context_set_text_position(
            context,
            fr.bounds.origin.x + org.x,
            fr.bounds.origin.y + org.y,
        );
        ct_line_draw(line, context);
    }
    cg_context_restore_gstate(context);
}

#[inline]
fn resolve_run_range(total: usize, range: CFRangeCt) -> (usize, usize) {
    let start = range.location.max(0) as usize;
    if start >= total {
        return (total, total);
    }
    let end = if range.length <= 0 {
        total
    } else {
        start.saturating_add(range.length as usize).min(total)
    };
    (start, end)
}

pub extern "C" fn ct_line_get_glyph_runs(line: *const c_void) -> *mut c_void {
    if let Some(l) = unsafe { as_ct_line(line) } {
        let Some(b) = cf_bridge() else {
            return core::ptr::null_mut();
        };
        if l.glyphs.is_empty() {
            return (b.create_cf_array)(&[]);
        }
        return (b.create_cf_array)(&[line]);
    }
    ct_frame_get_lines(line)
}

pub extern "C" fn ct_line_get_string_range(line: *const c_void) -> CFRangeCt {
    let Some(l) = (unsafe { as_ct_line(line) }) else {
        return CFRangeCt { location: 0, length: 0 };
    };
    CFRangeCt {
        location: 0,
        length: l.text.encode_utf16().count() as isize,
    }
}

pub extern "C" fn ct_run_get_glyph_count(run: *const c_void) -> isize {
    unsafe { as_ct_line(run) }
        .map(|l| l.glyphs.len() as isize)
        .unwrap_or(0)
}

pub extern "C" fn ct_run_get_glyphs_ptr(run: *const c_void) -> *const u16 {
    let Some(l) = (unsafe { as_ct_line(run) }) else {
        return core::ptr::null();
    };
    if l.glyphs.is_empty() {
        core::ptr::null()
    } else {
        l.glyphs.as_ptr()
    }
}

pub extern "C" fn ct_run_get_glyphs(run: *const c_void, range: CFRangeCt, buffer: *mut u16) {
    if buffer.is_null() {
        return;
    }
    let Some(l) = (unsafe { as_ct_line(run) }) else {
        return;
    };
    let (start, end) = resolve_run_range(l.glyphs.len(), range);
    if end > start {
        unsafe {
            core::ptr::copy_nonoverlapping(l.glyphs[start..end].as_ptr(), buffer, end - start);
        }
    }
}

pub extern "C" fn ct_run_get_positions_ptr(run: *const c_void) -> *const CGPoint {
    let Some(l) = (unsafe { as_ct_line(run) }) else {
        return core::ptr::null();
    };
    if l.positions.is_empty() {
        core::ptr::null()
    } else {
        l.positions.as_ptr()
    }
}

pub extern "C" fn ct_run_get_positions(run: *const c_void, range: CFRangeCt, buffer: *mut CGPoint) {
    if buffer.is_null() {
        return;
    }
    let Some(l) = (unsafe { as_ct_line(run) }) else {
        return;
    };
    let (start, end) = resolve_run_range(l.positions.len(), range);
    if end > start {
        unsafe {
            core::ptr::copy_nonoverlapping(l.positions[start..end].as_ptr(), buffer, end - start);
        }
    }
}

pub extern "C" fn ct_run_get_advances_ptr(run: *const c_void) -> *const CGSize {
    let Some(l) = (unsafe { as_ct_line(run) }) else {
        return core::ptr::null();
    };
    if l.advances.is_empty() {
        core::ptr::null()
    } else {
        l.advances.as_ptr()
    }
}

pub extern "C" fn ct_run_get_advances(run: *const c_void, range: CFRangeCt, buffer: *mut CGSize) {
    if buffer.is_null() {
        return;
    }
    let Some(l) = (unsafe { as_ct_line(run) }) else {
        return;
    };
    let (start, end) = resolve_run_range(l.advances.len(), range);
    if end > start {
        unsafe {
            core::ptr::copy_nonoverlapping(l.advances[start..end].as_ptr(), buffer, end - start);
        }
    }
}

pub extern "C" fn ct_run_get_string_range(run: *const c_void) -> CFRangeCt {
    ct_line_get_string_range(run)
}

pub extern "C" fn ct_run_get_typographic_bounds(
    run: *const c_void,
    range: CFRangeCt,
    ascent: *mut f64,
    descent: *mut f64,
    leading: *mut f64,
) -> f64 {
    let Some(l) = (unsafe { as_ct_line(run) }) else {
        if !ascent.is_null() {
            unsafe { *ascent = 11.0 };
        }
        if !descent.is_null() {
            unsafe { *descent = 3.0 };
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
    let (start, end) = resolve_run_range(l.advances.len(), range);
    l.advances[start..end].iter().map(|a| a.width).sum()
}

pub extern "C" fn ct_run_draw(run: *const c_void, ctx: *mut c_void, range: CFRangeCt) {
    let Some(l) = (unsafe { as_ct_line(run) }) else {
        return;
    };
    if ctx.is_null() || l.glyphs.is_empty() {
        return;
    }
    let (start, end) = resolve_run_range(l.glyphs.len(), range);
    if end <= start {
        return;
    }
    if let Some([r, g, b, a]) = l.fg_rgba {
        cg_context_save_gstate(ctx);
        cg_context_set_rgb_fill_color(ctx, r, g, b, a);
    }
    ct_font_draw_glyphs(
        l.font,
        l.glyphs[start..end].as_ptr(),
        l.positions[start..end].as_ptr(),
        end - start,
        ctx,
    );
    if l.fg_rgba.is_some() {
        cg_context_restore_gstate(ctx);
    }
}

pub extern "C" fn ct_run_get_attributes(run: *const c_void) -> *mut c_void {
    let Some(l) = (unsafe { as_ct_line(run) }) else {
        return core::ptr::null_mut();
    };
    let Some(b) = cf_bridge() else {
        return core::ptr::null_mut();
    };
    let mut pairs: Vec<(*const c_void, *const c_void)> = Vec::with_capacity(3);
    let font_key = (b.create_cf_string)("NSFont");
    pairs.push((font_key as *const c_void, l.font as *const c_void));
    if !l.fg_cg_color.is_null() {
        let ct_fg_key = (b.create_cf_string)("CTForegroundColor");
        pairs.push((ct_fg_key as *const c_void, l.fg_cg_color as *const c_void));
        let ns_fg_key = (b.create_cf_string)("NSColor");
        pairs.push((ns_fg_key as *const c_void, l.fg_cg_color as *const c_void));
    }
    (b.create_cf_dict)(&pairs)
}
