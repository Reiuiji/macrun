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

mod registry;
mod font_api;
mod glyphs;
mod ctline;

#[cfg(test)]
mod tests;

pub use registry::*;
pub use font_api::*;
pub use glyphs::*;
pub use ctline::*;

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
