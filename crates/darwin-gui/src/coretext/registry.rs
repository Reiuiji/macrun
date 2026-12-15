use super::*;

// ============================================================================
// Global Font Registry (host fallback TTFs + runtime app-registered fonts)
// ============================================================================

pub(super) struct FontEntry {
    pub(super) family: String,
    pub(super) style: String,
    pub(super) ps_name: String,
    pub(super) bold: bool,
    pub(super) italic: bool,
    pub(super) is_mono: bool,
    pub(super) _data: Arc<Vec<u8>>,
    pub(super) face: *mut c_void,
    pub(super) units_per_em: u16,
    pub(super) raw_ascender: i16,
    pub(super) raw_descender: i16,
    pub(super) raw_height: i16,
}
unsafe impl Send for FontEntry {}

pub(super) struct FontRegistry {
    pub(super) initialized: bool,
    pub(super) faces: Vec<FontEntry>,
}

pub(super) static FONT_REGISTRY: Mutex<FontRegistry> = Mutex::new(FontRegistry {
    initialized: false,
    faces: Vec::new(),
});

// Static crisp OSS fonts first (avoid uninstantiated variable fonts like AdwaitaSans whose default master is Thin!)
pub(super) const HOST_FALLBACK_FONTS: &[&str] = &[
    // URW Base35 Helvetica-metric clones (exact 0.75/0.25 ascent/descent metrics for Helvetica)
    "/usr/local/share/fonts/urw-base35/NimbusSans-Regular.otf",
    "/usr/local/share/fonts/urw-base35/NimbusSans-Bold.otf",
    "/usr/local/share/fonts/urw-base35/NimbusSans-Italic.otf",
    "/usr/local/share/fonts/urw-base35/NimbusSans-BoldItalic.otf",
    "/usr/share/fonts/urw-base35/NimbusSans-Regular.otf",
    "/usr/share/fonts/urw-base35/NimbusSans-Bold.otf",
    "/usr/share/fonts/urw-base35/NimbusSans-Italic.otf",
    "/usr/share/fonts/urw-base35/NimbusSans-BoldItalic.otf",
    // Arch Linux
    "/usr/share/fonts/noto/NotoSans-Regular.ttf",
    "/usr/share/fonts/noto/NotoSans-Bold.ttf",
    "/usr/share/fonts/noto/NotoSans-Italic.ttf",
    "/usr/share/fonts/noto/NotoSans-BoldItalic.ttf",
    "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
    "/usr/share/fonts/liberation/LiberationSans-Bold.ttf",
    "/usr/share/fonts/liberation/LiberationSans-Italic.ttf",
    "/usr/share/fonts/liberation/LiberationSans-BoldItalic.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
    "/usr/share/fonts/liberation/LiberationMono-Regular.ttf",
    "/usr/share/fonts/liberation/LiberationMono-Bold.ttf",
    "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
    "/usr/share/fonts/liberation/LiberationSerif-Regular.ttf",
    // Fedora / RHEL / openSUSE
    "/usr/share/fonts/open-sans/OpenSans-Regular.ttf",
    "/usr/share/fonts/open-sans/OpenSans-Bold.ttf",
    "/usr/share/fonts/open-sans/OpenSans-Italic.ttf",
    "/usr/share/fonts/open-sans/OpenSans-BoldItalic.ttf",
    "/usr/share/fonts/liberation-sans-fonts/LiberationSans-Regular.ttf",
    "/usr/share/fonts/liberation-sans-fonts/LiberationSans-Bold.ttf",
    "/usr/share/fonts/liberation-sans-fonts/LiberationSans-Italic.ttf",
    "/usr/share/fonts/liberation-sans-fonts/LiberationSans-BoldItalic.ttf",
    "/usr/share/fonts/liberation-mono-fonts/LiberationMono-Regular.ttf",
    "/usr/share/fonts/liberation-mono-fonts/LiberationMono-Bold.ttf",
    "/usr/share/fonts/liberation-serif-fonts/LiberationSerif-Regular.ttf",
    "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
    "/usr/share/fonts/dejavu-sans-mono-fonts/DejaVuSansMono.ttf",
    "/usr/share/fonts/google-droid-sans-fonts/DroidSans.ttf",
    "/usr/share/fonts/gdouros-symbola/Symbola.ttf",
    "/usr/share/fonts/google-noto/NotoSansSymbols2-Regular.ttf",
    "/usr/share/fonts/google-noto/NotoSansSymbols-Regular.ttf",
    "/usr/share/fonts/noto/NotoSansSymbols2-Regular.ttf",
    "/usr/share/fonts/noto/NotoSansSymbols-Regular.ttf",
    "/usr/share/fonts/TTF/Symbola.ttf",
    // Debian / Ubuntu
    "/usr/share/fonts/truetype/noto/NotoSans-Regular.ttf",
    "/usr/share/fonts/truetype/noto/NotoSans-Bold.ttf",
    "/usr/share/fonts/truetype/noto/NotoSansSymbols2-Regular.ttf",
    "/usr/share/fonts/truetype/ancient-scripts/Symbola_hint.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Italic.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-BoldItalic.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationMono-Bold.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
    // CJK / fullwidth Unicode fallback (loaded last so Latin always resolves from crisp sans fonts first)
    "/usr/share/fonts/google-droid-sans-fonts/DroidSansFallbackFull.ttf",
    "/usr/share/fonts/google-noto-sans-cjk-fonts/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/google-noto-sans-cjk-fonts/NotoSansCJK-Medium.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
];

/// Read the active font mode (`"apple"` or `"oss"`, default `"oss"`) from
/// `MACRUN_FONT_MODE` or `<MACRUN_PREFIX>/macrun_font_mode.conf`.
pub fn active_font_mode() -> String {
    if let Ok(v) = std::env::var("MACRUN_FONT_MODE") {
        let t = v.trim().to_ascii_lowercase();
        if t == "apple" || t == "oss" {
            return t;
        }
    }
    if let Ok(prefix) = std::env::var("MACRUN_PREFIX") {
        let cfg = std::path::Path::new(&prefix).join("macrun_font_mode.conf");
        if let Ok(txt) = std::fs::read_to_string(cfg) {
            let t = txt.trim().to_ascii_lowercase();
            if t == "apple" || t == "oss" {
                return t;
            }
        }
    }
    "oss".to_string()
}

pub(super) fn load_user_apple_fonts_locked(reg: &mut FontRegistry) {
    let mut dirs = Vec::new();
    if let Ok(d) = std::env::var("MACRUN_APPLE_FONT_DIR") {
        dirs.push(std::path::PathBuf::from(d));
    }
    if let Ok(prefix) = std::env::var("MACRUN_PREFIX") {
        let p = std::path::PathBuf::from(prefix);
        dirs.push(p.join("System/Library/Fonts"));
        dirs.push(p.join("Library/Fonts"));
    }
    // Prefer San Francisco / Helvetica Neue user-supplied binaries first
    const PREFERRED: &[&str] = &[
        "SFNS.ttf",
        "SF-Pro.ttf",
        "SFPro.ttf",
        "SF-Pro-Text-Regular.otf",
        "SF-Pro-Display-Regular.otf",
        "SFNSDisplay.ttf",
        "SFNSText.ttf",
        "HelveticaNeue.ttc",
        "Helvetica.ttc",
    ];
    for dir in &dirs {
        for name in PREFERRED {
            let path = dir.join(name);
            if let Ok(bytes) = std::fs::read(&path) {
                let _ = add_font_bytes_locked(reg, bytes);
            }
        }
        if let Ok(rd) = std::fs::read_dir(dir) {
            for ent in rd.flatten() {
                let path = ent.path();
                let ext = path
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_ascii_lowercase());
                if matches!(ext.as_deref(), Some("ttf" | "otf" | "ttc")) {
                    if let Ok(bytes) = std::fs::read(&path) {
                        let _ = add_font_bytes_locked(reg, bytes);
                    }
                }
            }
        }
    }
}

pub(super) fn add_font_bytes_locked(reg: &mut FontRegistry, bytes: Vec<u8>) -> Option<usize> {
    if bytes.is_empty() {
        return None;
    }
    let ft = ft_api()?;
    let arc = Arc::new(bytes);
    let mut face: *mut c_void = core::ptr::null_mut();
    let rc = unsafe { (ft.new_memory_face)(ft.lib, arc.as_ptr(), arc.len() as isize, 0, &raw mut face) };
    if rc != 0 || face.is_null() {
        return None;
    }
    unsafe {
        let _ = (ft.set_pixel_sizes)(face, 0, 16);
        let style_flags = *((face as *const u8).add(FT_FACE_OFF_STYLE_FLAGS) as *const i64);
        let fam_ptr = *((face as *const u8).add(FT_FACE_OFF_FAMILY_NAME) as *const *const c_char);
        let sty_ptr = *((face as *const u8).add(FT_FACE_OFF_STYLE_NAME) as *const *const c_char);
        let ps_ptr = (ft.get_ps_name)(face);

        let family = if !fam_ptr.is_null() {
            CStr::from_ptr(fam_ptr).to_string_lossy().into_owned()
        } else {
            "Sans".to_string()
        };
        let style = if !sty_ptr.is_null() {
            CStr::from_ptr(sty_ptr).to_string_lossy().into_owned()
        } else {
            "Regular".to_string()
        };
        let ps_name = if !ps_ptr.is_null() {
            CStr::from_ptr(ps_ptr).to_string_lossy().into_owned()
        } else {
            family.replace(' ', "")
        };
        let upem = *((face as *const u8).add(FT_FACE_OFF_UNITS_PER_EM) as *const u16);
        let asc = *((face as *const u8).add(FT_FACE_OFF_ASCENDER) as *const i16);
        let desc = *((face as *const u8).add(FT_FACE_OFF_DESCENDER) as *const i16);
        let ht = *((face as *const u8).add(FT_FACE_OFF_HEIGHT) as *const i16);

        let low = family.to_ascii_lowercase();
        let entry = FontEntry {
            family,
            style,
            ps_name,
            bold: (style_flags & 2) != 0,
            italic: (style_flags & 1) != 0,
            is_mono: low.contains("mono") || low.contains("courier") || low.contains("console"),
            _data: arc,
            face,
            units_per_em: upem.max(1),
            raw_ascender: asc,
            raw_descender: desc,
            raw_height: ht,
        };
        let idx = reg.faces.len();
        reg.faces.push(entry);
        Some(idx)
    }
}

pub(super) fn ensure_registry_init(reg: &mut FontRegistry) {
    if reg.initialized {
        return;
    }
    reg.initialized = true;
    if active_font_mode() == "apple" {
        load_user_apple_fonts_locked(reg);
    }
    for path in HOST_FALLBACK_FONTS {
        if let Ok(bytes) = std::fs::read(path) {
            let _ = add_font_bytes_locked(reg, bytes);
        }
    }
    // Last-resort shallow scan under /usr/share/fonts if none of the known distro paths existed.
    if reg.faces.is_empty() {
        if let Ok(rd) = std::fs::read_dir("/usr/share/fonts") {
            for ent in rd.flatten().take(64) {
                let p = ent.path();
                if !p.is_dir() {
                    continue;
                }
                let dname = ent.file_name().to_string_lossy().to_ascii_lowercase();
                if dname.contains("emoji") || dname.contains("cjk") || dname.contains("-vf") {
                    continue;
                }
                if let Ok(sub) = std::fs::read_dir(&p) {
                    for f in sub.flatten().take(32) {
                        let fp = f.path();
                        let fname = f.file_name().to_string_lossy().to_ascii_lowercase();
                        if fname.ends_with(".ttf")
                            && !fname.contains("vf")
                            && !fname.contains('[')
                            && (fname.contains("regular") || fname.contains("bold") || fname.contains("sans"))
                        {
                            if let Ok(bytes) = std::fs::read(&fp) {
                                let _ = add_font_bytes_locked(reg, bytes);
                            }
                            if reg.faces.len() >= 8 {
                                return;
                            }
                        }
                    }
                }
            }
        }
    }
}

pub(super) fn match_font_locked(
    reg: &mut FontRegistry,
    requested: &str,
    want_bold: bool,
    want_italic: bool,
) -> Option<usize> {
    ensure_registry_init(reg);
    if reg.faces.is_empty() {
        return None;
    }
    let req_low = requested.to_ascii_lowercase();
    let req_bold = want_bold
        || req_low.contains("bold")
        || req_low.contains("semibold")
        || req_low.contains("heavy");
    let req_italic = want_italic || req_low.contains("italic") || req_low.contains("oblique");
    let req_mono =
        req_low.contains("mono") || req_low.contains("menlo") || req_low.contains("courier");

    let mut best_idx = 0usize;
    let mut best_score = i32::MIN;
    for (idx, f) in reg.faces.iter().enumerate() {
        let mut score = 0i32;
        let fam_low = f.family.to_ascii_lowercase();
        let ps_low = f.ps_name.to_ascii_lowercase();
        if !req_low.is_empty() {
            if fam_low == req_low || ps_low == req_low {
                score += 100;
            } else if req_low.contains("helvetica") && fam_low == "nimbus sans" {
                score += 90;
            } else if fam_low.contains(&req_low) || req_low.contains(&fam_low) {
                score += 60;
            }
        }
        if f.is_mono == req_mono {
            score += 20;
        }
        if f.bold == req_bold {
            score += 12;
        }
        if f.italic == req_italic {
            score += 8;
        }
        if score > best_score {
            best_score = score;
            best_idx = idx;
        }
    }
    Some(best_idx)
}
