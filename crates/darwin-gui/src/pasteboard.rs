//! ApplicationServices Pasteboard, IconServices (`IconRef` slab + `PlotIconRefInContext`),
//! Carbon TIS keyboard input sources, and MediaAccessibility shims.

use std::collections::HashMap;
use std::ffi::{c_int, c_void};
use std::sync::{LazyLock, Mutex};

use crate::coregraphics::{
    CGRect, cg_context_fill_rect, cg_context_restore_gstate, cg_context_save_gstate,
    cg_context_set_rgb_fill_color, is_valid_bitmap_ctx,
};

// ============================================================================
// ApplicationServices Pasteboard (`QCocoaIntegration` initializes this first!)
// ============================================================================

struct PasteboardObj {
    _id: u64,
}

pub extern "C" fn pasteboard_create(_name: *const c_void, out_pb: *mut *mut c_void) -> c_int {
    if !out_pb.is_null() {
        let obj = Box::into_raw(Box::new(PasteboardObj { _id: 1 })) as *mut c_void;
        unsafe { *out_pb = obj };
    }
    0 // noErr
}

pub extern "C" fn pasteboard_clear(_pb: *mut c_void) -> c_int {
    0
}

pub extern "C" fn pasteboard_synchronize(_pb: *mut c_void) -> u32 {
    0
}

pub extern "C" fn pasteboard_get_item_count(_pb: *mut c_void, out_cnt: *mut usize) -> c_int {
    if !out_cnt.is_null() {
        unsafe { *out_cnt = 0 };
    }
    0
}

pub extern "C" fn pasteboard_copy_item_flavors(
    _pb: *mut c_void,
    _item_id: *const c_void,
    out_arr: *mut *mut c_void,
) -> c_int {
    if !out_arr.is_null() {
        unsafe { *out_arr = core::ptr::null_mut() };
    }
    0
}

pub extern "C" fn pasteboard_copy_item_flavor_data(
    _pb: *mut c_void,
    _item_id: *const c_void,
    _flavor: *const c_void,
    out_data: *mut *mut c_void,
) -> c_int {
    if !out_data.is_null() {
        unsafe { *out_data = core::ptr::null_mut() };
    }
    -25130 // badPasteboardFlavorErr
}

pub extern "C" fn pasteboard_put_item_flavor() -> c_int {
    0
}

pub extern "C" fn pasteboard_copy_name(_pb: *mut c_void, out_name: *mut *mut c_void) -> c_int {
    if !out_name.is_null() {
        unsafe { *out_name = core::ptr::null_mut() };
    }
    0
}

pub extern "C" fn pasteboard_get_item_flavor_flags(
    pb: *mut c_void,
    _item_id: *const c_void,
    _flavor_type: *const c_void,
    out_flags: *mut u32,
) -> c_int {
    if !out_flags.is_null() {
        unsafe { *out_flags = 0 };
    }
    if pb.is_null() {
        return -50; // paramErr
    }
    -25130 // badPasteboardFlavorErr
}

// ============================================================================
// NSPasteboard / Host Wayland & X11 Clipboard Bridge
// ============================================================================

#[derive(Default)]
struct ClipboardState {
    change_count: isize,
    entries: HashMap<String, Vec<u8>>,
}

static CLIPBOARD_STATE: LazyLock<Mutex<ClipboardState>> =
    LazyLock::new(|| Mutex::new(ClipboardState::default()));

fn normalize_pboard_type(ty: &str) -> String {
    match ty {
        "NSStringPboardType" | "public.utf8-plain-text" | "public.plain-text" | "UTF8_STRING" | "text/plain" => {
            "public.utf8-plain-text".to_string()
        }
        other => other.to_string(),
    }
}

fn try_host_clipboard_write(text: &str) {
    if cfg!(test) || std::env::var_os("MACRUN_NO_HOST_CLIPBOARD").is_some() {
        return;
    }
    use std::io::Write;
    use std::process::{Command, Stdio};
    let try_cmd = |prog: &str, args: &[&str]| -> bool {
        if let Ok(mut child) = Command::new(prog)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(text.as_bytes());
            }
            let _ = child.wait();
            true
        } else {
            false
        }
    };
    if std::env::var_os("WAYLAND_DISPLAY").is_some() && try_cmd("wl-copy", &[]) {
        return;
    }
    if std::env::var_os("DISPLAY").is_some() {
        if !try_cmd("xclip", &["-selection", "clipboard"]) {
            let _ = try_cmd("xsel", &["--clipboard", "--input"]);
        }
    }
}

fn try_host_clipboard_read() -> Option<String> {
    if cfg!(test) || std::env::var_os("MACRUN_NO_HOST_CLIPBOARD").is_some() {
        return None;
    }
    use std::process::Command;
    let try_cmd = |prog: &str, args: &[&str]| -> Option<String> {
        let out = Command::new(prog).args(args).output().ok()?;
        if out.status.success() {
            String::from_utf8(out.stdout).ok()
        } else {
            None
        }
    };
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        if let Some(s) = try_cmd("wl-paste", &["--no-newline"]) {
            return Some(s);
        }
    }
    if std::env::var_os("DISPLAY").is_some() {
        if let Some(s) = try_cmd("xclip", &["-selection", "clipboard", "-o"]) {
            return Some(s);
        }
        if let Some(s) = try_cmd("xsel", &["--clipboard", "--output"]) {
            return Some(s);
        }
    }
    None
}

pub fn clipboard_clear() -> isize {
    let mut g = CLIPBOARD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    g.entries.clear();
    g.change_count += 1;
    g.change_count
}

pub fn clipboard_change_count() -> isize {
    CLIPBOARD_STATE
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .change_count
}

pub fn clipboard_set_data(pboard_type: &str, data: &[u8]) -> bool {
    let norm = normalize_pboard_type(pboard_type);
    if norm == "public.utf8-plain-text" {
        if let Ok(s) = std::str::from_utf8(data) {
            try_host_clipboard_write(s);
        }
    }
    let mut g = CLIPBOARD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    g.entries.insert(norm, data.to_vec());
    if pboard_type != "public.utf8-plain-text" {
        g.entries.insert(pboard_type.to_string(), data.to_vec());
    }
    g.change_count += 1;
    true
}

pub fn clipboard_get_data(pboard_type: &str) -> Option<Vec<u8>> {
    let norm = normalize_pboard_type(pboard_type);
    {
        let g = CLIPBOARD_STATE.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(v) = g.entries.get(&norm).or_else(|| g.entries.get(pboard_type)) {
            return Some(v.clone());
        }
    }
    if norm == "public.utf8-plain-text" {
        if let Some(s) = try_host_clipboard_read() {
            return Some(s.into_bytes());
        }
    }
    None
}

pub fn clipboard_types() -> Vec<String> {
    let g = CLIPBOARD_STATE.lock().unwrap_or_else(|e| e.into_inner());
    g.entries.keys().cloned().collect()
}

// ============================================================================
// IconServices (`IconRef` slab + `PlotIconRefInContext`)
// ============================================================================

#[derive(Debug, Clone, Copy)]
struct IconRefObj {
    creator: u32,
    icon_type: u32,
    refs: usize,
}

static ICON_REFS: LazyLock<Mutex<HashMap<usize, IconRefObj>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

pub fn lookup_icon_ref(icon_ref: *const c_void) -> Option<(u32, u32)> {
    if icon_ref.is_null() {
        return None;
    }
    ICON_REFS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&(icon_ref as usize))
        .map(|obj| (obj.creator, obj.icon_type))
}

pub extern "C" fn get_icon_ref(
    _v_ref_num: i16,
    creator: u32,
    icon_type: u32,
    the_icon_ref: *mut *mut c_void,
) -> c_int {
    if the_icon_ref.is_null() {
        return -50; // paramErr
    }
    let handle = Box::into_raw(Box::new(0x4943_4f4e_5245_465fu64)) as *mut c_void;
    ICON_REFS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(
            handle as usize,
            IconRefObj {
                creator,
                icon_type,
                refs: 1,
            },
        );
    unsafe { *the_icon_ref = handle };
    0 // noErr
}

pub extern "C" fn acquire_icon_ref(icon_ref: *mut c_void) -> c_int {
    if icon_ref.is_null() {
        return -50;
    }
    let mut guard = ICON_REFS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(obj) = guard.get_mut(&(icon_ref as usize)) {
        obj.refs = obj.refs.saturating_add(1);
        0
    } else {
        -2580 // invalidIconRefErr
    }
}

pub extern "C" fn release_icon_ref(icon_ref: *mut c_void) -> c_int {
    if icon_ref.is_null() {
        return -50;
    }
    let mut guard = ICON_REFS.lock().unwrap_or_else(|e| e.into_inner());
    let key = icon_ref as usize;
    let should_free = if let Some(obj) = guard.get_mut(&key) {
        if obj.refs > 1 {
            obj.refs -= 1;
            false
        } else {
            guard.remove(&key);
            true
        }
    } else {
        return -2580; // invalidIconRefErr
    };
    drop(guard);
    if should_free {
        unsafe { drop(Box::from_raw(icon_ref as *mut u64)) };
    }
    0
}

pub extern "C" fn plot_icon_ref_in_context(
    ctx: *mut c_void,
    rect: *const CGRect,
    _align: i16,
    _transform: i16,
    _label_color: *const c_void,
    _flags: u32,
    icon_ref: *const c_void,
) -> c_int {
    if rect.is_null() || icon_ref.is_null() {
        return -50; // paramErr
    }
    let Some((_creator, icon_type)) = lookup_icon_ref(icon_ref) else {
        return -2580; // invalidIconRefErr
    };
    if is_valid_bitmap_ctx(ctx) {
        let r = unsafe { *rect };
        if r.size.width.is_finite()
            && r.size.height.is_finite()
            && r.size.width > 0.0
            && r.size.height > 0.0
        {
            cg_context_save_gstate(ctx);
            let tint = ((icon_type & 0xff) as f64) / 255.0 * 0.25 + 0.45;
            cg_context_set_rgb_fill_color(ctx, tint * 0.7, tint * 0.8, tint, 0.85);
            let inset_x = (r.size.width * 0.125).min(4.0);
            let inset_y = (r.size.height * 0.125).min(4.0);
            let inner = CGRect {
                origin: crate::coregraphics::CGPoint {
                    x: r.origin.x + inset_x,
                    y: r.origin.y + inset_y,
                },
                size: crate::coregraphics::CGSize {
                    width: (r.size.width - 2.0 * inset_x).max(1.0),
                    height: (r.size.height - 2.0 * inset_y).max(1.0),
                },
            };
            cg_context_fill_rect(ctx, inner);
            cg_context_restore_gstate(ctx);
        }
    }
    0 // noErr
}

// ============================================================================
// Carbon TIS (Text Input Sources), Keyboard Layout & MediaAccessibility
// ============================================================================

static DUMMY_TIS_SOURCE: usize = 0x5449_5301;
static K_TIS_TOKENS: [usize; 3] = [201, 202, 203];

fn carbon_return_zero() -> c_int {
    0
}

fn carbon_return_null() -> *mut c_void {
    core::ptr::null_mut()
}

pub extern "C" fn lm_get_kbd_type() -> u8 {
    40 // ANSI US keyboard
}

pub extern "C" fn tis_copy_current_keyboard() -> *mut c_void {
    (&raw const DUMMY_TIS_SOURCE) as *mut c_void
}

pub extern "C" fn tis_get_input_source_property(
    _src: *const c_void,
    _key: *const c_void,
) -> *const c_void {
    core::ptr::null()
}

pub extern "C" fn ma_caption_get_float_zero() -> f64 {
    0.0
}

pub extern "C" fn ma_caption_get_relative_size() -> f64 {
    1.0
}

pub fn register_symbols(s: &mut HashMap<&'static str, usize>) {
    macro_rules! reg {
        ($name:expr, $ptr:expr) => {
            s.insert($name, $ptr as *const () as usize);
        };
    }

    // Pasteboard
    reg!("_PasteboardCreate", pasteboard_create);
    reg!("_PasteboardClear", pasteboard_clear);
    reg!("_PasteboardSynchronize", pasteboard_synchronize);
    reg!("_PasteboardGetItemCount", pasteboard_get_item_count);
    reg!("_PasteboardCopyItemFlavors", pasteboard_copy_item_flavors);
    reg!("_PasteboardCopyItemFlavorData", pasteboard_copy_item_flavor_data);
    reg!("_PasteboardPutItemFlavor", pasteboard_put_item_flavor);
    reg!("_PasteboardCopyName", pasteboard_copy_name);
    reg!("_PasteboardSetPromiseKeeper", pasteboard_put_item_flavor);
    reg!("_PasteboardGetItemIdentifier", pasteboard_put_item_flavor);
    reg!("_PasteboardGetPasteLocation", pasteboard_put_item_flavor);
    reg!("_PasteboardCopyPasteLocation", pasteboard_put_item_flavor);
    reg!("_PasteboardResolvePromises", pasteboard_put_item_flavor);
    reg!("_PasteboardCopyItemFlavorFlags", pasteboard_put_item_flavor);
    reg!("_PasteboardGetItemFlavorFlags", pasteboard_get_item_flavor_flags);

    // IconServices
    reg!("_GetIconRef", get_icon_ref);
    reg!("_AcquireIconRef", acquire_icon_ref);
    reg!("_ReleaseIconRef", release_icon_ref);
    reg!("_PlotIconRefInContext", plot_icon_ref_in_context);

    // Carbon TIS & Keyboard
    reg!("_LMGetKbdType", lm_get_kbd_type);
    reg!("_LMGetKbdLast", carbon_return_zero);
    reg!("_KBGetLayoutType", carbon_return_zero);
    reg!("_GetCurrentKeyModifiers", carbon_return_zero);
    reg!("_DisableSecureEventInput", carbon_return_zero);
    reg!("_EnableSecureEventInput", carbon_return_zero);
    reg!("_TSMRemoveDocumentProperty", carbon_return_zero);
    reg!("_TSMSetDocumentProperty", carbon_return_zero);
    reg!("_TISCopyCurrentKeyboardInputSource", tis_copy_current_keyboard);
    reg!("_TISCopyCurrentKeyboardLayoutInputSource", tis_copy_current_keyboard);
    reg!("_TISCopyCurrentASCIICapableKeyboardLayoutInputSource", tis_copy_current_keyboard);
    reg!("_TISCopyInputMethodKeyboardLayoutOverride", carbon_return_null);
    reg!("_TISCreateASCIICapableInputSourceList", carbon_return_null);
    reg!("_TISGetInputSourceProperty", tis_get_input_source_property);
    reg!("_kTISPropertyLocalizedName", &raw const K_TIS_TOKENS[0]);
    reg!("_kTISPropertyUnicodeKeyLayoutData", &raw const K_TIS_TOKENS[1]);
    reg!("_kTISPropertyInputSourceLanguages", &raw const K_TIS_TOKENS[2]);

    // MediaAccessibility
    reg!("_MACaptionAppearanceCopyBackgroundColor", carbon_return_null);
    reg!("_MACaptionAppearanceCopyFontDescriptorForStyle", carbon_return_null);
    reg!("_MACaptionAppearanceCopyForegroundColor", carbon_return_null);
    reg!("_MACaptionAppearanceCopyWindowColor", carbon_return_null);
    reg!("_MACaptionAppearanceGetBackgroundOpacity", carbon_return_zero);
    reg!("_MACaptionAppearanceGetForegroundOpacity", carbon_return_zero);
    reg!("_MACaptionAppearanceGetTextEdgeStyle", carbon_return_zero);
    reg!("_MACaptionAppearanceGetWindowOpacity", carbon_return_zero);
    reg!("_MACaptionAppearanceGetRelativeCharacterSize", ma_caption_get_relative_size);
    reg!("_MACaptionAppearanceGetWindowRoundedCornerRadius", ma_caption_get_float_zero);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn icon_ref_slab_plot_and_pasteboard_flags_work() {
        let mut icon: *mut c_void = core::ptr::null_mut();
        assert_eq!(get_icon_ref(0, 0x4150_504c, 0x6765_6e72, &raw mut icon), 0);
        assert!(!icon.is_null());
        assert_eq!(lookup_icon_ref(icon), Some((0x4150_504c, 0x6765_6e72)));

        assert_eq!(acquire_icon_ref(icon), 0);
        assert_eq!(release_icon_ref(icon), 0);
        assert!(lookup_icon_ref(icon).is_some());

        let ctx = crate::coregraphics::cg_bitmap_context_create(
            core::ptr::null_mut(),
            32,
            32,
            8,
            0,
            core::ptr::null(),
            0,
        );
        let rect = CGRect {
            origin: crate::coregraphics::CGPoint { x: 0.0, y: 0.0 },
            size: crate::coregraphics::CGSize {
                width: 32.0,
                height: 32.0,
            },
        };
        assert_eq!(
            plot_icon_ref_in_context(ctx, &raw const rect, 0, 0, core::ptr::null(), 0, icon),
            0
        );
        let data = crate::coregraphics::cg_bitmap_context_get_data(ctx) as *const u8;
        let pixels = unsafe { core::slice::from_raw_parts(data, 32 * 32 * 4) };
        assert!(pixels.iter().any(|&b| b != 0));
        assert_eq!(
            plot_icon_ref_in_context(
                core::ptr::null_mut(),
                &raw const rect,
                0,
                0,
                core::ptr::null(),
                0,
                icon,
            ),
            0
        );
        crate::coregraphics::cg_context_release(ctx);

        assert_eq!(release_icon_ref(icon), 0);
        assert!(lookup_icon_ref(icon).is_none());
        assert_ne!(release_icon_ref(icon), 0);

        let mut pb: *mut c_void = core::ptr::null_mut();
        assert_eq!(pasteboard_create(core::ptr::null(), &raw mut pb), 0);
        let mut flags = 0xdead_beefu32;
        assert_eq!(
            pasteboard_get_item_flavor_flags(pb, core::ptr::null(), core::ptr::null(), &raw mut flags),
            -25130
        );
        assert_eq!(flags, 0);
    }
}
