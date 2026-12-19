use super::*;

pub extern "C" fn ct_font_copy_default_cascade_list(
    font: *const c_void,
    _langs: *const c_void,
) -> *mut c_void {
    let Some(b) = cf_bridge() else {
        return core::ptr::null_mut();
    };
    let sz = ct_font_get_size(font);
    let mut reg = FONT_REGISTRY.lock().unwrap();
    ensure_registry_init(&mut reg);
    let descs: Vec<*const c_void> = reg
        .faces
        .iter()
        .enumerate()
        .take(4)
        .map(|(idx, e)| {
            alloc_desc_for(e.family.clone(), e.style.clone(), sz, e.bold, e.italic, Some(idx))
                as *const c_void
        })
        .collect();
    (b.create_cf_array)(&descs)
}

pub extern "C" fn ct_font_get_glyphs_for_chars(
    font: *const c_void,
    chars: *const u16,
    glyphs: *mut u16,
    count: isize,
) -> u8 {
    if chars.is_null() || glyphs.is_null() || count <= 0 {
        return 0;
    }
    let reg = FONT_REGISTRY.lock().unwrap();
    let ft_face = unsafe { as_ct_font(font) }
        .and_then(|f| f.face_idx)
        .and_then(|i| reg.faces.get(i))
        .map(|e| e.face);

    let mut all_found = true;
    let slice = unsafe { core::slice::from_raw_parts(chars, count as usize) };
    let mut i = 0usize;
    while i < slice.len() {
        let u = slice[i];
        let (codepoint, next_i) = if (0xd800..=0xdbff).contains(&u) && i + 1 < slice.len() {
            let lo = slice[i + 1];
            if (0xdc00..=0xdfff).contains(&lo) {
                let cp = 0x1_0000 + (((u as u32 - 0xd800) << 10) | (lo as u32 - 0xdc00));
                (cp as usize, i + 2)
            } else {
                (u as usize, i + 1)
            }
        } else {
            (u as usize, i + 1)
        };

        let gid = if let (Some(ft), Some(face)) = (ft_api(), ft_face) {
            let g = unsafe { (ft.get_char_index)(face, codepoint) };
            if g == 0 {
                all_found = false;
            }
            g.min(u16::MAX as u32) as u16
        } else {
            u
        };

        unsafe { *glyphs.add(i) = gid };
        if next_i == i + 2 {
            unsafe { *glyphs.add(i + 1) = 0 };
        }
        i = next_i;
    }
    if all_found { 1 } else { 0 }
}

pub extern "C" fn ct_font_get_advances_for_glyphs(
    font: *const c_void,
    _orient: u32,
    glyphs: *const u16,
    advances: *mut CGSize,
    count: isize,
) -> f64 {
    if count <= 0 {
        return 0.0;
    }
    let sz = ct_font_get_size(font);
    let fallback_adv = sz * 0.56;
    let reg = FONT_REGISTRY.lock().unwrap();
    let ft_face = unsafe { as_ct_font(font) }
        .and_then(|f| f.face_idx)
        .and_then(|i| reg.faces.get(i))
        .map(|e| e.face);

    let mut total = 0.0f64;
    if let (Some(ft), Some(face)) = (ft_api(), ft_face) {
        let px = sz.round().max(1.0) as u32;
        unsafe {
            let _ = (ft.set_pixel_sizes)(face, 0, px);
        }
        let mut cache: HashMap<u16, f64> = HashMap::new();
        for i in 0..count as usize {
            let g = if glyphs.is_null() {
                0
            } else {
                unsafe { *glyphs.add(i) }
            };
            let adv = if let Some(&a) = cache.get(&g) {
                a
            } else {
                let a = unsafe {
                    if g != 0 && (ft.load_glyph)(face, g as u32, 0) == 0 {
                        let slot = *((face as *const u8).add(FT_FACE_OFF_GLYPH) as *const *const u8);
                        if !slot.is_null() {
                            let adv_26_6 = *(slot.add(FT_SLOT_OFF_ADVANCE_X) as *const i64);
                            (adv_26_6 as f64) / 64.0
                        } else {
                            fallback_adv
                        }
                    } else if g == 0 {
                        0.0
                    } else {
                        fallback_adv
                    }
                };
                cache.insert(g, a);
                a
            };
            if !advances.is_null() {
                unsafe {
                    *advances.add(i) = CGSize {
                        width: adv,
                        height: 0.0,
                    };
                }
            }
            total += adv;
        }
    } else {
        for i in 0..count as usize {
            if !advances.is_null() {
                unsafe {
                    *advances.add(i) = CGSize {
                        width: fallback_adv,
                        height: 0.0,
                    };
                }
            }
            total += fallback_adv;
        }
    }
    total
}

pub extern "C" fn ct_font_get_bounding_rects_for_glyphs(
    font: *const c_void,
    _orient: u32,
    glyphs: *const u16,
    bounding_rects: *mut CGRect,
    count: isize,
) -> CGRect {
    if count <= 0 {
        return CGRect::default();
    }
    let sz = ct_font_get_size(font);
    let reg = FONT_REGISTRY.lock().unwrap();
    let ft_face = unsafe { as_ct_font(font) }
        .and_then(|f| f.face_idx)
        .and_then(|i| reg.faces.get(i))
        .map(|e| e.face);

    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;

    if let (Some(ft), Some(face)) = (ft_api(), ft_face) {
        let px = sz.round().max(1.0) as u32;
        unsafe {
            let _ = (ft.set_pixel_sizes)(face, 0, px);
        }
        for i in 0..count as usize {
            let g = if glyphs.is_null() {
                0
            } else {
                unsafe { *glyphs.add(i) }
            };
            let rect = unsafe {
                if g != 0 && (ft.load_glyph)(face, g as u32, 0) == 0 {
                    let slot = *((face as *const u8).add(FT_FACE_OFF_GLYPH) as *const *const u8);
                    if !slot.is_null() {
                        let w = *(slot.add(FT_SLOT_OFF_METRICS_WIDTH) as *const i64) as f64 / 64.0;
                        let h = *(slot.add(FT_SLOT_OFF_METRICS_HEIGHT) as *const i64) as f64 / 64.0;
                        let bx =
                            *(slot.add(FT_SLOT_OFF_METRICS_HORI_BX) as *const i64) as f64 / 64.0;
                        let by =
                            *(slot.add(FT_SLOT_OFF_METRICS_HORI_BY) as *const i64) as f64 / 64.0;
                        CGRect {
                            origin: CGPoint { x: bx, y: by - h },
                            size: CGSize {
                                width: w,
                                height: h,
                            },
                        }
                    } else {
                        CGRect::default()
                    }
                } else {
                    CGRect::default()
                }
            };
            if !bounding_rects.is_null() {
                unsafe { *bounding_rects.add(i) = rect };
            }
            min_x = min_x.min(rect.origin.x);
            min_y = min_y.min(rect.origin.y);
            max_x = max_x.max(rect.origin.x + rect.size.width);
            max_y = max_y.max(rect.origin.y + rect.size.height);
        }
    }

    if !min_x.is_finite() {
        return ct_font_get_bbox(font);
    }
    CGRect {
        origin: CGPoint { x: min_x, y: min_y },
        size: CGSize {
            width: (max_x - min_x).max(0.0),
            height: (max_y - min_y).max(0.0),
        },
    }
}

struct CachedGlyphBitmap {
    width: u32,
    rows: u32,
    bitmap_left: i32,
    bitmap_top: i32,
    coverage: Vec<u8>,
}

const GLYPH_CACHE_MAX_ENTRIES: usize = 8192;

fn glyph_bitmap_cache() -> &'static Mutex<HashMap<(usize, u32, u16), Arc<CachedGlyphBitmap>>> {
    static CACHE: OnceLock<Mutex<HashMap<(usize, u32, u16), Arc<CachedGlyphBitmap>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

fn draw_glyphs_for_face(
    face_idx: usize,
    sz: f64,
    glyphs: *const u16,
    positions: *const CGPoint,
    count: usize,
    context: *mut c_void,
) {
    if glyphs.is_null() || positions.is_null() || count == 0 || context.is_null() {
        return;
    }
    let Some(ft) = ft_api() else {
        return;
    };
    let px = sz.round().max(1.0) as u32;
    let cache_mutex = glyph_bitmap_cache();

    for i in 0..count {
        let gid = unsafe { *glyphs.add(i) };
        let pos = unsafe { *positions.add(i) };
        if gid == 0 {
            continue;
        }
        let key = (face_idx, px, gid);
        let cached = {
            let g = cache_mutex.lock().unwrap();
            g.get(&key).cloned()
        };
        let glyph = if let Some(hit) = cached {
            hit
        } else {
            let built = {
                let reg = FONT_REGISTRY.lock().unwrap();
                let Some(ft_face) = reg.faces.get(face_idx).map(|e| e.face) else {
                    return;
                };
                unsafe {
                    let _ = (ft.set_pixel_sizes)(ft_face, 0, px);
                    if (ft.load_glyph)(ft_face, gid as u32, FT_LOAD_RENDER) != 0 {
                        Arc::new(CachedGlyphBitmap {
                            width: 0,
                            rows: 0,
                            bitmap_left: 0,
                            bitmap_top: 0,
                            coverage: Vec::new(),
                        })
                    } else {
                        let slot =
                            *((ft_face as *const u8).add(FT_FACE_OFF_GLYPH) as *const *const u8);
                        if slot.is_null() {
                            Arc::new(CachedGlyphBitmap {
                                width: 0,
                                rows: 0,
                                bitmap_left: 0,
                                bitmap_top: 0,
                                coverage: Vec::new(),
                            })
                        } else {
                            let rows = *(slot.add(FT_SLOT_OFF_BITMAP_ROWS) as *const u32);
                            let width = *(slot.add(FT_SLOT_OFF_BITMAP_WIDTH) as *const u32);
                            let pitch = *(slot.add(FT_SLOT_OFF_BITMAP_PITCH) as *const i32);
                            let buffer = *(slot.add(FT_SLOT_OFF_BITMAP_BUFFER) as *const *const u8);
                            let pixel_mode = *slot.add(FT_SLOT_OFF_BITMAP_PIXEL_MODE);
                            let bitmap_left = *(slot.add(FT_SLOT_OFF_BITMAP_LEFT) as *const i32);
                            let bitmap_top = *(slot.add(FT_SLOT_OFF_BITMAP_TOP) as *const i32);
                            let mut coverage = Vec::new();
                            if !buffer.is_null() && width > 0 && rows > 0 {
                                let w_u = width as usize;
                                let r_u = rows as usize;
                                coverage.resize(w_u * r_u, 0);
                                for row in 0..r_u {
                                    let src_row_off = if pitch >= 0 {
                                        row as isize * pitch as isize
                                    } else {
                                        (r_u as isize - 1 - row as isize) * (-pitch as isize)
                                    };
                                    let src_row = buffer.offset(src_row_off);
                                    let dst_row = &mut coverage[row * w_u..(row + 1) * w_u];
                                    if pixel_mode == 1 {
                                        for col in 0..w_u {
                                            let b = *src_row.add(col >> 3);
                                            dst_row[col] = if (b & (0x80 >> (col & 7))) != 0 {
                                                255
                                            } else {
                                                0
                                            };
                                        }
                                    } else {
                                        core::ptr::copy_nonoverlapping(
                                            src_row,
                                            dst_row.as_mut_ptr(),
                                            w_u,
                                        );
                                    }
                                }
                            }
                            Arc::new(CachedGlyphBitmap {
                                width,
                                rows,
                                bitmap_left,
                                bitmap_top,
                                coverage,
                            })
                        }
                    }
                }
            };
            let mut g = cache_mutex.lock().unwrap();
            if g.len() >= GLYPH_CACHE_MAX_ENTRIES {
                g.clear();
            }
            g.insert(key, Arc::clone(&built));
            built
        };
        if glyph.width > 0 && glyph.rows > 0 && !glyph.coverage.is_empty() {
            draw_glyph_bitmap_to_ctx(
                context,
                pos,
                glyph.coverage.as_ptr(),
                glyph.width,
                glyph.rows,
                glyph.width as i32,
                2,
                glyph.bitmap_left,
                glyph.bitmap_top,
            );
        }
    }
}

pub(crate) fn ct_font_draw_glyphs_from_cg(
    cg_font: *mut c_void,
    size: f64,
    glyphs: *const u16,
    positions: *const CGPoint,
    count: usize,
    context: *mut c_void,
) {
    let eff_size = if size.is_finite() && size > 0.0 {
        size
    } else {
        12.0
    };
    let face_idx = if let Some(gf) = unsafe { as_cg_font(cg_font) } {
        gf.face_idx
    } else if let Some(cf) = unsafe { as_ct_font(cg_font) } {
        cf.face_idx
    } else {
        None
    };
    let resolved = face_idx.or_else(|| {
        let mut reg = FONT_REGISTRY.lock().unwrap();
        match_font_locked(&mut reg, "Helvetica", false, false)
    });
    if let Some(idx) = resolved {
        draw_glyphs_for_face(idx, eff_size, glyphs, positions, count, context);
    }
}

pub extern "C" fn ct_font_draw_glyphs(
    font: *const c_void,
    glyphs: *const u16,
    positions: *const CGPoint,
    count: usize,
    context: *mut c_void,
) {
    if glyphs.is_null() || positions.is_null() || count == 0 || context.is_null() {
        return;
    }
    let sz = ct_font_get_size(font);
    let Some(face_idx) = (unsafe { as_ct_font(font) }).and_then(|f| f.face_idx) else {
        return;
    };
    draw_glyphs_for_face(face_idx, sz, glyphs, positions, count, context);
}

/// Measure pixel advance width of `text` in a host sans-serif UI font at `size_px`.
pub fn measure_text_px(size_px: f64, text: &str) -> i32 {
    if text.is_empty() {
        return 0;
    }
    let mut reg = FONT_REGISTRY.lock().unwrap();
    let ft_face = match_font_locked(&mut reg, "Helvetica", false, false)
        .and_then(|i| reg.faces.get(i))
        .map(|e| e.face);
    let (Some(ft), Some(face)) = (ft_api(), ft_face) else {
        return (text.chars().count() as f64 * size_px * 0.56).round() as i32;
    };
    let px = size_px.round().max(1.0) as u32;
    let mut pen_x_64: i64 = 0;
    unsafe {
        let _ = (ft.set_pixel_sizes)(face, 0, px);
        for ch in text.chars() {
            let gid = (ft.get_char_index)(face, ch as usize);
            if gid != 0 && (ft.load_glyph)(face, gid, 0) == 0 {
                let slot = *((face as *const u8).add(FT_FACE_OFF_GLYPH) as *const *const u8);
                if !slot.is_null() {
                    pen_x_64 += *(slot.add(FT_SLOT_OFF_ADVANCE_X) as *const i64);
                    continue;
                }
            }
            pen_x_64 += ((size_px * 0.56) * 64.0) as i64;
        }
    }
    ((pen_x_64 + 32) >> 6) as i32
}

/// Render `text` into a top-down 32-bit BGRA pixel buffer using FreeType, returning end X.
#[allow(clippy::too_many_arguments)]
pub fn draw_text_bgra(
    buf: &mut [u8],
    width: usize,
    height: usize,
    x: i32,
    baseline_y: i32,
    size_px: f64,
    rgba: [u8; 4],
    text: &str,
) -> i32 {
    if text.is_empty() || width == 0 || height == 0 {
        return x;
    }
    let mut reg = FONT_REGISTRY.lock().unwrap();
    let ft_face = match_font_locked(&mut reg, "Helvetica", false, false)
        .and_then(|i| reg.faces.get(i))
        .map(|e| e.face);
    let (Some(ft), Some(face)) = (ft_api(), ft_face) else {
        return x + (text.chars().count() as f64 * size_px * 0.56).round() as i32;
    };
    let px = size_px.round().max(1.0) as u32;
    let bpr = width * 4;
    let mut pen_x_64: i64 = (x as i64) << 6;
    let [cr, cg, cb, ca] = rgba;

    unsafe {
        let _ = (ft.set_pixel_sizes)(face, 0, px);
        for ch in text.chars() {
            let mut active_face = face;
            let mut gid = (ft.get_char_index)(face, ch as usize);
            if gid == 0 {
                for entry in &reg.faces {
                    if entry.face == face {
                        continue;
                    }
                    let alt_gid = (ft.get_char_index)(entry.face, ch as usize);
                    if alt_gid != 0 {
                        let _ = (ft.set_pixel_sizes)(entry.face, 0, px);
                        active_face = entry.face;
                        gid = alt_gid;
                        break;
                    }
                }
            }
            if gid == 0 || (ft.load_glyph)(active_face, gid, FT_LOAD_RENDER) != 0 {
                pen_x_64 += ((size_px * 0.56) * 64.0) as i64;
                continue;
            }
            let slot = *((active_face as *const u8).add(FT_FACE_OFF_GLYPH) as *const *const u8);
            if slot.is_null() {
                continue;
            }
            let adv_x = *(slot.add(FT_SLOT_OFF_ADVANCE_X) as *const i64);
            let rows = *(slot.add(FT_SLOT_OFF_BITMAP_ROWS) as *const u32);
            let bm_w = *(slot.add(FT_SLOT_OFF_BITMAP_WIDTH) as *const u32);
            let pitch = *(slot.add(FT_SLOT_OFF_BITMAP_PITCH) as *const i32);
            let bitmap_buf = *(slot.add(FT_SLOT_OFF_BITMAP_BUFFER) as *const *const u8);
            let pixel_mode = *slot.add(FT_SLOT_OFF_BITMAP_PIXEL_MODE);
            let bitmap_left = *(slot.add(FT_SLOT_OFF_BITMAP_LEFT) as *const i32);
            let bitmap_top = *(slot.add(FT_SLOT_OFF_BITMAP_TOP) as *const i32);

            if !bitmap_buf.is_null() && rows > 0 && bm_w > 0 {
                let gx0 = ((pen_x_64 + 32) >> 6) as i32 + bitmap_left;
                let gy0 = baseline_y - bitmap_top;
                for row in 0..rows as i32 {
                    let py = gy0 + row;
                    if py < 0 || py >= height as i32 {
                        continue;
                    }
                    let src_row = if pitch >= 0 {
                        bitmap_buf.add((row as usize) * (pitch as usize))
                    } else {
                        let abs_p = (-pitch) as usize;
                        bitmap_buf.add(((rows as i32 - 1 - row) as usize) * abs_p)
                    };
                    for col in 0..bm_w as i32 {
                        let px_x = gx0 + col;
                        if px_x < 0 || px_x >= width as i32 {
                            continue;
                        }
                        let cov = if pixel_mode == 1 {
                            let byte = *src_row.add((col >> 3) as usize);
                            if (byte & (0x80 >> (col & 7))) != 0 {
                                255u8
                            } else {
                                0u8
                            }
                        } else {
                            *src_row.add(col as usize)
                        };
                        if cov == 0 {
                            continue;
                        }
                        let a = ((cov as u32) * (ca as u32) + 127) / 255;
                        if a == 0 {
                            continue;
                        }
                        let inv = 255 - a;
                        let off = (py as usize) * bpr + (px_x as usize) * 4;
                        if off + 4 <= buf.len() {
                            buf[off] = ((cb as u32 * a + buf[off] as u32 * inv + 127) / 255) as u8;
                            buf[off + 1] =
                                ((cg as u32 * a + buf[off + 1] as u32 * inv + 127) / 255) as u8;
                            buf[off + 2] =
                                ((cr as u32 * a + buf[off + 2] as u32 * inv + 127) / 255) as u8;
                            buf[off + 3] = 255;
                        }
                    }
                }
            }
            pen_x_64 += adv_x;
        }
    }
    ((pen_x_64 + 32) >> 6) as i32
}

pub(super) struct PathBuilder {
    pub(super) elems: Vec<(i32, [CGPoint; 3])>,
    pub(super) scale: f64,
    pub(super) t: Option<crate::coregraphics::CGAffineTransform>,
    pub(super) open: bool,
}

impl PathBuilder {
    pub(super) fn pt(&self, v: *const FtVector) -> CGPoint {
        let (vx, vy) = unsafe { ((*v).x as f64 * self.scale, (*v).y as f64 * self.scale) };
        match self.t {
            Some(t) => CGPoint {
                x: t.a * vx + t.c * vy + t.tx,
                y: t.b * vx + t.d * vy + t.ty,
            },
            None => CGPoint { x: vx, y: vy },
        }
    }
    pub(super) fn close_if_open(&mut self) {
        if self.open {
            self.elems.push((4, [CGPoint::default(); 3]));
            self.open = false;
        }
    }
}

pub(super) extern "C" fn ft_outline_move_to(to: *const FtVector, user: *mut c_void) -> c_int {
    let b = unsafe { &mut *(user as *mut PathBuilder) };
    b.close_if_open();
    let p = b.pt(to);
    b.elems.push((0, [p, CGPoint::default(), CGPoint::default()]));
    b.open = true;
    0
}

pub(super) extern "C" fn ft_outline_line_to(to: *const FtVector, user: *mut c_void) -> c_int {
    let b = unsafe { &mut *(user as *mut PathBuilder) };
    let p = b.pt(to);
    b.elems.push((1, [p, CGPoint::default(), CGPoint::default()]));
    0
}

pub(super) extern "C" fn ft_outline_conic_to(
    ctrl: *const FtVector,
    to: *const FtVector,
    user: *mut c_void,
) -> c_int {
    let b = unsafe { &mut *(user as *mut PathBuilder) };
    let (c, p) = (b.pt(ctrl), b.pt(to));
    b.elems.push((2, [c, p, CGPoint::default()]));
    0
}

pub(super) extern "C" fn ft_outline_cubic_to(
    c1: *const FtVector,
    c2: *const FtVector,
    to: *const FtVector,
    user: *mut c_void,
) -> c_int {
    let b = unsafe { &mut *(user as *mut PathBuilder) };
    let (a, c, p) = (b.pt(c1), b.pt(c2), b.pt(to));
    b.elems.push((3, [a, c, p]));
    0
}

pub extern "C" fn ct_font_create_path_for_glyph(
    font: *const c_void,
    glyph: u16,
    transform: *const crate::coregraphics::CGAffineTransform,
) -> *mut c_void {
    let sz = ct_font_get_size(font);
    let reg = FONT_REGISTRY.lock().unwrap();
    let Some(face) = unsafe { as_ct_font(font) }
        .and_then(|f| f.face_idx)
        .and_then(|i| reg.faces.get(i))
        .map(|e| e.face)
    else {
        return core::ptr::null_mut();
    };
    let Some(ft) = ft_api() else {
        return core::ptr::null_mut();
    };
    let Some(decompose) = ft.outline_decompose else {
        return core::ptr::null_mut();
    };
    unsafe {
        let upem = *((face as *const u8).add(FT_FACE_OFF_UNITS_PER_EM) as *const u16);
        let scale = sz / f64::from(upem.max(1));
        if (ft.load_glyph)(face, u32::from(glyph), FT_LOAD_NO_SCALE | FT_LOAD_NO_BITMAP) != 0 {
            return crate::coregraphics::cg_path_from_elements(Vec::new());
        }
        let slot = *((face as *const u8).add(FT_FACE_OFF_GLYPH) as *const *mut u8);
        if slot.is_null()
            || *(slot.add(FT_SLOT_OFF_FORMAT) as *const u32) != FT_GLYPH_FORMAT_OUTLINE
        {
            return crate::coregraphics::cg_path_from_elements(Vec::new());
        }
        let mut builder = PathBuilder {
            elems: Vec::new(),
            scale,
            t: if transform.is_null() { None } else { Some(*transform) },
            open: false,
        };
        let funcs = FtOutlineFuncs {
            move_to: ft_outline_move_to,
            line_to: ft_outline_line_to,
            conic_to: ft_outline_conic_to,
            cubic_to: ft_outline_cubic_to,
            shift: 0,
            delta: 0,
        };
        let _ = decompose(
            slot.add(FT_SLOT_OFF_OUTLINE) as *mut c_void,
            &raw const funcs,
            (&raw mut builder) as *mut c_void,
        );
        builder.close_if_open();
        crate::coregraphics::cg_path_from_elements(builder.elems)
    }
}

pub extern "C" fn ct_return_null() -> *mut c_void {
    core::ptr::null_mut()
}

pub extern "C" fn ct_get_core_text_version() -> u32 {
    0x000D_0000
}

pub extern "C" fn ct_font_get_type_id() -> u64 {
    0x4354_466e
}

pub extern "C" fn ct_font_descriptor_get_type_id() -> u64 {
    0x4354_4473
}

pub extern "C" fn ct_run_get_type_id() -> u64 {
    0x4354_526e
}

pub extern "C" fn ct_font_get_glyph_count(_font: *const c_void) -> isize {
    256
}

pub extern "C" fn ct_font_descriptor_is_system_ui_font(_desc: *const c_void) -> u8 {
    0
}

pub extern "C" fn ct_font_copy_localized_name(
    font: *const c_void,
    _name_key: *const c_void,
    actual_lang: *mut *const c_void,
) -> *mut c_void {
    if !actual_lang.is_null() {
        unsafe { *actual_lang = core::ptr::null() };
    }
    ct_font_copy_family_name(font)
}

pub extern "C" fn ct_font_create_copy_with_attributes(
    font: *const c_void,
    size: f64,
    _matrix: *const c_void,
    _attrs: *const c_void,
) -> *mut c_void {
    if let Some(f) = unsafe { as_ct_font(font) } {
        let sz = if size > 0.0 && size.is_finite() {
            size
        } else {
            f.size
        };
        return alloc_font_for(&f.family, sz, f.bold, f.italic, f.face_idx);
    }
    alloc_font_for("Helvetica", size, false, false, None)
}

pub extern "C" fn ct_font_create_copy_with_symbolic_traits(
    font: *const c_void,
    size: f64,
    _matrix: *const c_void,
    sym_trait_value: u32,
    sym_trait_mask: u32,
) -> *mut c_void {
    if let Some(f) = unsafe { as_ct_font(font) } {
        let sz = if size > 0.0 && size.is_finite() {
            size
        } else {
            f.size
        };
        let italic = if (sym_trait_mask & 1) != 0 {
            (sym_trait_value & 1) != 0
        } else {
            f.italic
        };
        let bold = if (sym_trait_mask & 2) != 0 {
            (sym_trait_value & 2) != 0
        } else {
            f.bold
        };
        return alloc_font_for(&f.family, sz, bold, italic, None);
    }
    alloc_font_for(
        "Helvetica",
        size,
        (sym_trait_value & sym_trait_mask & 2) != 0,
        (sym_trait_value & sym_trait_mask & 1) != 0,
        None,
    )
}

pub extern "C" fn ct_font_create_for_string(
    current_font: *const c_void,
    _string: *const c_void,
    _range_loc: isize,
    _range_len: isize,
) -> *mut c_void {
    ct_font_create_copy_with_attributes(current_font, 0.0, core::ptr::null(), core::ptr::null())
}
