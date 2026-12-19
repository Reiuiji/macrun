use super::*;

// ============================================================================
// CTFont, CTFontDescriptor, CGFont Objects
// ============================================================================

pub(super) const CT_FONT_MAGIC: u64 = 0x4354_464f_4e54_315f;
pub(super) const CT_DESC_MAGIC: u64 = 0x4354_4445_5343_315f;
pub(super) const CG_FONT_MAGIC: u64 = 0x4347_464f_4e54_315f;

#[inline]
pub(super) fn valid_ptr(ptr: *const c_void) -> bool {
    let a = ptr as usize;
    a >= 0x10000 && a < 0x0000_7fff_ffff_ffff && (a & 7) == 0
}

pub(super) struct CGFontObj {
    pub(super) magic: u64,
    pub(super) face_idx: Option<usize>,
    pub(super) family: String,
    pub(super) _ps_name: String,
}

pub(super) struct CtDescObj {
    pub(super) magic: u64,
    pub(super) family: String,
    pub(super) style: String,
    pub(super) size: f64,
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) face_idx: Option<usize>,
}

pub(super) static NSFONT_CLASS_PTR: OnceLock<usize> = OnceLock::new();

pub fn set_nsfont_class(cls: *const c_void) {
    if !cls.is_null() {
        let _ = NSFONT_CLASS_PTR.set(cls as usize);
    }
}

#[repr(C)]
pub(super) struct CtFontObj {
    pub(super) isa: usize,
    pub(super) magic: u64,
    pub(super) size: f64,
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) family: String,
    pub(super) style: String,
    pub(super) ps_name: String,
    pub(super) face_idx: Option<usize>,
}

pub(super) unsafe fn as_cg_font<'a>(p: *const c_void) -> Option<&'a CGFontObj> {
    if !valid_ptr(p) {
        return None;
    }
    let o = unsafe { &*(p as *const CGFontObj) };
    if o.magic == CG_FONT_MAGIC {
        Some(o)
    } else {
        None
    }
}

pub(super) unsafe fn as_ct_desc<'a>(p: *const c_void) -> Option<&'a CtDescObj> {
    if !valid_ptr(p) {
        return None;
    }
    let o = unsafe { &*(p as *const CtDescObj) };
    if o.magic == CT_DESC_MAGIC {
        Some(o)
    } else {
        None
    }
}

pub(super) unsafe fn as_ct_font<'a>(p: *const c_void) -> Option<&'a CtFontObj> {
    if !valid_ptr(p) {
        return None;
    }
    let o = unsafe { &*(p as *const CtFontObj) };
    if o.magic == CT_FONT_MAGIC {
        Some(o)
    } else {
        None
    }
}

pub(super) fn alloc_font_for(
    requested_name: &str,
    size: f64,
    want_bold: bool,
    want_italic: bool,
    forced_idx: Option<usize>,
) -> *mut c_void {
    let sz = if size > 0.0 && size.is_finite() {
        size
    } else {
        13.0
    };
    let mut reg = FONT_REGISTRY.lock().unwrap();
    let idx = forced_idx.or_else(|| match_font_locked(&mut reg, requested_name, want_bold, want_italic));
    let (family, style, ps_name, bold, italic) = if let Some(f) = idx.and_then(|i| reg.faces.get(i)) {
        (
            if requested_name.is_empty() {
                f.family.clone()
            } else {
                requested_name.to_string()
            },
            f.style.clone(),
            f.ps_name.clone(),
            f.bold || want_bold,
            f.italic || want_italic,
        )
    } else {
        let fam = if requested_name.is_empty() {
            "Helvetica".to_string()
        } else {
            requested_name.to_string()
        };
        (fam.clone(), "Regular".to_string(), fam, want_bold, want_italic)
    };
    Box::into_raw(Box::new(CtFontObj {
        isa: NSFONT_CLASS_PTR.get().copied().unwrap_or(0),
        magic: CT_FONT_MAGIC,
        size: sz,
        bold,
        italic,
        family,
        style,
        ps_name,
        face_idx: idx,
    })) as *mut c_void
}

pub fn create_nsfont(family: &str, size: f64, bold: bool, italic: bool) -> *mut c_void {
    alloc_font_for(family, size, bold, italic, None)
}

pub fn nsfont_is_fixed_pitch(font: *const c_void) -> bool {
    let Some(f) = (unsafe { as_ct_font(font) }) else {
        return false;
    };
    if let Some(idx) = f.face_idx {
        let reg = FONT_REGISTRY.lock().unwrap();
        if let Some(e) = reg.faces.get(idx) {
            return e.is_mono;
        }
    }
    let low = f.family.to_ascii_lowercase();
    low.contains("mono") || low.contains("courier") || low.contains("menlo")
}

pub(super) fn alloc_desc_for(
    family: String,
    style: String,
    size: f64,
    bold: bool,
    italic: bool,
    face_idx: Option<usize>,
) -> *mut c_void {
    Box::into_raw(Box::new(CtDescObj {
        magic: CT_DESC_MAGIC,
        family,
        style,
        size,
        bold,
        italic,
        face_idx,
    })) as *mut c_void
}

pub extern "C" fn cg_font_create_with_data_provider(provider: *const c_void) -> *mut c_void {
    let Some(bytes) = data_provider_bytes(provider) else {
        return core::ptr::null_mut();
    };
    let mut reg = FONT_REGISTRY.lock().unwrap();
    ensure_registry_init(&mut reg);
    let idx = add_font_bytes_locked(&mut reg, bytes);
    let (family, ps_name) = if let Some(f) = idx.and_then(|i| reg.faces.get(i)) {
        (f.family.clone(), f.ps_name.clone())
    } else {
        ("Sans".to_string(), "Sans".to_string())
    };
    Box::into_raw(Box::new(CGFontObj {
        magic: CG_FONT_MAGIC,
        face_idx: idx,
        family,
        _ps_name: ps_name,
    })) as *mut c_void
}

pub extern "C" fn ct_font_manager_create_desc_from_data(data: *const c_void) -> *mut c_void {
    let Some(bytes) = cf_bridge().and_then(|b| (b.read_cf_data)(data)) else {
        return core::ptr::null_mut();
    };
    let mut reg = FONT_REGISTRY.lock().unwrap();
    ensure_registry_init(&mut reg);
    let idx = add_font_bytes_locked(&mut reg, bytes);
    if let Some(f) = idx.and_then(|i| reg.faces.get(i)) {
        alloc_desc_for(f.family.clone(), f.style.clone(), 0.0, f.bold, f.italic, idx)
    } else {
        core::ptr::null_mut()
    }
}

pub extern "C" fn ct_font_manager_create_descs_from_url(url: *const c_void) -> *mut c_void {
    let Some(b) = cf_bridge() else {
        return core::ptr::null_mut();
    };
    let Some(path) = (b.read_cf_url_path)(url) else {
        return core::ptr::null_mut();
    };
    let Ok(bytes) = std::fs::read(&path) else {
        return core::ptr::null_mut();
    };
    let mut reg = FONT_REGISTRY.lock().unwrap();
    ensure_registry_init(&mut reg);
    let Some(idx) = add_font_bytes_locked(&mut reg, bytes) else {
        return core::ptr::null_mut();
    };
    let f = &reg.faces[idx];
    let desc = alloc_desc_for(f.family.clone(), f.style.clone(), 0.0, f.bold, f.italic, Some(idx));
    let arr = [desc as *const c_void];
    (b.create_cf_array)(&arr)
}

pub extern "C" fn ct_font_manager_copy_available_families() -> *mut c_void {
    let Some(b) = cf_bridge() else {
        return core::ptr::null_mut();
    };
    let mut reg = FONT_REGISTRY.lock().unwrap();
    ensure_registry_init(&mut reg);
    let mut seen: Vec<String> = Vec::new();
    for f in &reg.faces {
        if !seen.contains(&f.family) {
            seen.push(f.family.clone());
        }
    }
    for alias in [
        ".AppleSystemUIFont",
        "Arial",
        "Arial Black",
        "Arial Unicode MS",
        "Verdana",
        "Lucida Grande",
        "Helvetica",
        "Helvetica Neue",
        "Menlo",
        "Courier",
    ] {
        let s = alias.to_string();
        if !seen.contains(&s) {
            seen.push(s);
        }
    }
    let cf_items: Vec<*const c_void> = seen
        .iter()
        .map(|s| (b.create_cf_string)(s) as *const c_void)
        .collect();
    (b.create_cf_array)(&cf_items)
}

pub extern "C" fn ct_font_descriptor_create_with_attrs(attrs: *const c_void) -> *mut c_void {
    let mut family = "Helvetica".to_string();
    let mut style = "Regular".to_string();
    let mut size = 0.0f64;
    if let Some(b) = cf_bridge() {
        if !attrs.is_null() {
            for k in [ct_key_ref(1), ct_key_ref(2)] {
                let v = (b.read_cf_dict_value)(attrs, k);
                if let Some(s) = (b.read_cf_string)(v) {
                    family = s;
                    break;
                }
            }
            let st_v = (b.read_cf_dict_value)(attrs, ct_key_ref(7));
            if let Some(s) = (b.read_cf_string)(st_v) {
                style = s;
            }
        }
    }
    let low = style.to_ascii_lowercase();
    let bold = low.contains("bold") || low.contains("semibold");
    let italic = low.contains("italic") || low.contains("oblique");
    if size <= 0.0 {
        size = 0.0;
    }
    let mut reg = FONT_REGISTRY.lock().unwrap();
    let idx = match_font_locked(&mut reg, &family, bold, italic);
    alloc_desc_for(family, style, size, bold, italic, idx)
}

pub extern "C" fn ct_font_descriptor_create_copy_with_attrs(
    orig: *const c_void,
    new_attrs: *const c_void,
) -> *mut c_void {
    let mut desc = if let Some(o) = unsafe { as_ct_desc(orig) } {
        CtDescObj {
            magic: CT_DESC_MAGIC,
            family: o.family.clone(),
            style: o.style.clone(),
            size: o.size,
            bold: o.bold,
            italic: o.italic,
            face_idx: o.face_idx,
        }
    } else {
        CtDescObj {
            magic: CT_DESC_MAGIC,
            family: "Helvetica".to_string(),
            style: "Regular".to_string(),
            size: 0.0,
            bold: false,
            italic: false,
            face_idx: None,
        }
    };
    if let Some(b) = cf_bridge() {
        if !new_attrs.is_null() {
            for k in [ct_key_ref(1), ct_key_ref(2)] {
                let v = (b.read_cf_dict_value)(new_attrs, k);
                if let Some(s) = (b.read_cf_string)(v) {
                    desc.family = s;
                    break;
                }
            }
        }
    }
    let mut reg = FONT_REGISTRY.lock().unwrap();
    desc.face_idx = match_font_locked(&mut reg, &desc.family, desc.bold, desc.italic);
    Box::into_raw(Box::new(desc)) as *mut c_void
}

pub extern "C" fn ct_font_descriptor_create_matching(
    desc: *const c_void,
    _mandatory: *const c_void,
) -> *mut c_void {
    if let Some(o) = unsafe { as_ct_desc(desc) } {
        let mut reg = FONT_REGISTRY.lock().unwrap();
        let idx = o
            .face_idx
            .or_else(|| match_font_locked(&mut reg, &o.family, o.bold, o.italic));
        return alloc_desc_for(o.family.clone(), o.style.clone(), o.size, o.bold, o.italic, idx);
    }
    let mut reg = FONT_REGISTRY.lock().unwrap();
    let idx = match_font_locked(&mut reg, "", false, false);
    alloc_desc_for("Helvetica".to_string(), "Regular".to_string(), 0.0, false, false, idx)
}

pub extern "C" fn ct_font_descriptor_create_matching_many(
    desc: *const c_void,
    mandatory: *const c_void,
) -> *mut c_void {
    let Some(b) = cf_bridge() else {
        return core::ptr::null_mut();
    };
    let matched = ct_font_descriptor_create_matching(desc, mandatory) as *const c_void;
    let arr = [matched];
    (b.create_cf_array)(&arr)
}

pub extern "C" fn ct_font_descriptor_copy_attribute(
    desc: *const c_void,
    attr: *const c_void,
) -> *mut c_void {
    let Some(b) = cf_bridge() else {
        return core::ptr::null_mut();
    };
    let Some(o) = (unsafe { as_ct_desc(desc) }) else {
        return core::ptr::null_mut();
    };
    let key_name = (b.read_cf_string)(attr).unwrap_or_default();
    if attr == ct_key_ref(1)
        || attr == ct_key_ref(2)
        || attr == ct_key_ref(3)
        || key_name.contains("Family")
        || key_name.contains("Name")
    {
        return (b.create_cf_string)(&o.family);
    }
    if attr == ct_key_ref(7) || key_name.contains("Face") || key_name.contains("Style") {
        return (b.create_cf_string)(&o.style);
    }
    if attr == ct_key_ref(5) || key_name.contains("Size") {
        return (b.create_cf_number_f64)(if o.size > 0.0 { o.size } else { 13.0 });
    }
    if attr == ct_key_ref(9) || key_name.contains("Traits") {
        let mut sym = 0i64;
        if o.italic {
            sym |= 1 << 0;
        }
        if o.bold {
            sym |= 1 << 1;
        }
        let k_sym = ct_key_ref(8);
        let v_sym = (b.create_cf_number_i64)(sym) as *const c_void;
        let k_wt = ct_key_ref(12);
        let v_wt = (b.create_cf_number_f64)(if o.bold { 0.4 } else { 0.0 }) as *const c_void;
        return (b.create_cf_dict)(&[(k_sym, v_sym), (k_wt, v_wt)]);
    }
    core::ptr::null_mut()
}

pub extern "C" fn ct_font_create_with_name(
    name: *const c_void,
    size: f64,
    _matrix: *const c_void,
) -> *mut c_void {
    let fam = cf_bridge()
        .and_then(|b| (b.read_cf_string)(name))
        .unwrap_or_else(|| "Helvetica".to_string());
    alloc_font_for(&fam, size, false, false, None)
}

pub extern "C" fn ct_font_create_with_font_descriptor(
    desc: *const c_void,
    size: f64,
    _matrix: *const c_void,
) -> *mut c_void {
    if let Some(d) = unsafe { as_ct_desc(desc) } {
        let eff_size = if size > 0.0 { size } else { d.size };
        return alloc_font_for(&d.family, eff_size, d.bold, d.italic, d.face_idx);
    }
    alloc_font_for("Helvetica", size, false, false, None)
}

pub extern "C" fn ct_font_create_with_graphics_font(
    cg_font: *const c_void,
    size: f64,
    _matrix: *const c_void,
    _attrs: *const c_void,
) -> *mut c_void {
    if let Some(g) = unsafe { as_cg_font(cg_font) } {
        return alloc_font_for(&g.family, size, false, false, g.face_idx);
    }
    alloc_font_for("Helvetica", size, false, false, None)
}

pub extern "C" fn ct_font_create_ui_font(
    _ui_type: u32,
    size: f64,
    _lang: *const c_void,
) -> *mut c_void {
    let sz = if size > 0.0 { size } else { 13.0 };
    alloc_font_for("Adwaita Sans", sz, false, false, None)
}

pub extern "C" fn ct_font_get_size(font: *const c_void) -> f64 {
    if let Some(f) = unsafe { as_ct_font(font) } {
        f.size
    } else {
        13.0
    }
}

pub(super) fn face_vertical_metrics(font: *const c_void) -> (f64, f64, f64) {
    let sz = ct_font_get_size(font);
    if let Some(f) = unsafe { as_ct_font(font) } {
        if let Some(idx) = f.face_idx {
            let reg = FONT_REGISTRY.lock().unwrap();
            if let (Some(ft), Some(entry)) = (ft_api(), reg.faces.get(idx)) {
                let px = sz.round().max(1.0) as u32;
                unsafe {
                    if (ft.set_pixel_sizes)(entry.face, 0, px) == 0 {
                        let size_ptr =
                            *((entry.face as *const u8).add(FT_FACE_OFF_SIZE) as *const *const u8);
                        if !size_ptr.is_null() {
                            let asc_26_6 = *(size_ptr.add(FT_SIZE_OFF_ASCENDER) as *const i64);
                            let desc_26_6 = *(size_ptr.add(FT_SIZE_OFF_DESCENDER) as *const i64);
                            let ht_26_6 = *(size_ptr.add(FT_SIZE_OFF_HEIGHT) as *const i64);
                            let asc = (asc_26_6 as f64) / 64.0;
                            let desc = (-desc_26_6 as f64) / 64.0;
                            let is_helv = f.family.to_ascii_lowercase().contains("helvetica");
                            let lead = if is_helv {
                                0.0
                            } else {
                                ((ht_26_6 - (asc_26_6 - desc_26_6)) as f64 / 64.0).max(0.0)
                            };
                            if asc > 0.0 && desc >= 0.0 {
                                return (asc, desc, lead);
                            }
                        }
                    }
                    let scale = sz / (entry.units_per_em as f64);
                    let asc = (entry.raw_ascender as f64) * scale;
                    let desc = (-entry.raw_descender as f64) * scale;
                    let lead = (((entry.raw_height as f64) * scale) - (asc + desc)).max(0.0);
                    if asc > 0.0 && desc >= 0.0 {
                        return (asc, desc, lead);
                    }
                }
            }
        }
    }
    (sz * 0.8, sz * 0.2, 0.0)
}

pub extern "C" fn ct_font_get_ascent(font: *const c_void) -> f64 {
    face_vertical_metrics(font).0
}

pub extern "C" fn ct_font_get_descent(font: *const c_void) -> f64 {
    face_vertical_metrics(font).1
}

pub extern "C" fn ct_font_get_leading(font: *const c_void) -> f64 {
    face_vertical_metrics(font).2
}

pub extern "C" fn ct_font_get_units_per_em(font: *const c_void) -> u32 {
    if let Some(f) = unsafe { as_ct_font(font) } {
        if let Some(idx) = f.face_idx {
            let reg = FONT_REGISTRY.lock().unwrap();
            if let Some(e) = reg.faces.get(idx) {
                return e.units_per_em as u32;
            }
        }
    }
    1000
}

pub extern "C" fn ct_font_get_symbolic_traits(font: *const c_void) -> u32 {
    if let Some(f) = unsafe { as_ct_font(font) } {
        let mut t = 0u32;
        if f.italic {
            t |= 1 << 0;
        }
        if f.bold {
            t |= 1 << 1;
        }
        return t;
    }
    0
}

pub extern "C" fn ct_font_get_slant_angle(font: *const c_void) -> f64 {
    if let Some(f) = unsafe { as_ct_font(font) } {
        if f.italic { -12.0 } else { 0.0 }
    } else {
        0.0
    }
}

pub extern "C" fn ct_font_get_cap_height(font: *const c_void) -> f64 {
    ct_font_get_size(font) * 0.72
}

pub extern "C" fn ct_font_get_x_height(font: *const c_void) -> f64 {
    ct_font_get_size(font) * 0.52
}

pub extern "C" fn ct_font_get_underline_pos(font: *const c_void) -> f64 {
    -ct_font_get_size(font) * 0.1
}

pub extern "C" fn ct_font_get_underline_thick(font: *const c_void) -> f64 {
    (ct_font_get_size(font) * 0.07).max(1.0)
}

pub extern "C" fn ct_font_get_bbox(font: *const c_void) -> CGRect {
    let sz = ct_font_get_size(font);
    let (asc, desc, _) = face_vertical_metrics(font);
    CGRect {
        origin: CGPoint {
            x: -sz * 0.15,
            y: -desc,
        },
        size: CGSize {
            width: sz * 1.15,
            height: asc + desc,
        },
    }
}

pub extern "C" fn ct_font_copy_family_name(font: *const c_void) -> *mut c_void {
    let Some(b) = cf_bridge() else {
        return core::ptr::null_mut();
    };
    let name = unsafe { as_ct_font(font) }
        .map(|f| f.family.as_str())
        .unwrap_or("Helvetica");
    (b.create_cf_string)(name)
}

pub extern "C" fn ct_font_copy_full_name(font: *const c_void) -> *mut c_void {
    let Some(b) = cf_bridge() else {
        return core::ptr::null_mut();
    };
    let name = unsafe { as_ct_font(font) }
        .map(|f| format!("{} {}", f.family, f.style))
        .unwrap_or_else(|| "Helvetica Regular".to_string());
    (b.create_cf_string)(&name)
}

pub extern "C" fn ct_font_copy_postscript_name(font: *const c_void) -> *mut c_void {
    let Some(b) = cf_bridge() else {
        return core::ptr::null_mut();
    };
    let name = unsafe { as_ct_font(font) }
        .map(|f| f.ps_name.as_str())
        .unwrap_or("Helvetica");
    (b.create_cf_string)(name)
}

pub extern "C" fn ct_font_copy_font_descriptor(font: *const c_void) -> *mut c_void {
    if let Some(f) = unsafe { as_ct_font(font) } {
        return alloc_desc_for(
            f.family.clone(),
            f.style.clone(),
            f.size,
            f.bold,
            f.italic,
            f.face_idx,
        );
    }
    alloc_desc_for("Helvetica".to_string(), "Regular".to_string(), 13.0, false, false, None)
}

pub extern "C" fn ct_font_copy_graphics_font(
    font: *const c_void,
    _attrs: *const *const c_void,
) -> *mut c_void {
    if let Some(f) = unsafe { as_ct_font(font) } {
        return Box::into_raw(Box::new(CGFontObj {
            magic: CG_FONT_MAGIC,
            face_idx: f.face_idx,
            family: f.family.clone(),
            _ps_name: f.ps_name.clone(),
        })) as *mut c_void;
    }
    core::ptr::null_mut()
}

pub extern "C" fn ct_font_copy_traits(font: *const c_void) -> *mut c_void {
    let Some(b) = cf_bridge() else {
        return core::ptr::null_mut();
    };
    let (sym, wt) = if let Some(f) = unsafe { as_ct_font(font) } {
        let mut s = 0i64;
        if f.italic {
            s |= 1 << 0;
        }
        if f.bold {
            s |= 1 << 1;
        }
        (s, if f.bold { 0.4 } else { 0.0 })
    } else {
        (0, 0.0)
    };
    let k_sym = ct_key_ref(8);
    let v_sym = (b.create_cf_number_i64)(sym) as *const c_void;
    let k_wt = ct_key_ref(12);
    let v_wt = (b.create_cf_number_f64)(wt) as *const c_void;
    (b.create_cf_dict)(&[(k_sym, v_sym), (k_wt, v_wt)])
}

pub extern "C" fn ct_font_copy_table(
    font: *const c_void,
    table_tag: u32,
    _options: u32,
) -> *mut c_void {
    let Some(b) = cf_bridge() else {
        return core::ptr::null_mut();
    };
    let Some(f) = (unsafe { as_ct_font(font) }) else {
        return core::ptr::null_mut();
    };
    let Some(idx) = f.face_idx else {
        return core::ptr::null_mut();
    };
    let reg = FONT_REGISTRY.lock().unwrap();
    let (Some(ft), Some(entry)) = (ft_api(), reg.faces.get(idx)) else {
        return core::ptr::null_mut();
    };
    let mut len: usize = 0;
    let rc = unsafe {
        (ft.load_sfnt_table)(
            entry.face,
            table_tag as usize,
            0,
            core::ptr::null_mut(),
            &raw mut len,
        )
    };
    if rc != 0 || len == 0 || len > 16 * 1024 * 1024 {
        return core::ptr::null_mut();
    }
    let mut buf = vec![0u8; len];
    let rc2 = unsafe {
        (ft.load_sfnt_table)(entry.face, table_tag as usize, 0, buf.as_mut_ptr(), &raw mut len)
    };
    if rc2 != 0 {
        return core::ptr::null_mut();
    }
    (b.create_cf_data)(&buf)
}

static CT_PARAGRAPH_STYLE_SENTINEL: u64 = 0x4354_5053_5459_4c45;

pub extern "C" fn ct_font_manager_register_graphics_font(
    _font: *const c_void,
    _err: *mut *mut c_void,
) -> bool {
    true
}

pub extern "C" fn ct_font_manager_unregister_graphics_font(
    _font: *const c_void,
    _err: *mut *mut c_void,
) -> bool {
    true
}

pub extern "C" fn ct_font_manager_register_fonts_for_url(
    _url: *const c_void,
    _scope: u32,
    _err: *mut *mut c_void,
) -> bool {
    true
}

pub extern "C" fn ct_paragraph_style_create(
    _settings: *const c_void,
    _count: usize,
) -> *mut c_void {
    (&raw const CT_PARAGRAPH_STYLE_SENTINEL) as *mut c_void
}
