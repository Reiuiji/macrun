//! FreeType-backed `CoreText` & `CGFont` engine for real font metrics, SFNT tables, and glyph rasterization.

use std::collections::HashMap;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use crate::coregraphics::{
    CGPoint, CGRect, CGSize, advance_text_position, cf_attr_bridge, cf_bridge,
    cg_context_restore_gstate, cg_context_save_gstate, cg_context_set_rgb_fill_color,
    data_provider_bytes, draw_glyph_bitmap_to_ctx,
};

#[link(name = "dl")]
unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

// ============================================================================
// Dynamic libfreetype.so.6 bindings (verified x86_64 LP64 struct offsets)
// ============================================================================

const FT_LOAD_RENDER: i32 = 4;
const FT_LOAD_NO_SCALE: i32 = 1;
const FT_LOAD_NO_BITMAP: i32 = 8;
const FT_SLOT_OFF_FORMAT: usize = 144; // u32
const FT_SLOT_OFF_OUTLINE: usize = 200; // embedded FT_Outline
const FT_GLYPH_FORMAT_OUTLINE: u32 = 0x6f75_746c; // 'outl'

#[repr(C)]
struct FtVector {
    x: i64,
    y: i64,
}

#[repr(C)]
struct FtOutlineFuncs {
    move_to: extern "C" fn(*const FtVector, *mut c_void) -> c_int,
    line_to: extern "C" fn(*const FtVector, *mut c_void) -> c_int,
    conic_to: extern "C" fn(*const FtVector, *const FtVector, *mut c_void) -> c_int,
    cubic_to:
        extern "C" fn(*const FtVector, *const FtVector, *const FtVector, *mut c_void) -> c_int,
    shift: c_int,
    delta: i64,
}

type FnFtOutlineDecompose =
    unsafe extern "C" fn(*mut c_void, *const FtOutlineFuncs, *mut c_void) -> c_int;

// FT_FaceRec offsets
const FT_FACE_OFF_STYLE_FLAGS: usize = 24; // i64: bit 0=italic, bit 1=bold
const FT_FACE_OFF_FAMILY_NAME: usize = 40; // *const c_char
const FT_FACE_OFF_STYLE_NAME: usize = 48; // *const c_char
const FT_FACE_OFF_UNITS_PER_EM: usize = 136; // u16
const FT_FACE_OFF_ASCENDER: usize = 138; // i16
const FT_FACE_OFF_DESCENDER: usize = 140; // i16
const FT_FACE_OFF_HEIGHT: usize = 142; // i16
const FT_FACE_OFF_GLYPH: usize = 152; // *mut c_void
const FT_FACE_OFF_SIZE: usize = 160; // *mut c_void

// FT_SizeRec offsets (`metrics` starts at offset 24)
const FT_SIZE_OFF_ASCENDER: usize = 48; // i64 (26.6)
const FT_SIZE_OFF_DESCENDER: usize = 56; // i64 (26.6)
const FT_SIZE_OFF_HEIGHT: usize = 64; // i64 (26.6)

// FT_GlyphSlotRec offsets
const FT_SLOT_OFF_METRICS_WIDTH: usize = 48; // i64 (26.6)
const FT_SLOT_OFF_METRICS_HEIGHT: usize = 56; // i64 (26.6)
const FT_SLOT_OFF_METRICS_HORI_BX: usize = 64; // i64 (26.6)
const FT_SLOT_OFF_METRICS_HORI_BY: usize = 72; // i64 (26.6)
const FT_SLOT_OFF_ADVANCE_X: usize = 128; // i64 (26.6)
const FT_SLOT_OFF_BITMAP_ROWS: usize = 152; // u32
const FT_SLOT_OFF_BITMAP_WIDTH: usize = 156; // u32
const FT_SLOT_OFF_BITMAP_PITCH: usize = 160; // i32
const FT_SLOT_OFF_BITMAP_BUFFER: usize = 168; // *const u8
const FT_SLOT_OFF_BITMAP_PIXEL_MODE: usize = 178; // u8
const FT_SLOT_OFF_BITMAP_LEFT: usize = 192; // i32
const FT_SLOT_OFF_BITMAP_TOP: usize = 196; // i32

type FnFtInitFreeType = unsafe extern "C" fn(*mut *mut c_void) -> c_int;
type FnFtNewMemoryFace =
    unsafe extern "C" fn(*mut c_void, *const u8, isize, isize, *mut *mut c_void) -> c_int;
type FnFtSetPixelSizes = unsafe extern "C" fn(*mut c_void, u32, u32) -> c_int;
type FnFtGetCharIndex = unsafe extern "C" fn(*mut c_void, usize) -> u32;
type FnFtLoadGlyph = unsafe extern "C" fn(*mut c_void, u32, i32) -> c_int;
type FnFtGetPostscriptName = unsafe extern "C" fn(*mut c_void) -> *const c_char;
type FnFtLoadSfntTable =
    unsafe extern "C" fn(*mut c_void, usize, isize, *mut u8, *mut usize) -> c_int;

struct FtApi {
    lib: *mut c_void,
    new_memory_face: FnFtNewMemoryFace,
    set_pixel_sizes: FnFtSetPixelSizes,
    get_char_index: FnFtGetCharIndex,
    load_glyph: FnFtLoadGlyph,
    get_ps_name: FnFtGetPostscriptName,
    load_sfnt_table: FnFtLoadSfntTable,
    outline_decompose: Option<FnFtOutlineDecompose>,
}
unsafe impl Send for FtApi {}
unsafe impl Sync for FtApi {}

unsafe fn load_sym<T>(h: *mut c_void, name: &CStr) -> Option<T> {
    let p = unsafe { dlsym(h, name.as_ptr()) };
    if p.is_null() {
        None
    } else {
        Some(unsafe { core::mem::transmute_copy(&p) })
    }
}

fn ft_api() -> Option<&'static FtApi> {
    static FT: OnceLock<Option<FtApi>> = OnceLock::new();
    FT.get_or_init(|| {
        const RTLD_LAZY: c_int = 1;
        let handle = unsafe { dlopen(c"libfreetype.so.6".as_ptr(), RTLD_LAZY) };
        if handle.is_null() {
            return None;
        }
        unsafe {
            let init: FnFtInitFreeType = load_sym(handle, c"FT_Init_FreeType")?;
            let new_memory_face: FnFtNewMemoryFace = load_sym(handle, c"FT_New_Memory_Face")?;
            let set_pixel_sizes: FnFtSetPixelSizes = load_sym(handle, c"FT_Set_Pixel_Sizes")?;
            let get_char_index: FnFtGetCharIndex = load_sym(handle, c"FT_Get_Char_Index")?;
            let load_glyph: FnFtLoadGlyph = load_sym(handle, c"FT_Load_Glyph")?;
            let get_ps_name: FnFtGetPostscriptName = load_sym(handle, c"FT_Get_Postscript_Name")?;
            let load_sfnt_table: FnFtLoadSfntTable = load_sym(handle, c"FT_Load_Sfnt_Table")?;
            let mut lib: *mut c_void = core::ptr::null_mut();
            let outline_decompose: Option<FnFtOutlineDecompose> =
                load_sym(handle, c"FT_Outline_Decompose");
            if init(&raw mut lib) != 0 || lib.is_null() {
                return None;
            }
            Some(FtApi {
                lib,
                new_memory_face,
                set_pixel_sizes,
                get_char_index,
                load_glyph,
                get_ps_name,
                load_sfnt_table,
                outline_decompose,
            })
        }
    })
    .as_ref()
}

// ============================================================================
// Global Font Registry (host fallback TTFs + runtime app-registered fonts)
// ============================================================================

struct FontEntry {
    family: String,
    style: String,
    ps_name: String,
    bold: bool,
    italic: bool,
    is_mono: bool,
    _data: Arc<Vec<u8>>,
    face: *mut c_void,
    units_per_em: u16,
    raw_ascender: i16,
    raw_descender: i16,
    raw_height: i16,
}
unsafe impl Send for FontEntry {}

struct FontRegistry {
    initialized: bool,
    faces: Vec<FontEntry>,
}

static FONT_REGISTRY: Mutex<FontRegistry> = Mutex::new(FontRegistry {
    initialized: false,
    faces: Vec::new(),
});

// Static crisp OSS fonts first (avoid uninstantiated variable fonts like AdwaitaSans whose default master is Thin!)
const HOST_FALLBACK_FONTS: &[&str] = &[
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

fn load_user_apple_fonts_locked(reg: &mut FontRegistry) {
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

fn add_font_bytes_locked(reg: &mut FontRegistry, bytes: Vec<u8>) -> Option<usize> {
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

fn ensure_registry_init(reg: &mut FontRegistry) {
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

fn match_font_locked(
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

// ============================================================================
// CoreText Attribute Keys (pointer-to-CFStringRef constants)
// ============================================================================

const CT_KEY_NAMES: [&str; 16] = [
    "Copyright",
    "NSFontFamilyAttribute",
    "NSFontNameAttribute",
    "NSFontVisibleNameAttribute",
    "NSCTFontLanguagesAttribute",
    "NSFontSizeAttribute",
    "NSCTFontSlantTrait",
    "NSFontFaceAttribute",
    "NSCTFontSymbolicTrait",
    "NSCTFontTraitsAttribute",
    "Unique",
    "NSCTFontFileURLAttribute",
    "NSCTFontWeightTrait",
    "NSCTFontCascadeListAttribute",
    "Full",
    "PostScript",
];

static CT_KEY_CELLS: [AtomicUsize; 16] = [
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
    AtomicUsize::new(0),
];

/// Populate all `kCTFont*` `CFStringRef` cells once `CfBridge` is attached.
pub fn init_ct_keys() {
    let Some(b) = cf_bridge() else {
        return;
    };
    for (i, label) in CT_KEY_NAMES.iter().enumerate() {
        if CT_KEY_CELLS[i].load(Ordering::Acquire) == 0 {
            let s = (b.create_cf_string)(label) as usize;
            CT_KEY_CELLS[i].store(s, Ordering::Release);
        }
    }
}

#[inline]
fn ct_key_ref(idx: usize) -> *const c_void {
    init_ct_keys();
    CT_KEY_CELLS[idx].load(Ordering::Acquire) as *const c_void
}

// ============================================================================
// CTFont, CTFontDescriptor, CGFont Objects
// ============================================================================

const CT_FONT_MAGIC: u64 = 0x4354_464f_4e54_315f;
const CT_DESC_MAGIC: u64 = 0x4354_4445_5343_315f;
const CG_FONT_MAGIC: u64 = 0x4347_464f_4e54_315f;

#[inline]
fn valid_ptr(ptr: *const c_void) -> bool {
    let a = ptr as usize;
    a >= 0x10000 && a < 0x0000_7fff_ffff_ffff && (a & 7) == 0
}

struct CGFontObj {
    magic: u64,
    face_idx: Option<usize>,
    family: String,
    _ps_name: String,
}

struct CtDescObj {
    magic: u64,
    family: String,
    style: String,
    size: f64,
    bold: bool,
    italic: bool,
    face_idx: Option<usize>,
}

static NSFONT_CLASS_PTR: OnceLock<usize> = OnceLock::new();

pub fn set_nsfont_class(cls: *const c_void) {
    if !cls.is_null() {
        let _ = NSFONT_CLASS_PTR.set(cls as usize);
    }
}

#[repr(C)]
struct CtFontObj {
    isa: usize,
    magic: u64,
    size: f64,
    bold: bool,
    italic: bool,
    family: String,
    style: String,
    ps_name: String,
    face_idx: Option<usize>,
}

unsafe fn as_cg_font<'a>(p: *const c_void) -> Option<&'a CGFontObj> {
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

unsafe fn as_ct_desc<'a>(p: *const c_void) -> Option<&'a CtDescObj> {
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

unsafe fn as_ct_font<'a>(p: *const c_void) -> Option<&'a CtFontObj> {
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

fn alloc_font_for(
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

fn alloc_desc_for(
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
    for alias in [".AppleSystemUIFont", "Helvetica", "Helvetica Neue", "Menlo", "Courier"] {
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

fn face_vertical_metrics(font: *const c_void) -> (f64, f64, f64) {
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
                            let lead = ((ht_26_6 - (asc_26_6 - desc_26_6)) as f64 / 64.0).max(0.0);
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
    let reg = FONT_REGISTRY.lock().unwrap();
    let Some(ft_face) = unsafe { as_ct_font(font) }
        .and_then(|f| f.face_idx)
        .and_then(|i| reg.faces.get(i))
        .map(|e| e.face)
    else {
        return;
    };
    let Some(ft) = ft_api() else {
        return;
    };

    let px = sz.round().max(1.0) as u32;
    unsafe {
        let _ = (ft.set_pixel_sizes)(ft_face, 0, px);
        for i in 0..count {
            let gid = *glyphs.add(i);
            let pos = *positions.add(i);
            if gid == 0 || (ft.load_glyph)(ft_face, gid as u32, FT_LOAD_RENDER) != 0 {
                continue;
            }
            let slot = *((ft_face as *const u8).add(FT_FACE_OFF_GLYPH) as *const *const u8);
            if slot.is_null() {
                continue;
            }
            let rows = *(slot.add(FT_SLOT_OFF_BITMAP_ROWS) as *const u32);
            let width = *(slot.add(FT_SLOT_OFF_BITMAP_WIDTH) as *const u32);
            let pitch = *(slot.add(FT_SLOT_OFF_BITMAP_PITCH) as *const i32);
            let buffer = *(slot.add(FT_SLOT_OFF_BITMAP_BUFFER) as *const *const u8);
            let pixel_mode = *slot.add(FT_SLOT_OFF_BITMAP_PIXEL_MODE);
            let bitmap_left = *(slot.add(FT_SLOT_OFF_BITMAP_LEFT) as *const i32);
            let bitmap_top = *(slot.add(FT_SLOT_OFF_BITMAP_TOP) as *const i32);

            draw_glyph_bitmap_to_ctx(
                context,
                pos,
                buffer,
                width,
                rows,
                pitch,
                pixel_mode,
                bitmap_left,
                bitmap_top,
            );
        }
    }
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

struct PathBuilder {
    elems: Vec<(i32, [CGPoint; 3])>,
    scale: f64,
    t: Option<crate::coregraphics::CGAffineTransform>,
    open: bool,
}

impl PathBuilder {
    fn pt(&self, v: *const FtVector) -> CGPoint {
        let (vx, vy) = unsafe { ((*v).x as f64 * self.scale, (*v).y as f64 * self.scale) };
        match self.t {
            Some(t) => CGPoint {
                x: t.a * vx + t.c * vy + t.tx,
                y: t.b * vx + t.d * vy + t.ty,
            },
            None => CGPoint { x: vx, y: vy },
        }
    }
    fn close_if_open(&mut self) {
        if self.open {
            self.elems.push((4, [CGPoint::default(); 3]));
            self.open = false;
        }
    }
}

extern "C" fn ft_outline_move_to(to: *const FtVector, user: *mut c_void) -> c_int {
    let b = unsafe { &mut *(user as *mut PathBuilder) };
    b.close_if_open();
    let p = b.pt(to);
    b.elems.push((0, [p, CGPoint::default(), CGPoint::default()]));
    b.open = true;
    0
}

extern "C" fn ft_outline_line_to(to: *const FtVector, user: *mut c_void) -> c_int {
    let b = unsafe { &mut *(user as *mut PathBuilder) };
    let p = b.pt(to);
    b.elems.push((1, [p, CGPoint::default(), CGPoint::default()]));
    0
}

extern "C" fn ft_outline_conic_to(
    ctrl: *const FtVector,
    to: *const FtVector,
    user: *mut c_void,
) -> c_int {
    let b = unsafe { &mut *(user as *mut PathBuilder) };
    let (c, p) = (b.pt(ctrl), b.pt(to));
    b.elems.push((2, [c, p, CGPoint::default()]));
    0
}

extern "C" fn ft_outline_cubic_to(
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

// ============================================================================
// CTLine (`CFAttributedStringRef` shaping, metrics, and rasterization)
// ============================================================================

const CT_LINE_MAGIC: u64 = 0x4354_4c49_4e45_315f;

struct CtLineObj {
    magic: u64,
    text: String,
    glyphs: Vec<u16>,
    positions: Vec<CGPoint>,
    font: *mut c_void,
    fg_rgba: Option<[f64; 4]>,
    width: f64,
    ascent: f64,
    descent: f64,
    leading: f64,
}

unsafe fn as_ct_line<'a>(p: *const c_void) -> Option<&'a CtLineObj> {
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

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }

    reg!("_CGFontCreateWithDataProvider", cg_font_create_with_data_provider);
    reg!("_CTFontManagerCreateFontDescriptorFromData", ct_font_manager_create_desc_from_data);
    reg!("_CTFontManagerCreateFontDescriptorsFromURL", ct_font_manager_create_descs_from_url);
    reg!("_CTFontManagerCopyAvailableFontFamilyNames", ct_font_manager_copy_available_families);

    reg!("_CTFontDescriptorCreateWithAttributes", ct_font_descriptor_create_with_attrs);
    reg!("_CTFontDescriptorCreateCopyWithAttributes", ct_font_descriptor_create_copy_with_attrs);
    reg!("_CTFontDescriptorCreateMatchingFontDescriptor", ct_font_descriptor_create_matching);
    reg!("_CTFontDescriptorCreateMatchingFontDescriptors", ct_font_descriptor_create_matching_many);
    reg!("_CTFontDescriptorCopyAttribute", ct_font_descriptor_copy_attribute);

    reg!("_CTFontCreateWithName", ct_font_create_with_name);
    reg!("_CTFontCreateWithFontDescriptor", ct_font_create_with_font_descriptor);
    reg!("_CTFontCreateWithGraphicsFont", ct_font_create_with_graphics_font);
    reg!("_CTFontCreateUIFontForLanguage", ct_font_create_ui_font);
    reg!("_CTFontGetSize", ct_font_get_size);
    reg!("_CTFontGetAscent", ct_font_get_ascent);
    reg!("_CTFontGetDescent", ct_font_get_descent);
    reg!("_CTFontGetLeading", ct_font_get_leading);
    reg!("_CTFontGetCapHeight", ct_font_get_cap_height);
    reg!("_CTFontGetXHeight", ct_font_get_x_height);
    reg!("_CTFontGetUnderlinePosition", ct_font_get_underline_pos);
    reg!("_CTFontGetUnderlineThickness", ct_font_get_underline_thick);
    reg!("_CTFontGetSlantAngle", ct_font_get_slant_angle);
    reg!("_CTFontGetSymbolicTraits", ct_font_get_symbolic_traits);
    reg!("_CTFontGetBoundingBox", ct_font_get_bbox);
    reg!("_CTFontGetBoundingRectsForGlyphs", ct_font_get_bounding_rects_for_glyphs);
    reg!("_CTFontGetUnitsPerEm", ct_font_get_units_per_em);
    reg!("_CTFontGetGlyphsForCharacters", ct_font_get_glyphs_for_chars);
    reg!("_CTFontGetAdvancesForGlyphs", ct_font_get_advances_for_glyphs);
    reg!("_CTFontDrawGlyphs", ct_font_draw_glyphs);
    reg!("_CTFontCreatePathForGlyph", ct_font_create_path_for_glyph);
    reg!("_CTFontCopyFamilyName", ct_font_copy_family_name);
    reg!("_CTFontCopyFullName", ct_font_copy_full_name);
    reg!("_CTFontCopyName", ct_font_copy_family_name);
    reg!("_CTFontCopyPostScriptName", ct_font_copy_postscript_name);
    reg!("_CTFontCopyFontDescriptor", ct_font_copy_font_descriptor);
    reg!("_CTFontCopyGraphicsFont", ct_font_copy_graphics_font);
    reg!("_CTFontCopyAttribute", ct_return_null);
    reg!("_CTFontCopyTable", ct_font_copy_table);
    reg!("_CTFontCopyTraits", ct_font_copy_traits);
    reg!("_CTFontCopyDefaultCascadeListForLanguages", ct_font_copy_default_cascade_list);

    reg!("_kCTFontCopyrightNameKey", &raw const CT_KEY_CELLS[0]);
    reg!("_kCTFontFamilyNameAttribute", &raw const CT_KEY_CELLS[1]);
    reg!("_kCTFontNameAttribute", &raw const CT_KEY_CELLS[2]);
    reg!("_kCTFontDisplayNameAttribute", &raw const CT_KEY_CELLS[3]);
    reg!("_kCTFontLanguagesAttribute", &raw const CT_KEY_CELLS[4]);
    reg!("_kCTFontSizeAttribute", &raw const CT_KEY_CELLS[5]);
    reg!("_kCTFontSlantTrait", &raw const CT_KEY_CELLS[6]);
    reg!("_kCTFontStyleNameAttribute", &raw const CT_KEY_CELLS[7]);
    reg!("_kCTFontSymbolicTrait", &raw const CT_KEY_CELLS[8]);
    reg!("_kCTFontTraitsAttribute", &raw const CT_KEY_CELLS[9]);
    reg!("_kCTFontUniqueNameKey", &raw const CT_KEY_CELLS[10]);
    reg!("_kCTFontURLAttribute", &raw const CT_KEY_CELLS[11]);
    reg!("_kCTFontWeightTrait", &raw const CT_KEY_CELLS[12]);
    reg!("_kCTFontCascadeListAttribute", &raw const CT_KEY_CELLS[13]);
    reg!("_kCTFontFullNameKey", &raw const CT_KEY_CELLS[14]);
    reg!("_kCTFontPostScriptNameKey", &raw const CT_KEY_CELLS[15]);
    reg!("_CTGetCoreTextVersion", ct_get_core_text_version);
    reg!("_CTFontGetTypeID", ct_font_get_type_id);
    reg!("_CTFontDescriptorGetTypeID", ct_font_descriptor_get_type_id);
    reg!("_CTRunGetTypeID", ct_run_get_type_id);
    reg!("_CTFontGetGlyphCount", ct_font_get_glyph_count);
    reg!("_CTFontDescriptorIsSystemUIFont", ct_font_descriptor_is_system_ui_font);
    reg!("_CTFontDescriptorCopyLocalizedAttribute", ct_return_null);
    reg!("_CTFontCopyAvailableTables", ct_return_null);
    reg!("_CTFontCopyCharacterSet", ct_return_null);
    reg!("_CTFontCopyLocalizedName", ct_font_copy_localized_name);
    reg!("_CTFontCopyVariation", ct_return_null);
    reg!("_CTFontCopyVariationAxes", ct_return_null);
    reg!("_CTFontCollectionCreateFromAvailableFonts", ct_return_null);
    reg!("_CTFontCollectionCreateMatchingFontDescriptors", ct_return_null);
    reg!("_CTFontCreateCopyWithAttributes", ct_font_create_copy_with_attributes);
    reg!("_CTFontCreateCopyWithSymbolicTraits", ct_font_create_copy_with_symbolic_traits);
    reg!("_CTFontCreateForString", ct_font_create_for_string);
    reg!("_CTLineGetTypeID", ct_line_get_type_id);
    reg!("_CTLineCreateWithAttributedString", ct_line_create_with_attributed_string);
    reg!("_CTLineDraw", ct_line_draw);
    reg!("_CTLineGetTypographicBounds", ct_line_get_typographic_bounds);
    reg!("_CTLineGetBoundsWithOptions", ct_line_get_bounds_with_options);
    reg!("_CTLineGetGlyphRuns", ct_frame_get_lines);
    reg!("_CTLineGetImageBounds", ct_line_get_image_bounds);
    reg!("_CTFramesetterCreateWithAttributedString", ct_framesetter_create_with_attr_str);
    reg!("_CTFramesetterCreateFrame", ct_framesetter_create_frame);
    reg!("_CTFramesetterSuggestFrameSizeWithConstraints", ct_framesetter_suggest_frame_size);
    reg!("_CTFrameGetLines", ct_frame_get_lines);
    reg!("_CTFrameGetLineOrigins", ct_frame_get_line_origins);
    reg!("_CTRunDraw", ct_run_draw);
    reg!("_CTRunGetAttributes", ct_return_null);
    reg!("_CTRunGetStringRange", ct_run_get_string_range);
    reg!("_CTRunGetTypographicBounds", ct_run_get_typographic_bounds);
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct CFRangeCt {
    pub location: isize,
    pub length: isize,
}

pub extern "C" fn ct_framesetter_create_with_attr_str(attr_str: *const c_void) -> *mut c_void {
    ct_line_create_with_attributed_string(attr_str)
}

pub extern "C" fn ct_framesetter_create_frame(
    framesetter: *const c_void,
    _range: CFRangeCt,
    _path: *const c_void,
    _frame_attrs: *const c_void,
) -> *mut c_void {
    framesetter as *mut c_void
}

pub extern "C" fn ct_framesetter_suggest_frame_size(
    framesetter: *const c_void,
    _range: CFRangeCt,
    _frame_attrs: *const c_void,
    constraints: CGSize,
    fit_range: *mut CFRangeCt,
) -> CGSize {
    let mut ascent = 0.0f64;
    let mut descent = 0.0f64;
    let mut leading = 0.0f64;
    let w = ct_line_get_typographic_bounds(
        framesetter,
        &raw mut ascent,
        &raw mut descent,
        &raw mut leading,
    );
    if !fit_range.is_null() {
        unsafe { *fit_range = CFRangeCt { location: 0, length: 0 } };
    }
    CGSize {
        width: w.min(if constraints.width > 0.0 { constraints.width } else { w }),
        height: (ascent + descent + leading).max(16.0),
    }
}

pub extern "C" fn ct_frame_get_lines(_frame: *const c_void) -> *mut c_void {
    // Return null/empty safely (callers check count == 0)
    core::ptr::null_mut()
}

pub extern "C" fn ct_frame_get_line_origins(
    _frame: *const c_void,
    range: CFRangeCt,
    origins: *mut crate::coregraphics::CGPoint,
) {
    if origins.is_null() || range.length <= 0 {
        return;
    }
    for i in 0..range.length as usize {
        unsafe {
            *origins.add(i) = crate::coregraphics::CGPoint { x: 0.0, y: 0.0 };
        }
    }
}

pub extern "C" fn ct_line_get_image_bounds(
    line: *const c_void,
    _ctx: *const c_void,
) -> CGRect {
    ct_line_get_bounds_with_options(line, 0)
}

pub extern "C" fn ct_run_draw(_run: *const c_void, _ctx: *mut c_void, _range: CFRangeCt) {}

pub extern "C" fn ct_run_get_string_range(_run: *const c_void) -> CFRangeCt {
    CFRangeCt { location: 0, length: 0 }
}

pub extern "C" fn ct_run_get_typographic_bounds(
    _run: *const c_void,
    _range: CFRangeCt,
    ascent: *mut f64,
    descent: *mut f64,
    leading: *mut f64,
) -> f64 {
    if !ascent.is_null() {
        unsafe { *ascent = 11.0 };
    }
    if !descent.is_null() {
        unsafe { *descent = 3.0 };
    }
    if !leading.is_null() {
        unsafe { *leading = 0.0 };
    }
    0.0
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::coregraphics::{
        CG_POINT_ZERO, K_IOSURFACE_KEY_PTRS, cg_bitmap_context_create,
        cg_bitmap_context_get_data, cg_color_get_components, cg_color_get_constant_color,
        cg_context_release, cg_context_set_fill_color_with_color,
        cg_context_set_rgb_fill_color, cg_context_set_text_position,
    };

    #[test]
    fn ct_font_create_path_for_glyph_yields_outline_for_qt_addtext() {
        use crate::coregraphics::{
            CGAffineTransform, CGPathElement, cg_path_apply, cg_path_is_empty, cg_path_release,
        };
        assert_eq!(cg_path_is_empty(core::ptr::null()), 1);
        cg_path_apply(core::ptr::null(), core::ptr::null_mut(), None);

        extern "C" fn collect(info: *mut c_void, el: *const CGPathElement) {
            let v = unsafe { &mut *(info as *mut Vec<(i32, CGPoint)>) };
            let e = unsafe { &*el };
            let p = if e.ty == 4 {
                CGPoint::default()
            } else {
                let n = match e.ty {
                    2 => 1,
                    3 => 2,
                    _ => 0,
                };
                unsafe { *e.points.add(n) }
            };
            v.push((e.ty, p));
        }

        let font = ct_font_create_with_name(core::ptr::null(), 18.0, core::ptr::null());
        let chars: [u16; 1] = [b'A' as u16];
        let mut glyphs: [u16; 1] = [0];
        let _ = ct_font_get_glyphs_for_chars(font, chars.as_ptr(), glyphs.as_mut_ptr(), 1);
        if !ft_api().is_some_and(|f| f.outline_decompose.is_some()) || glyphs[0] == 0 {
            return;
        }

        let path = ct_font_create_path_for_glyph(font, glyphs[0], core::ptr::null());
        assert!(!path.is_null());
        assert_eq!(cg_path_is_empty(path), 0);
        let mut els: Vec<(i32, CGPoint)> = Vec::new();
        cg_path_apply(path, (&raw mut els) as *mut c_void, Some(collect));
        assert_eq!(els[0].0, 0);
        assert!(els.iter().any(|e| e.0 == 4));
        assert!(els.len() > 3);
        for (_, p) in &els {
            assert!(p.x >= -1.0 && p.x <= 19.0, "x out of range: {}", p.x);
            assert!(p.y >= -6.0 && p.y <= 19.0, "y out of range: {}", p.y);
        }
        let max_y = els.iter().map(|e| e.1.y).fold(f64::NEG_INFINITY, f64::max);
        assert!(max_y > 5.0, "expected y-up outline, max_y={max_y}");
        cg_path_release(path);

        let flip = CGAffineTransform {
            a: 1.0,
            b: 0.0,
            c: 0.0,
            d: -1.0,
            tx: 0.0,
            ty: 0.0,
        };
        let path2 = ct_font_create_path_for_glyph(font, glyphs[0], &raw const flip);
        let mut els2: Vec<(i32, CGPoint)> = Vec::new();
        cg_path_apply(path2, (&raw mut els2) as *mut c_void, Some(collect));
        let max_y2 = els2.iter().map(|e| e.1.y).fold(f64::NEG_INFINITY, f64::max);
        assert!(max_y2 < 1.0, "expected flipped outline, max_y={max_y2}");
        cg_path_release(path2);
    }

    #[test]
    fn freetype_maps_and_rasterizes_glyph_into_bitmap_context() {
        let font = ct_font_create_with_name(core::ptr::null(), 18.0, core::ptr::null());
        assert!(!font.is_null());
        assert!(ct_font_get_ascent(font) > 5.0);
        assert!(ct_font_get_descent(font) >= 0.0);

        let chars: [u16; 1] = [b'A' as u16];
        let mut glyphs: [u16; 1] = [0];
        let ok = ct_font_get_glyphs_for_chars(font, chars.as_ptr(), glyphs.as_mut_ptr(), 1);
        if ft_api().is_some() {
            assert_eq!(ok, 1);
            assert_ne!(glyphs[0], 0);
        }

        let mut adv = CGSize::default();
        let total = ct_font_get_advances_for_glyphs(font, 0, glyphs.as_ptr(), &raw mut adv, 1);
        assert!(total > 3.0);

        // Verify CGColorGetConstantColor(*kCGColorWhite) -> [1, 1, 1, 1]
        let white = cg_color_get_constant_color(K_IOSURFACE_KEY_PTRS[9].0);
        let comps = unsafe { core::slice::from_raw_parts(cg_color_get_components(white), 4) };
        assert_eq!(comps, &[1.0, 1.0, 1.0, 1.0]);

        let ctx = cg_bitmap_context_create(core::ptr::null_mut(), 32, 32, 8, 0, core::ptr::null(), 0);
        cg_context_set_rgb_fill_color(ctx, 1.0, 1.0, 1.0, 1.0);
        let pos = CGPoint { x: 4.0, y: 8.0 };
        ct_font_draw_glyphs(font, glyphs.as_ptr(), &raw const pos, 1, ctx);
        let data = cg_bitmap_context_get_data(ctx) as *const u8;
        let slice = unsafe { core::slice::from_raw_parts(data, 32 * 32 * 4) };
        let non_zero = slice.iter().filter(|&&b| b != 0).count();
        if ft_api().is_some() {
            assert!(non_zero > 10, "expected rasterized pixels for 'A', got {non_zero}");
        }
        cg_context_release(ctx);

        // Verify Qt's exact QCoreTextFontEngine::imageForGlyph sequence:
        // CGContextSetFillColorWithColor(white) + CGContextSetTextPosition(ctx, x, y) + CTFontDrawGlyphs(&CGPointZero)
        let qt_ctx = cg_bitmap_context_create(core::ptr::null_mut(), 32, 32, 8, 0, core::ptr::null(), 0);
        cg_context_set_fill_color_with_color(qt_ctx, white);
        cg_context_set_text_position(qt_ctx, 4.0, 8.0);
        ct_font_draw_glyphs(font, glyphs.as_ptr(), &raw const CG_POINT_ZERO, 1, qt_ctx);
        let qdata = cg_bitmap_context_get_data(qt_ctx) as *const u8;
        let qslice = unsafe { core::slice::from_raw_parts(qdata, 32 * 32 * 4) };
        let qnon_zero = qslice.iter().filter(|&&b| b != 0).count();
        if ft_api().is_some() {
            assert_eq!(qnon_zero, non_zero, "text_position + kCGColorWhite must match explicit white + pos");
        }
        cg_context_release(qt_ctx);
    }

    #[test]
    fn ct_line_metrics_and_draw_with_attr_bridge() {
        fn mock_attr_reader(
            ptr: *const c_void,
        ) -> Option<(Option<String>, Option<*const c_void>, Option<[f64; 4]>)> {
            if ptr.is_null() {
                None
            } else {
                Some((Some("Hi".to_string()), None, Some([1.0, 1.0, 1.0, 1.0])))
            }
        }
        crate::coregraphics::set_cf_attr_bridge(crate::coregraphics::CfAttrBridge {
            read_attr_string: mock_attr_reader,
        });

        let sentinel = 0x1000_0000usize as *const c_void;
        let line = ct_line_create_with_attributed_string(sentinel);
        assert!(!line.is_null());

        let mut asc = 0.0;
        let mut desc = 0.0;
        let mut lead = 0.0;
        let w = ct_line_get_typographic_bounds(line, &raw mut asc, &raw mut desc, &raw mut lead);
        assert!(w > 2.0);
        assert!(asc > 5.0);
        assert!(desc >= 0.0);

        let bounds = ct_line_get_bounds_with_options(line, 0);
        assert!((bounds.size.width - w).abs() < 1e-6);
        assert!(bounds.size.height > 5.0);

        let ctx = cg_bitmap_context_create(core::ptr::null_mut(), 48, 32, 8, 0, core::ptr::null(), 0);
        cg_context_set_text_position(ctx, 4.0, 10.0);
        ct_line_draw(line, ctx);
        let data = cg_bitmap_context_get_data(ctx) as *const u8;
        let slice = unsafe { core::slice::from_raw_parts(data, 48 * 32 * 4) };
        if ft_api().is_some() {
            assert!(slice.iter().filter(|&&b| b != 0).count() > 5);
        }
        cg_context_release(ctx);
    }
}
