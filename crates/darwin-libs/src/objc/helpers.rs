use super::*;

pub(super) extern "C" fn objc_return_one_f64() -> f64 {
    1.0
}

pub(super) extern "C" fn objc_window_alpha_value(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    WINDOW_ALPHA.lock().get(&(self_obj as usize)).copied().unwrap_or(1.0)
}

pub(super) extern "C" fn objc_identity_cgsize(
    _self_obj: *mut c_void,
    _sel: *const c_char,
    s: darwin_gui::coregraphics::CGSize,
) -> darwin_gui::coregraphics::CGSize {
    s
}

pub(super) extern "C" fn objc_event_location_in_window(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> darwin_gui::coregraphics::CGPoint {
    if is_ns_event(self_obj) {
        unsafe { (*(self_obj as *const NsEventObj)).location_in_window }
    } else {
        darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 }
    }
}

pub(super) extern "C" fn objc_event_delta_y(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    if is_ns_event(self_obj) {
        unsafe { (*(self_obj as *const NsEventObj)).delta_y }
    } else {
        0.0
    }
}

pub(super) extern "C" fn objc_event_delta_zero(_self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    0.0
}

pub(super) extern "C" fn objc_event_timestamp(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    if is_ns_event(self_obj) {
        unsafe { (*(self_obj as *const NsEventObj)).timestamp }
    } else {
        event_timestamp_secs()
    }
}


pub(super) fn current_cf_absolute_time() -> f64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs_f64() - NSDATE_EPOCH_OFFSET)
        .unwrap_or(0.0)
}

pub(super) fn ns_date_abs_time(obj: usize) -> Option<f64> {
    if obj == 0 {
        return None;
    }
    if obj == (&raw const NSDATE_DISTANT_FUTURE_SINGLETON) as usize {
        return Some(NSDATE_DISTANT_FUTURE);
    }
    if obj == (&raw const NSDATE_DISTANT_PAST_SINGLETON) as usize {
        return Some(NSDATE_DISTANT_PAST);
    }
    if let Some(t) = NSDATES.lock().get(&obj).copied()
    {
        return Some(t);
    }
    if is_valid_ptr(obj)
        && cf::cf_get_type_id(obj as *const c_void) == cf::cf_date_get_type_id()
    {
        return Some(cf::cf_date_get_absolute_time(obj as *const c_void));
    }
    None
}

pub(super) fn ns_date_to_timeout_secs(date_obj: usize) -> f64 {
    let Some(target) = ns_date_abs_time(date_obj) else {
        return 0.0;
    };
    let delta = target - current_cf_absolute_time();
    if delta.is_finite() && delta > 0.0 {
        delta
    } else {
        0.0
    }
}

pub(super) fn alloc_ns_date_with_abs_time(cls_hint: *mut c_void, abs_time: f64) -> *mut c_void {
    let cls = if !cls_hint.is_null() && is_objc_class(cls_hint) {
        cls_hint
    } else {
        (&raw const OBJC_CLASS_NSDATE) as *mut c_void
    };
    let obj = objc_alloc(cls);
    if !obj.is_null() {
        NSDATES.lock()
            .insert(obj as usize, abs_time);
    }
    obj
}

pub(super) fn is_ns_date_receiver(obj: *const c_void) -> bool {
    if !is_valid_ptr(obj as usize) {
        return false;
    }
    let target = (&raw const OBJC_CLASS_NSDATE) as *const c_void;
    if obj == target
        || obj as usize == (&raw const NSDATE_DISTANT_FUTURE_SINGLETON) as usize
        || obj as usize == (&raw const NSDATE_DISTANT_PAST_SINGLETON) as usize
    {
        return true;
    }
    if NSDATES.with(|m| m.contains_key(&(obj as usize)))
    {
        return true;
    }
    objc_opt_is_kind_of_class(obj, target) != 0
}

pub(super) fn is_ns_runloop_receiver(obj: *const c_void) -> bool {
    if !is_valid_ptr(obj as usize) {
        return false;
    }
    let target = (&raw const OBJC_CLASS_NSRUNLOOP) as *const c_void;
    if obj == target {
        return true;
    }
    if NSRUNLOOPS.with(|m| m.contains_key(&(obj as usize)))
    {
        return true;
    }
    objc_opt_is_kind_of_class(obj, target) != 0
}

pub(super) fn main_ns_runloop() -> *mut c_void {
    let cached = MAIN_NSRUNLOOP.load(Ordering::Acquire);
    if cached != 0 {
        return cached as *mut c_void;
    }
    let obj = objc_alloc((&raw const OBJC_CLASS_NSRUNLOOP) as *mut c_void);
    if obj.is_null() {
        return core::ptr::null_mut();
    }
    let cf_rl = cf::cf_run_loop_get_main() as usize;
    NSRUNLOOPS.lock()
        .insert(obj as usize, cf_rl);
    match MAIN_NSRUNLOOP.compare_exchange(0, obj as usize, Ordering::AcqRel, Ordering::Acquire) {
        Ok(_) => obj,
        Err(existing) => existing as *mut c_void,
    }
}

pub(super) fn current_ns_runloop() -> *mut c_void {
    if cf::is_main_thread() {
        return main_ns_runloop();
    }
    THREAD_NSRUNLOOP.with(|slot| {
        let existing = slot.get();
        if existing != 0 {
            return existing as *mut c_void;
        }
        let obj = objc_alloc((&raw const OBJC_CLASS_NSRUNLOOP) as *mut c_void);
        if obj.is_null() {
            return core::ptr::null_mut();
        }
        let cf_rl = cf::cf_run_loop_get_current() as usize;
        NSRUNLOOPS.lock()
            .insert(obj as usize, cf_rl);
        slot.set(obj as usize);
        obj
    })
}

pub(super) fn cf_runloop_for_nsrunloop(obj: *mut c_void) -> *mut c_void {
    if !obj.is_null() {
        if let Some(rl) = NSRUNLOOPS.lock().get(&(obj as usize)).copied()
        {
            if rl != 0 {
                return rl as *mut c_void;
            }
        }
    }
    cf::cf_run_loop_get_current()
}

pub(super) extern "C" fn objc_date_with_time_interval_since_now(
    self_obj: *mut c_void,
    _sel: *const c_char,
    secs: f64,
) -> *mut c_void {
    alloc_ns_date_with_abs_time(self_obj, current_cf_absolute_time() + secs)
}

pub(super) extern "C" fn objc_init_with_time_interval_since_now(
    self_obj: *mut c_void,
    _sel: *const c_char,
    secs: f64,
) -> *mut c_void {
    if !self_obj.is_null() && !is_objc_class(self_obj) {
        NSDATES.lock()
            .insert(self_obj as usize, current_cf_absolute_time() + secs);
    }
    self_obj
}

pub(super) extern "C" fn objc_date_with_time_interval_since_ref(
    self_obj: *mut c_void,
    _sel: *const c_char,
    secs: f64,
) -> *mut c_void {
    alloc_ns_date_with_abs_time(self_obj, secs)
}

pub(super) extern "C" fn objc_init_with_time_interval_since_ref(
    self_obj: *mut c_void,
    _sel: *const c_char,
    secs: f64,
) -> *mut c_void {
    if !self_obj.is_null() && !is_objc_class(self_obj) {
        NSDATES.lock()
            .insert(self_obj as usize, secs);
    }
    self_obj
}

pub(super) extern "C" fn objc_date_with_time_interval_since_1970(
    self_obj: *mut c_void,
    _sel: *const c_char,
    secs: f64,
) -> *mut c_void {
    alloc_ns_date_with_abs_time(self_obj, secs - NSDATE_EPOCH_OFFSET)
}

pub(super) extern "C" fn objc_init_with_time_interval_since_1970(
    self_obj: *mut c_void,
    _sel: *const c_char,
    secs: f64,
) -> *mut c_void {
    if !self_obj.is_null() && !is_objc_class(self_obj) {
        NSDATES.lock()
            .insert(self_obj as usize, secs - NSDATE_EPOCH_OFFSET);
    }
    self_obj
}

pub(super) extern "C" fn objc_date_with_time_interval_since_date(
    self_obj: *mut c_void,
    _sel: *const c_char,
    secs: f64,
    since_date: *mut c_void,
) -> *mut c_void {
    let base = ns_date_abs_time(since_date as usize).unwrap_or_else(current_cf_absolute_time);
    alloc_ns_date_with_abs_time(self_obj, base + secs)
}

pub(super) extern "C" fn objc_init_with_time_interval_since_date(
    self_obj: *mut c_void,
    _sel: *const c_char,
    secs: f64,
    since_date: *mut c_void,
) -> *mut c_void {
    if !self_obj.is_null() && !is_objc_class(self_obj) {
        let base = ns_date_abs_time(since_date as usize).unwrap_or_else(current_cf_absolute_time);
        NSDATES.lock()
            .insert(self_obj as usize, base + secs);
    }
    self_obj
}

pub(super) extern "C" fn objc_time_interval_since_now(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    ns_date_abs_time(self_obj as usize)
        .map(|t| t - current_cf_absolute_time())
        .unwrap_or(0.0)
}

pub(super) extern "C" fn objc_time_interval_since_ref(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    if is_objc_class(self_obj) {
        current_cf_absolute_time()
    } else {
        ns_date_abs_time(self_obj as usize).unwrap_or(0.0)
    }
}

pub(super) extern "C" fn objc_time_interval_since_1970(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    ns_date_abs_time(self_obj as usize)
        .map(|t| t + NSDATE_EPOCH_OFFSET)
        .unwrap_or(0.0)
}

pub(super) extern "C" fn objc_time_interval_since_date(
    self_obj: *mut c_void,
    _sel: *const c_char,
    other: *mut c_void,
) -> f64 {
    match (
        ns_date_abs_time(self_obj as usize),
        ns_date_abs_time(other as usize),
    ) {
        (Some(a), Some(b)) => a - b,
        _ => 0.0,
    }
}

pub extern "C" fn objc_system_uptime(_self: *mut c_void, _sel: *const c_char) -> f64 {
    pub(super) static BOOT: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    let start = BOOT.get_or_init(std::time::Instant::now);
    // Start from a realistic non-zero uptime (1000s) so deltas and > 0 checks both behave like macOS.
    1000.0 + start.elapsed().as_secs_f64()
}

pub(super) fn read_ns_number_f64(obj: *mut c_void) -> Option<f64> {
    if !is_valid_ptr(obj as usize) || is_objc_class(obj) {
        return None;
    }
    let mut out_f64: f64 = 0.0;
    if cf::cf_number_get_value(obj, 13, (&raw mut out_f64) as *mut c_void) != 0 {
        return Some(out_f64);
    }
    let isa = unsafe { *(obj as *const usize) };
    if isa == (&raw const crate::objc_extra::OBJC_CLASS_NSCONSTANTDOUBLENUMBER) as usize {
        return Some(unsafe { *((obj as *const u8).add(8) as *const f64) });
    }
    if isa == (&raw const crate::objc_extra::OBJC_CLASS_NSCONSTANTFLOATNUMBER) as usize {
        return Some(unsafe { *((obj as *const u8).add(8) as *const f32) } as f64);
    }
    if isa == (&raw const OBJC_CLASS_NSCONSTANTINTNUM) as usize {
        return Some(unsafe { *((obj as *const u8).add(16) as *const i64) } as f64);
    }
    if let Some(s) = cf::read_cf_string(obj) {
        if let Ok(v) = s.trim().parse::<f64>() {
            return Some(v);
        }
    }
    None
}

pub(super) extern "C" fn objc_number_double_value(self_obj: *mut c_void, _sel: *const c_char) -> f64 {
    if let Some((v, _)) = super::dispatch::foundation_ext_real::MEASUREMENTS.lock().get(&(self_obj as usize)).copied() {
        return v;
    }
    if let Some(v) = read_ns_number_f64(self_obj) {
        return v;
    }
    let key = CELL_TO_CONTROL
        .lock()
        .get(&(self_obj as usize))
        .copied()
        .unwrap_or(self_obj as usize);
    if let Some(v) = CONTROL_NUMERIC_VALUES.lock().get(&key).copied() {
        return v;
    }
    if let Some(t) = NIB_VIEW_META.lock().get(&key).map(|m| m.title.clone()) {
        if let Ok(v) = t.trim().parse::<f64>() {
            return v;
        }
    }
    0.0
}

pub(super) extern "C" fn objc_number_float_value(self_obj: *mut c_void, _sel: *const c_char) -> f32 {
    objc_number_double_value(self_obj, _sel) as f32
}

pub(super) static CONTROL_MIN_MAX: crate::StateMap<usize, (Option<f64>, Option<f64>)> =
    crate::StateMap::new();

pub(super) extern "C" fn objc_control_set_min_value(
    self_obj: *mut c_void,
    _sel: *const c_char,
    val: f64,
) {
    if !self_obj.is_null() && val.is_finite() {
        CONTROL_MIN_MAX
            .lock()
            .entry(self_obj as usize)
            .or_default()
            .0 = Some(val);
    }
}

pub(super) extern "C" fn objc_control_set_max_value(
    self_obj: *mut c_void,
    _sel: *const c_char,
    val: f64,
) {
    if !self_obj.is_null() && val.is_finite() {
        CONTROL_MIN_MAX
            .lock()
            .entry(self_obj as usize)
            .or_default()
            .1 = Some(val);
    }
}

pub(super) fn set_control_numeric_value(self_obj: *mut c_void, val: f64) {
    if self_obj.is_null() {
        return;
    }
    let mut v = if val.is_finite() { val } else { 0.0 };
    let target_key = CELL_TO_CONTROL
        .lock()
        .get(&(self_obj as usize))
        .copied()
        .unwrap_or(self_obj as usize);
    if let Some((min_v, max_v)) = CONTROL_MIN_MAX.lock().get(&target_key).copied() {
        if let Some(lo) = min_v {
            if v < lo {
                v = lo;
            }
        }
        if let Some(hi) = max_v {
            if v > hi {
                v = hi;
            }
        }
    }
    CONTROL_NUMERIC_VALUES.lock().insert(target_key, v);
    let text = if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    };
    {
        let mut guard = NIB_VIEW_META.lock();
        if let Some(meta) = guard.get_mut(&target_key) {
            meta.title = text;
        }
    }
    let num = cf::cf_number_create(core::ptr::null(), 6, (&raw const v) as *const c_void);
    propagate_reverse_binding(target_key as *mut c_void, "value", num);
    if let Some(win) = VIEW_TO_WINDOW.lock().get(&target_key).copied() {
        mark_window_dirty(win);
    }
}

pub(super) extern "C" fn objc_control_set_double_value(
    self_obj: *mut c_void,
    _sel: *const c_char,
    val: f64,
) {
    set_control_numeric_value(self_obj, val);
}

pub(super) extern "C" fn objc_control_set_float_value(
    self_obj: *mut c_void,
    _sel: *const c_char,
    val: f32,
) {
    set_control_numeric_value(self_obj, val as f64);
}

pub(super) extern "C" fn objc_defaults_double_for_key(
    self_obj: *mut c_void,
    _sel: *const c_char,
    key: *const c_void,
) -> f64 {
    let app_id = super::dispatch::user_defaults_app_id(self_obj).unwrap_or(core::ptr::null());
    let v = cf::cf_preferences_copy_app_value(key, app_id);
    if v.is_null() {
        return 0.0;
    }
    read_ns_number_f64(v).unwrap_or(0.0)
}

pub(super) extern "C" fn objc_defaults_float_for_key(
    self_obj: *mut c_void,
    sel: *const c_char,
    key: *const c_void,
) -> f32 {
    objc_defaults_double_for_key(self_obj, sel, key) as f32
}

pub(super) extern "C" fn objc_defaults_set_double_for_key(
    self_obj: *mut c_void,
    _sel: *const c_char,
    val: f64,
    key: *const c_void,
) {
    let app_id = super::dispatch::user_defaults_app_id(self_obj).unwrap_or(core::ptr::null());
    let num = cf::cf_number_create(core::ptr::null(), 6, (&raw const val) as *const c_void);
    cf::cf_preferences_set_value(
        key,
        num,
        app_id,
        core::ptr::null(),
        core::ptr::null(),
    );
    let _ = cf::cf_preferences_synchronize(app_id, core::ptr::null(), core::ptr::null());
}

pub(super) extern "C" fn objc_defaults_set_float_for_key(
    self_obj: *mut c_void,
    sel: *const c_char,
    val: f32,
    key: *const c_void,
) {
    objc_defaults_set_double_for_key(self_obj, sel, val as f64, key);
}

pub(super) extern "C" fn objc_system_font_size_for_control_size(
    _self_obj: *mut c_void,
    _sel: *const c_char,
    control_size: usize,
) -> f64 {
    match control_size {
        1 => 11.0, // NSControlSizeSmall
        2 => 9.0,  // NSControlSizeMini
        3 => 16.0, // NSControlSizeLarge
        _ => 13.0, // NSControlSizeRegular
    }
}

pub(super) extern "C" fn objc_scroller_width(
    _self_obj: *mut c_void,
    _sel: *const c_char,
    control_size: usize,
    _style: usize,
) -> f64 {
    if control_size == 1 { 11.0 } else { 15.0 }
}

pub(super) extern "C" fn objc_view_content_size(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> darwin_gui::coregraphics::CGSize {
    WINDOW_FRAMES.lock().get(&(self_obj as usize)).copied()
        .map(|r| r.size)
        .unwrap_or(darwin_gui::coregraphics::CGSize { width: 0.0, height: 0.0 })
}

pub(super) extern "C" fn objc_intrinsic_content_size(
    _self_obj: *mut c_void,
    _sel: *const c_char,
) -> darwin_gui::coregraphics::CGSize {
    // NSViewNoIntrinsicMetric = -1.0
    darwin_gui::coregraphics::CGSize { width: -1.0, height: -1.0 }
}

pub(super) extern "C" fn objc_set_time_range_imp(
    self_obj: *mut c_void,
    _sel: *const c_char,
    range: crate::media::CMTimeRange,
) {
    crate::avfoundation::av_set_time_range(self_obj as usize, range);
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct NsRangeAbi {
    pub(super) location: usize,
    pub(super) length: usize,
}

pub(super) extern "C" fn objc_string_range_of_string(
    self_obj: *mut c_void,
    sel: *const c_char,
    needle: *mut c_void,
    options: usize,
) -> NsRangeAbi {
    const NS_NOT_FOUND: usize = 0x7fff_ffff_ffff_ffff;
    let Some(hay) = cf::read_cf_string(self_obj) else {
        return NsRangeAbi { location: NS_NOT_FOUND, length: 0 };
    };
    let Some(sub) = cf::read_cf_string(needle) else {
        return NsRangeAbi { location: NS_NOT_FOUND, length: 0 };
    };
    if sub.is_empty() {
        return NsRangeAbi { location: NS_NOT_FOUND, length: 0 };
    }
    let case_insensitive = sel_str(sel) == "rangeOfString:options:" && (options & 1) != 0;
    let found_byte = if case_insensitive {
        hay.to_lowercase().find(&sub.to_lowercase())
    } else {
        hay.find(&sub)
    };
    if let Some(byte_idx) = found_byte {
        let utf16_loc = hay[..byte_idx].encode_utf16().count();
        let utf16_len = sub.encode_utf16().count();
        NsRangeAbi { location: utf16_loc, length: utf16_len }
    } else {
        NsRangeAbi { location: NS_NOT_FOUND, length: 0 }
    }
}


pub(super) fn ensure_view_layer(view: *mut c_void) -> *mut c_void {
    if view.is_null() || is_objc_class(view) {
        return core::ptr::null_mut();
    }
    if let Some(&existing) = VIEW_LAYERS.lock().get(&(view as usize))
    {
        return existing as *mut c_void;
    }
    // Note: check makeBackingLayer outside any lock to prevent re-entrant deadlocks.
    let make_imp = resolve_macho_imp(view, c"makeBackingLayer".as_ptr());
    let layer = if make_imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
            unsafe { core::mem::transmute(make_imp) };
        f(view, sel_register_name(c"makeBackingLayer".as_ptr()))
    } else {
        core::ptr::null_mut()
    };
    let layer = if layer.is_null() {
        objc_alloc((&raw const OBJC_CLASS_CALAYER) as *mut c_void)
    } else {
        layer
    };
    if !layer.is_null() {
        VIEW_LAYERS.lock()
            .insert(view as usize, layer as usize);
        LAYER_TO_VIEW.lock()
            .insert(layer as usize, view as usize);
        LAYER_DELEGATES.lock()
            .insert(layer as usize, view as usize);
    }
    layer
}

pub(super) fn mark_layer_dirty(layer: usize) {
    if !is_valid_ptr(layer) {
        return;
    }
    let mut dirty = DIRTY_LAYERS.lock().unwrap();
    if !dirty.contains(&layer) {
        dirty.push(layer);
    }
}

#[derive(Clone)]
pub(super) struct NibControlEntry {
    pub(super) view: usize,
    pub(super) kind: crate::nib::NibViewKind,
    pub(super) class_name: String,
    pub(super) title: String,
    pub(super) image_name: String,
    pub(super) bordered: bool,
    pub(super) is_default: bool,
    pub(super) segments: Vec<String>,
    pub(super) columns: Vec<(String, f64)>,
    pub(super) x: f64,
    pub(super) y: f64,
    pub(super) w: f64,
    pub(super) h: f64,
    pub(super) font_size: f64,
    pub(super) alignment: u8,
    pub(super) action: usize,
    pub(super) target: usize,
}

#[derive(Clone)]
pub(super) struct NibViewMeta {
    pub(super) kind: crate::nib::NibViewKind,
    pub(super) class_name: String,
    pub(super) title: String,
    pub(super) image_name: String,
    pub(super) bordered: bool,
    pub(super) is_default: bool,
    pub(super) is_vertical: bool,
    pub(super) segments: Vec<String>,
    pub(super) columns: Vec<(String, f64)>,
    pub(super) font_size: f64,
    pub(super) alignment: u8,
    pub(super) action: usize,
    pub(super) target: usize,
}

pub(super) static NIB_WINDOW_CONTROLS: crate::StateMap<usize, Vec<NibControlEntry>> = crate::StateMap::new();
pub(super) static NIB_VIEW_META: crate::StateMap<usize, NibViewMeta> = crate::StateMap::new();
pub(super) static NIB_WINDOWS_DIRTY: crate::StateSet<usize> = crate::StateSet::new();
pub(super) static WINDOW_BACKING_PIXELS: crate::StateMap<usize, (usize, usize, Vec<u8>)> =
    crate::StateMap::new();
pub(super) static WINDOW_DIRTY_RECTS: crate::StateMap<
    usize,
    Option<(usize, Vec<darwin_gui::coregraphics::CGRect>)>,
> = crate::StateMap::new();
pub(super) static WINDOW_CTRL_NIBS: crate::StateMap<usize, String> = crate::StateMap::new();
pub(super) static WINDOW_CTRL_OWNERS: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) struct DelayedPerform {
    pub(super) target: usize,
    pub(super) sel: usize,
    pub(super) obj: usize,
    pub(super) fire_at: std::time::Instant,
}

pub(super) static DELAYED_PERFORMS: Mutex<Vec<DelayedPerform>> = Mutex::new(Vec::new());

pub(super) fn pump_delayed_performs() -> usize {
    let now = std::time::Instant::now();
    let due: Vec<DelayedPerform> = {
        let mut guard = DELAYED_PERFORMS.lock().unwrap();
        let mut ready = Vec::new();
        let mut i = 0;
        while i < guard.len() {
            if guard[i].fire_at <= now {
                ready.push(guard.remove(i));
            } else {
                i += 1;
            }
        }
        ready
    };
    let count = due.len();
    for item in due {
        if item.target != 0 && item.sel != 0 {
            if std::env::var_os("MACRUN_TRACE_MENUS").is_some() {
                eprintln!("[macrun-menus] delayed perform: target=0x{:x} sel={}", item.target, sel_str(item.sel as *const c_char));
            }
            msg_send1(
                item.target as *mut c_void,
                item.sel as *const c_char,
                item.obj as *mut c_void,
            );
        }
    }
    count
}

pub(super) static WINDOW_CTRL_WINDOWS: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static WINDOW_TO_CTRL: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static WINDOW_CTRL_DOCS: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static VIEW_CTRL_NIBS: crate::StateMap<usize, String> = crate::StateMap::new();
pub(super) static VIEW_CTRL_VIEWS: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static VIEW_CTRL_LOADED: crate::StateSet<usize> = crate::StateSet::new();
pub(super) static TABLE_DATASOURCES: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static TABLE_ROW_COUNT: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static TABLE_ROW_TEXTS: crate::StateMap<usize, Vec<String>> = crate::StateMap::new();
pub(super) static TABLE_SELECTED_ROW: crate::StateMap<usize, isize> = crate::StateMap::new();
pub(super) static VIEW_TAGS: crate::StateMap<usize, isize> = crate::StateMap::new();
pub(super) static VIEW_DISABLED: crate::StateSet<usize> = crate::StateSet::new();
pub(super) static TABLE_COLUMN_OBJS: crate::StateMap<usize, Vec<(usize, String, String, f64)>> = crate::StateMap::new();
pub(super) static TABLE_CELL_ROWS: crate::StateMap<usize, Vec<Vec<String>>> = crate::StateMap::new();
pub(super) static TABLE_CELL_POPUPS: crate::StateMap<(usize, usize, usize), usize> = crate::StateMap::new();
pub(super) static VIEW_TABLE_ROW: crate::StateMap<usize, isize> = crate::StateMap::new();
pub(super) static CUE_TARGET_PATHS: crate::StateMap<usize, String> = crate::StateMap::new();
pub(super) static NSSCREEN_REGISTRY: Mutex<Option<Vec<(usize, darwin_gui::x11_backend::HostDisplayInfo, usize)>>> =
    Mutex::new(None);

pub(in crate::objc) fn display_to_cocoa_frame(
    d: &darwin_gui::x11_backend::HostDisplayInfo,
    main_h: f64,
) -> darwin_gui::coregraphics::CGRect {
    darwin_gui::coregraphics::CGRect {
        origin: darwin_gui::coregraphics::CGPoint {
            x: d.x as f64,
            y: main_h - (d.y as f64 + d.height as f64),
        },
        size: darwin_gui::coregraphics::CGSize {
            width: d.width as f64,
            height: d.height as f64,
        },
    }
}

pub(in crate::objc) fn matching_fullscreen_display_id_in(
    r: darwin_gui::coregraphics::CGRect,
    style_mask: usize,
    displays: &[darwin_gui::x11_backend::HostDisplayInfo],
    main_h: f64,
) -> Option<u32> {
    let is_borderless = (style_mask & menubar::NS_WINDOW_STYLE_MASK_TITLED) == 0;
    let is_fullscreen_mask = (style_mask & (1 << 14)) != 0;
    if !is_borderless && !is_fullscreen_mask {
        return None;
    }
    let tx = r.origin.x.round() as i32;
    let ty = (main_h - (r.origin.y + r.size.height)).round() as i32;
    let tw = r.size.width.round() as i32;
    let th = r.size.height.round() as i32;
    for d in displays {
        if (tx - d.x).abs() <= 4
            && (ty - d.y).abs() <= 4
            && (tw - d.width as i32).abs() <= 4
            && (th - d.height as i32).abs() <= 4
        {
            return Some(d.display_id);
        }
    }
    None
}

pub(in crate::objc) fn matching_fullscreen_display_id(
    r: darwin_gui::coregraphics::CGRect,
    style_mask: usize,
) -> Option<u32> {
    let displays = darwin_gui::x11_backend::list_displays();
    let main_h = displays
        .first()
        .map(|d| d.height as f64)
        .unwrap_or_else(|| darwin_gui::x11_backend::screen_dimensions().1);
    matching_fullscreen_display_id_in(r, style_mask, &displays, main_h)
}

pub(super) fn ensure_nsscreens() -> Vec<(usize, darwin_gui::x11_backend::HostDisplayInfo, usize)> {
    let mut g = NSSCREEN_REGISTRY.lock().unwrap();
    if let Some(ref list) = *g {
        if !list.is_empty() {
            return list.clone();
        }
    }
    let displays = darwin_gui::x11_backend::list_displays();
    let main_h = displays.first().map(|d| d.height as f64).unwrap_or(1080.0);
    let mut out = Vec::with_capacity(displays.len());
    for (idx, d) in displays.into_iter().enumerate() {
        let scr_ptr = if idx == 0 {
            (&raw const NSSCREEN_MAIN_SINGLETON) as usize
        } else {
            objc_alloc((&raw const OBJC_CLASS_NSSCREEN) as *mut c_void) as usize
        };
        if scr_ptr == 0 {
            continue;
        }
        WINDOW_FRAMES
            .lock()
            .insert(scr_ptr, display_to_cocoa_frame(&d, main_h));
        let k = cf::create_cf_string_from_str("NSScreenNumber") as *const c_void;
        let v_num: i64 = d.display_id as i64;
        let v = cf::cf_number_create(core::ptr::null(), 4, (&raw const v_num) as *const c_void)
            as *const c_void;
        let dict = cf::cf_dictionary_create(
            core::ptr::null(),
            &k,
            &v,
            1,
            core::ptr::null(),
            core::ptr::null(),
        ) as usize;
        out.push((scr_ptr, d, dict));
    }
    *g = Some(out.clone());
    out
}
pub(super) static BLOCK_OP_BLOCKS: crate::StateMap<usize, Vec<usize>> = crate::StateMap::new();
pub(super) static OP_QUEUE_MAIN_SINGLETON: AtomicUsize = AtomicUsize::new(0);
pub(super) static TABLE_CLICKED_ROW: crate::StateMap<usize, isize> = crate::StateMap::new();
pub(super) static WORKSPACE_SPLIT_Y: crate::StateMap<usize, i32> = crate::StateMap::new();
pub(super) static WORKSPACE_SPLIT_USER_DRAGGED: crate::StateSet<usize> = crate::StateSet::new();
pub(super) static CONTROL_CELLS: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static CELL_TO_CONTROL: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static ACTIVE_SPLIT_DRAG: Mutex<Option<usize>> = Mutex::new(None);
pub(super) static CELL_TEXT_FIELDS: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static CELL_SMALL_LABELS: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static CELL_IMAGE_VIEWS: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static ATTRIBUTED_STRINGS: crate::StateMap<usize, String> = crate::StateMap::new();
pub(super) static VIEW_IDENTIFIERS: crate::StateMap<usize, String> = crate::StateMap::new();
pub(super) static VIEW_TOOLTIPS: crate::StateMap<usize, String> = crate::StateMap::new();
pub(super) static NSIMAGE_NAMES: crate::StateMap<usize, String> = crate::StateMap::new();
pub(super) static SPLIT_DIVIDER_POS: crate::StateMap<(usize, isize), f64> = crate::StateMap::new();
#[derive(Clone, Copy)]
pub(super) struct BezierPathInfo {
    pub(super) rect: darwin_gui::coregraphics::CGRect,
    pub(super) rx: f64,
    pub(super) ry: f64,
    pub(super) line_width: f64,
}

pub(super) static NSCOLOR_RGBA: crate::StateMap<usize, [f64; 4]> = crate::StateMap::new();
pub(super) static BEZIER_PATH_RECTS: crate::StateMap<usize, BezierPathInfo> = crate::StateMap::new();
pub(super) static NS_GRADIENTS: crate::StateMap<usize, Vec<(f64, [f64; 4])>> = crate::StateMap::new();
pub(super) static SCROLL_VIEW_FLAGS: crate::StateMap<usize, (bool, bool)> = crate::StateMap::new();
pub(super) static SCROLL_VIEW_SCROLLERS: crate::StateMap<usize, (usize, usize)> = crate::StateMap::new();
pub(super) static SCROLL_DOCUMENT_VIEWS: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static SCROLL_CLIP_VIEWS: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static SCROLL_ORIGINS: crate::StateMap<usize, (f64, f64)> = crate::StateMap::new();
pub(super) static SCROLL_MAGNIFICATION: crate::StateMap<usize, f64> = crate::StateMap::new();
pub(super) static SCROLL_AUTOHIDES_SCROLLERS: crate::StateMap<usize, bool> = crate::StateMap::new();
pub(super) static CELL_OBJECT_VALUES: crate::StateMap<usize, usize> = crate::StateMap::new();
pub(super) static CELL_BACKGROUND_STYLE: crate::StateMap<usize, isize> = crate::StateMap::new();
pub(super) static ROW_VIEW_SELECTED: crate::StateMap<usize, bool> = crate::StateMap::new();
pub(super) static ROW_VIEW_EMPHASIZED: crate::StateMap<usize, bool> = crate::StateMap::new();
pub(super) static ROW_VIEW_GROUP_STYLE: crate::StateMap<usize, bool> = crate::StateMap::new();
pub(super) static CONTROL_NUMERIC_VALUES: crate::StateMap<usize, f64> = crate::StateMap::new();
pub(super) static USER_NOTIFICATION_BODIES: crate::StateMap<usize, String> = crate::StateMap::new();
pub(super) static USER_NOTIFICATION_REQUESTS: crate::StateMap<usize, (String, usize)> = crate::StateMap::new();
pub(super) static USER_NOTIFICATION_BADGES: crate::StateMap<usize, usize> = crate::StateMap::new();

thread_local! {
    pub(super) static IN_SPLIT_DELEGATE: Cell<bool> = const { Cell::new(false) };
}

pub(super) fn notify_split_view_did_resize(sv: *mut c_void) {
    if IN_SPLIT_DELEGATE.with(|c| c.get()) {
        return;
    }
    let del = WINDOW_DELEGATES.lock().get(&(sv as usize)).copied()
        .unwrap_or(0);
    if !is_valid_ptr(del) {
        return;
    }
    let sel = sel_register_name(c"splitViewDidResizeSubviews:".as_ptr());
    let imp = resolve_macho_imp(del as *mut c_void, sel);
    if imp != 0 {
        IN_SPLIT_DELEGATE.with(|c| c.set(true));
        let notif = NsNotificationObj {
            isa: &raw const OBJC_CLASS_NSNOTIFICATION,
            name: cf::create_cf_string_from_str("NSSplitViewDidResizeSubviewsNotification"),
            object: sv,
            user_info: core::ptr::null_mut(),
        };
        let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
            unsafe { core::mem::transmute(imp) };
        f(del as *mut c_void, sel, (&raw const notif) as *mut c_void);
        IN_SPLIT_DELEGATE.with(|c| c.set(false));
    }
}

pub(super) fn constrain_split_divider_pos(sv: *mut c_void, pos: f64, idx: isize, max_dim: f64) -> f64 {
    let mut lo = 0.0f64;
    let mut hi = max_dim.max(0.0);
    let mut proposed = pos;
    if IN_SPLIT_DELEGATE.with(|c| c.get()) {
        return proposed.clamp(lo, hi);
    }
    let del = WINDOW_DELEGATES.lock().get(&(sv as usize)).copied()
        .unwrap_or(0);
    if is_valid_ptr(del) {
        IN_SPLIT_DELEGATE.with(|c| c.set(true));
        let min_sel = sel_register_name(c"splitView:constrainMinCoordinate:ofSubviewAt:".as_ptr());
        let min_imp = resolve_macho_imp(del as *mut c_void, min_sel);
        if min_imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, f64, isize) -> f64 =
                unsafe { core::mem::transmute(min_imp) };
            let v = f(del as *mut c_void, min_sel, sv, lo, idx);
            if v.is_finite() && v >= 0.0 && v <= hi {
                lo = v;
            }
        }
        let max_sel = sel_register_name(c"splitView:constrainMaxCoordinate:ofSubviewAt:".as_ptr());
        let max_imp = resolve_macho_imp(del as *mut c_void, max_sel);
        if max_imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, f64, isize) -> f64 =
                unsafe { core::mem::transmute(max_imp) };
            let v = f(del as *mut c_void, max_sel, sv, hi, idx);
            if v.is_finite() && v >= lo && v <= max_dim {
                hi = v;
            }
        }
        proposed = proposed.clamp(lo, hi.max(lo));
        let pos_sel = sel_register_name(c"splitView:constrainSplitPosition:ofSubviewAt:".as_ptr());
        let pos_imp = resolve_macho_imp(del as *mut c_void, pos_sel);
        if pos_imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, f64, isize) -> f64 =
                unsafe { core::mem::transmute(pos_imp) };
            let v = f(del as *mut c_void, pos_sel, sv, proposed, idx);
            if v.is_finite() {
                proposed = v.clamp(lo, hi.max(lo));
            }
        }
        IN_SPLIT_DELEGATE.with(|c| c.set(false));
    }
    proposed.clamp(lo, hi.max(lo))
}

pub(super) extern "C" fn objc_split_min_possible_pos(
    self_obj: *mut c_void,
    _sel: *const c_char,
    idx: isize,
) -> f64 {
    let is_vert = NIB_VIEW_META
        .lock()
        .get(&(self_obj as usize))
        .is_some_and(|m| m.is_vertical);
    let max_dim = WINDOW_FRAMES
        .lock()
        .get(&(self_obj as usize))
        .map(|r| if is_vert { r.size.width } else { r.size.height })
        .unwrap_or(1000.0);
    constrain_split_divider_pos(self_obj, 0.0, idx, max_dim)
}

pub(super) extern "C" fn objc_split_max_possible_pos(
    self_obj: *mut c_void,
    _sel: *const c_char,
    idx: isize,
) -> f64 {
    let is_vert = NIB_VIEW_META
        .lock()
        .get(&(self_obj as usize))
        .is_some_and(|m| m.is_vertical);
    let max_dim = WINDOW_FRAMES
        .lock()
        .get(&(self_obj as usize))
        .map(|r| if is_vert { r.size.width } else { r.size.height })
        .unwrap_or(1000.0);
    constrain_split_divider_pos(self_obj, max_dim, idx, max_dim)
}

#[repr(C)]
pub(super) struct NsGraphicsContextObj {
    pub(super) isa: *const ObjcClass,
    pub(super) cg_ctx: *mut c_void,
    pub(super) flipped: bool,
}

thread_local! {
    pub(super) static CURRENT_NS_GRAPHICS_CTX: Cell<usize> = const { Cell::new(0) };
    pub(super) static CURRENT_DRAW_RECT: core::cell::UnsafeCell<darwin_gui::coregraphics::CGRect> =
        const {
            core::cell::UnsafeCell::new(darwin_gui::coregraphics::CGRect {
                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                size: darwin_gui::coregraphics::CGSize { width: 0.0, height: 0.0 },
            })
        };
}

pub fn current_cg_context() -> *mut c_void {
    let ptr = CURRENT_NS_GRAPHICS_CTX.with(|c| c.get());
    if ptr == 0 {
        return core::ptr::null_mut();
    }
    unsafe { (*(ptr as *const NsGraphicsContextObj)).cg_ctx }
}

pub(super) fn alloc_ns_color(rgba: [f64; 4]) -> *mut c_void {
    let obj = objc_alloc((&raw const OBJC_CLASS_NSCOLOR) as *mut c_void);
    if !obj.is_null() {
        NSCOLOR_RGBA.lock()
            .insert(obj as usize, rgba);
    }
    obj
}

pub(super) fn cached_car_colors() -> &'static HashMap<String, [f64; 4]> {
    pub(super) static CAR_COLORS: std::sync::OnceLock<HashMap<String, [f64; 4]>> = std::sync::OnceLock::new();
    CAR_COLORS.get_or_init(|| crate::car::load_bundle_car_colors(&main_bundle_root()))
}

pub(super) fn cached_car_images() -> &'static HashMap<String, crate::car::CarImage> {
    pub(super) static CAR_IMAGES: std::sync::OnceLock<HashMap<String, crate::car::CarImage>> =
        std::sync::OnceLock::new();
    CAR_IMAGES.get_or_init(|| crate::car::load_bundle_car_images(&main_bundle_root()))
}

pub(super) fn lookup_car_image(name: &str) -> Option<&'static crate::car::CarImage> {
    if name.is_empty() {
        return None;
    }
    let map = cached_car_images();
    if let Some(img) = map.get(name) {
        return Some(img);
    }
    let stem = name
        .strip_suffix(".png")
        .unwrap_or(name)
        .strip_suffix("@2x")
        .or_else(|| name.strip_suffix(".png").unwrap_or(name).strip_suffix("@1x"))
        .unwrap_or_else(|| name.strip_suffix(".png").unwrap_or(name));
    if let Some(img) = map.get(stem) {
        return Some(img);
    }
    let lower = stem.to_ascii_lowercase();
    map.get(&lower)
}

pub(crate) fn read_ns_color_rgba(obj: *const c_void) -> Option<[f64; 4]> {
    if obj.is_null() {
        return None;
    }
    NSCOLOR_RGBA.lock().get(&(obj as usize)).copied()
}

pub(super) fn cached_app_icon_bgra() -> Option<&'static (u32, u32, Vec<u8>)> {
    pub(super) static APP_ICON: std::sync::OnceLock<Option<(u32, u32, Vec<u8>)>> = std::sync::OnceLock::new();
    APP_ICON
        .get_or_init(|| {
            let root = main_bundle_root();
            let res = root.join("Contents/Resources");
            let info = std::fs::read_to_string(root.join("Contents/Info.plist")).unwrap_or_default();
            let mut candidates = Vec::new();
            if let Some(icon_name) = info_plist_string(&info, "CFBundleIconFile") {
                if icon_name.ends_with(".icns") {
                    candidates.push(res.join(&icon_name));
                } else {
                    candidates.push(res.join(format!("{icon_name}.icns")));
                }
            }
            candidates.push(res.join("AppIcon.icns"));
            for path in candidates {
                if let Ok(bytes) = std::fs::read(&path) {
                    if let Some(decoded) = darwin_gui::coregraphics::decode_icns_bgra(&bytes) {
                        return Some(decoded);
                    }
                }
            }
            None
        })
        .as_ref()
}
pub(super) static SHARED_DOC_CONTROLLER: AtomicUsize = AtomicUsize::new(0);
pub(super) static OPEN_DOCUMENTS: Mutex<Vec<usize>> = Mutex::new(Vec::new());
pub(super) static DOC_WINDOW_CONTROLLERS: crate::StateMap<usize, Vec<usize>> = crate::StateMap::new();

pub(super) fn default_document_type_and_class() -> (Option<String>, Option<String>) {
    let info_path = main_bundle_root().join("Contents/Info.plist");
    let Ok(info) = std::fs::read_to_string(&info_path) else {
        return (None, None);
    };
    (
        info_plist_string(&info, "CFBundleTypeName"),
        info_plist_string(&info, "NSDocumentClass"),
    )
}

pub(super) fn bundle_root_for(receiver: *mut c_void) -> std::path::PathBuf {
    if !receiver.is_null() {
        if let Some(custom) = NSBUNDLE_PATHS.lock().get(&(receiver as usize)).cloned() {
            let translated = darwin_sys::vfs::translate_path_str(&custom);
            let pb = std::path::PathBuf::from(&translated);
            if pb.exists() {
                return pb;
            }
            return std::path::PathBuf::from(custom);
        }
    }
    main_bundle_root()
}

pub(super) fn bundle_resources_dir_for(bundle_root: &std::path::Path) -> std::path::PathBuf {
    for rel in ["Contents/Resources", "Versions/Current/Resources", "Resources"] {
        let p = bundle_root.join(rel);
        if p.is_dir() {
            return p;
        }
    }
    bundle_root.join("Contents/Resources")
}

pub(super) fn bundle_info_plist_for(bundle_root: &std::path::Path) -> Option<std::path::PathBuf> {
    for rel in [
        "Contents/Info.plist",
        "Versions/Current/Resources/Info.plist",
        "Resources/Info.plist",
        "Info.plist",
    ] {
        let p = bundle_root.join(rel);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

pub(super) fn bundle_root_from_image_path(image_path: &str) -> Option<std::path::PathBuf> {
    let p = std::path::Path::new(image_path);
    for anc in p.ancestors() {
        let Some(name) = anc.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if name.ends_with(".framework")
            || name.ends_with(".app")
            || name.ends_with(".bundle")
            || name.ends_with(".xpc")
            || name.ends_with(".vst")
            || name.ends_with(".vst3")
            || name.ends_with(".component")
            || name.ends_with(".plugin")
        {
            return Some(anc.to_path_buf());
        }
    }
    None
}

pub(super) fn bundle_for_macho_class(cls: *mut c_void) -> *mut c_void {
    if cls.is_null() {
        return (&raw const NSBUNDLE_MAIN_SINGLETON) as *mut c_void;
    }
    let mut info = darwin_dyld::DarwinDlInfo {
        dli_fname: core::ptr::null(),
        dli_fbase: core::ptr::null_mut(),
        dli_sname: core::ptr::null(),
        dli_saddr: core::ptr::null_mut(),
    };
    let rc = darwin_dyld::rt_dladdr(cls as usize, &raw mut info);
    if rc != 0 && !info.dli_fname.is_null() {
        let fname = unsafe { CStr::from_ptr(info.dli_fname) }.to_string_lossy();
        if let Some(root) = bundle_root_from_image_path(&fname) {
            let main = main_bundle_root();
            if root != main {
                let key = root.to_string_lossy().into_owned();
                if let Some(&cached) = NSBUNDLE_CLASS_CACHE.lock().get(&key) {
                    return cached as *mut c_void;
                }
                let inst = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
                NSBUNDLE_PATHS.lock().insert(inst as usize, key.clone());
                NSBUNDLE_CLASS_CACHE.lock().insert(key, inst as usize);
                return inst;
            }
        }
    }
    (&raw const NSBUNDLE_MAIN_SINGLETON) as *mut c_void
}

pub(super) fn ensure_window_controller_loaded(ctrl: *mut c_void) -> *mut c_void {
    if ctrl.is_null() {
        return core::ptr::null_mut();
    }
    if let Some(w) = WINDOW_CTRL_WINDOWS.lock().get(&(ctrl as usize)).copied()
        .filter(|&w| w != 0)
    {
        return w as *mut c_void;
    }
    let owner = WINDOW_CTRL_OWNERS.lock().get(&(ctrl as usize)).copied()
        .filter(|&o| o != 0)
        .map(|o| o as *mut c_void)
        .unwrap_or(ctrl);
    let nib_name = WINDOW_CTRL_NIBS.lock().get(&(ctrl as usize)).cloned()
        .or_else(|| {
            let sel = sel_register_name(c"windowNibName".as_ptr());
            if resolve_macho_imp(ctrl, sel) != 0 {
                let r = msg_send0(ctrl, c"windowNibName");
                cf::read_cf_string(r)
            } else {
                None
            }
        });
    if let Some(name) = nib_name.filter(|s| !s.is_empty()) {
        let will_load = sel_register_name(c"windowWillLoad".as_ptr());
        if resolve_macho_imp(ctrl, will_load) != 0 {
            msg_send0(ctrl, c"windowWillLoad");
        }
        let cls = unsafe { *(ctrl as *const *mut c_void) };
        let bundle = bundle_for_macho_class(cls);
        let res_dir = bundle_resources_dir_for(&bundle_root_for(bundle));
        let first_win = load_main_nib(&res_dir, &name, owner);
        let resolved_win = WINDOW_CTRL_WINDOWS.lock().get(&(ctrl as usize)).copied()
            .filter(|&w| w != 0)
            .map(|w| w as *mut c_void)
            .unwrap_or_else(|| {
                if !first_win.is_null() {
                    WINDOW_CTRL_WINDOWS.lock()
                        .insert(ctrl as usize, first_win as usize);
                }
                first_win
            });
        if !resolved_win.is_null() {
            WINDOW_TO_CTRL.lock()
                .insert(resolved_win as usize, ctrl as usize);
            let did_load = sel_register_name(c"windowDidLoad".as_ptr());
            if resolve_macho_imp(ctrl, did_load) != 0 {
                msg_send0(ctrl, c"windowDidLoad");
            }
            let doc = WINDOW_CTRL_DOCS.lock().get(&(ctrl as usize)).copied()
                .unwrap_or(0) as *mut c_void;
            if !doc.is_null() {
                let doc_did_load = sel_register_name(c"windowControllerDidLoadNib:".as_ptr());
                if resolve_macho_imp(doc, doc_did_load) != 0 {
                    msg_send1(doc, doc_did_load, ctrl);
                }
            }
            return resolved_win;
        }
    }
    core::ptr::null_mut()
}

pub(super) fn ensure_view_controller_loaded(ctrl: *mut c_void) -> *mut c_void {
    if ctrl.is_null() {
        return core::ptr::null_mut();
    }
    if let Some(v) = VIEW_CTRL_VIEWS.lock().get(&(ctrl as usize)).copied()
        .filter(|&v| v != 0)
    {
        return v as *mut c_void;
    }
    let already = VIEW_CTRL_LOADED.lock()
        .contains(&(ctrl as usize));
    if already {
        return core::ptr::null_mut();
    }
    VIEW_CTRL_LOADED.lock()
        .insert(ctrl as usize);
    let nib_name = VIEW_CTRL_NIBS.lock().get(&(ctrl as usize)).cloned()
        .or_else(|| {
            let sel = sel_register_name(c"nibName".as_ptr());
            if resolve_macho_imp(ctrl, sel) != 0 {
                let r = msg_send0(ctrl, c"nibName");
                cf::read_cf_string(r)
            } else {
                None
            }
        });
    if let Some(name) = nib_name.filter(|s| !s.is_empty()) {
        let cls = unsafe { *(ctrl as *const *mut c_void) };
        let bundle = bundle_for_macho_class(cls);
        let res_dir = bundle_resources_dir_for(&bundle_root_for(bundle));
        let _ = load_main_nib(&res_dir, &name, ctrl);
        let did_load = sel_register_name(c"viewDidLoad".as_ptr());
        if resolve_macho_imp(ctrl, did_load) != 0 {
            msg_send0(ctrl, c"viewDidLoad");
        }
    }
    VIEW_CTRL_VIEWS.lock().get(&(ctrl as usize)).copied()
        .unwrap_or(0) as *mut c_void
}

pub(super) fn format_ns_string(fmt: &str, args: &[usize], fargs: &[f64]) -> String {
    let mut out = String::with_capacity(fmt.len() + 32);
    let bytes = fmt.as_bytes();
    let mut i = 0;
    let mut ai = 0;
    let mut fai = 0;
    while i < bytes.len() {
        if bytes[i] != b'%' {
            let start = i;
            while i < bytes.len() && bytes[i] != b'%' {
                i += 1;
            }
            out.push_str(&fmt[start..i]);
            continue;
        }
        i += 1;
        if i >= bytes.len() {
            out.push('%');
            break;
        }
        if bytes[i] == b'%' {
            out.push('%');
            i += 1;
            continue;
        }
        // Optional POSIX positional argument index: `%1$@`, `%2$d`, etc.
        let mut pos_idx: Option<usize> = None;
        {
            let mut j = i;
            while j < bytes.len() && bytes[j].is_ascii_digit() {
                j += 1;
            }
            if j > i && j < bytes.len() && bytes[j] == b'$' {
                if let Some(n) = std::str::from_utf8(&bytes[i..j])
                    .ok()
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    if n >= 1 {
                        pos_idx = Some(n - 1);
                    }
                }
                i = j + 1;
            }
        }
        // Parse flags, width, precision, length modifiers
        let mut zero_pad = false;
        let mut left_align = false;
        while i < bytes.len() && matches!(bytes[i], b'-' | b'+' | b' ' | b'#' | b'0') {
            if bytes[i] == b'0' {
                zero_pad = true;
            } else if bytes[i] == b'-' {
                left_align = true;
            }
            i += 1;
        }
        let wstart = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let width: usize = if i > wstart {
            std::str::from_utf8(&bytes[wstart..i]).ok().and_then(|s| s.parse().ok()).unwrap_or(0)
        } else {
            0
        };
        let mut prec: Option<usize> = None;
        if i < bytes.len() && bytes[i] == b'.' {
            i += 1;
            let pstart = i;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i > pstart {
                prec = std::str::from_utf8(&bytes[pstart..i]).ok().and_then(|s| s.parse().ok());
            }
        }
        let mut long_mod = false;
        while i < bytes.len() && matches!(bytes[i], b'l' | b'h' | b'z' | b'j' | b't' | b'q') {
            long_mod = true;
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let spec = bytes[i];
        i += 1;
        let is_float_spec = matches!(spec, b'f' | b'F' | b'g' | b'G' | b'e' | b'E');
        let arg = if is_float_spec {
            0
        } else if let Some(p) = pos_idx {
            args.get(p).copied().unwrap_or(0)
        } else {
            let v = args.get(ai).copied().unwrap_or(0);
            ai += 1;
            v
        };
        match spec {
            b'@' => {
                if arg == 0 {
                    out.push_str("(null)");
                } else if let Some(s) = cf::read_cf_string(arg as *const c_void) {
                    out.push_str(&s);
                } else {
                    let mut n: i64 = 0;
                    if cf::cf_number_get_value(arg as *const c_void, 4, (&raw mut n) as *mut c_void)
                        != 0
                    {
                        out.push_str(&n.to_string());
                    } else {
                        let desc = msg_send0(arg as *mut c_void, c"description");
                        if let Some(s) = cf::read_cf_string(desc) {
                            out.push_str(&s);
                        }
                    }
                }
            }
            b'd' | b'i' => {
                let v = if long_mod { arg as isize as i64 } else { arg as i32 as i64 };
                if width > 0 && zero_pad && !left_align {
                    out.push_str(&format!("{v:0width$}"));
                } else if width > 0 {
                    out.push_str(&format!("{v:width$}"));
                } else {
                    out.push_str(&v.to_string());
                }
            }
            b'u' => {
                let v = if long_mod { arg as u64 } else { arg as u32 as u64 };
                if width > 0 && zero_pad && !left_align {
                    out.push_str(&format!("{v:0width$}"));
                } else if width > 0 {
                    out.push_str(&format!("{v:width$}"));
                } else {
                    out.push_str(&v.to_string());
                }
            }
            b'x' => {
                let v = if long_mod { arg as u64 } else { arg as u32 as u64 };
                if width > 0 && zero_pad && !left_align {
                    out.push_str(&format!("{v:0width$x}"));
                } else if width > 0 {
                    out.push_str(&format!("{v:width$x}"));
                } else {
                    out.push_str(&format!("{v:x}"));
                }
            }
            b'X' => {
                let v = if long_mod { arg as u64 } else { arg as u32 as u64 };
                if width > 0 && zero_pad && !left_align {
                    out.push_str(&format!("{v:0width$X}"));
                } else if width > 0 {
                    out.push_str(&format!("{v:width$X}"));
                } else {
                    out.push_str(&format!("{v:X}"));
                }
            }
            b'p' => out.push_str(&format!("0x{arg:x}")),
            b's' => {
                if arg != 0 {
                    let s = unsafe { CStr::from_ptr(arg as *const c_char) }.to_string_lossy();
                    out.push_str(&s);
                } else {
                    out.push_str("(null)");
                }
            }
            b'c' => {
                if let Some(ch) = char::from_u32((arg & 0x7f) as u32) {
                    out.push(ch);
                }
            }
            b'C' => {
                if let Some(ch) = char::from_u32((arg & 0xffff) as u32) {
                    out.push(ch);
                }
            }
            b'f' | b'F' | b'g' | b'G' | b'e' | b'E' => {
                let v = if let Some(p) = pos_idx {
                    fargs.get(p).copied().unwrap_or(0.0)
                } else {
                    let x = fargs.get(fai).copied().unwrap_or(0.0);
                    fai += 1;
                    x
                };
                if matches!(spec, b'g' | b'G') && prec.is_none() {
                    if (v - v.round()).abs() < 1e-6 {
                        out.push_str(&format!("{:.0}", v));
                    } else {
                        out.push_str(&format!("{v:.2}"));
                    }
                } else {
                    let p = prec.unwrap_or(2).min(8);
                    out.push_str(&format!("{v:.p$}"));
                }
            }
            _ => {
                out.push('%');
                out.push(spec as char);
            }
        }
    }
    out
}










pub(super) fn layout_stack_view(stack_ptr: usize) {
    if stack_ptr == 0 || !is_valid_ptr(stack_ptr) {
        return;
    }
    let has_props = STACK_VIEW_PROPS.lock().contains_key(&stack_ptr);
    let is_stack = has_props
        || NIB_VIEW_META
            .lock()
            .get(&stack_ptr)
            .is_some_and(|m| m.class_name.contains("StackView"))
        || is_class_named_obj(stack_ptr as *mut c_void, "NSStackView");
    if !is_stack {
        return;
    }
    let props = STACK_VIEW_PROPS
        .lock()
        .get(&stack_ptr)
        .copied()
        .unwrap_or(StackViewProps {
            is_vertical: true,
            spacing: 0.0,
            detaches_hidden: true,
        });
    let children = VIEW_SUBVIEWS
        .lock()
        .get(&stack_ptr)
        .cloned()
        .unwrap_or_default();
    let visible_children: Vec<usize> = if props.detaches_hidden {
        let hidden_g = VIEW_HIDDEN.lock();
        children
            .into_iter()
            .filter(|ch| !hidden_g.get(ch).copied().unwrap_or(false))
            .collect()
    } else {
        children
    };
    if visible_children.is_empty() {
        return;
    }
    let child_sizes: Vec<(usize, f64, f64)> = {
        let frames = WINDOW_FRAMES.lock();
        visible_children
            .into_iter()
            .map(|ch| {
                let r = frames.get(&ch).copied().unwrap_or_default();
                (ch, r.size.width.max(0.0), r.size.height.max(0.0))
            })
            .collect()
    };
    let mut stack_rect = WINDOW_FRAMES
        .lock()
        .get(&stack_ptr)
        .copied()
        .unwrap_or_default();
    let max_child_w = child_sizes.iter().fold(0.0f64, |acc, &(_, w, _)| acc.max(w));

    let mut is_sole_root_stack = false;
    if props.is_vertical {
        let total_h: f64 = child_sizes.iter().map(|&(_, _, h)| h).sum::<f64>()
            + props.spacing * (child_sizes.len().saturating_sub(1) as f64);
        let parent_opt = VIEW_TO_SUPER.lock().get(&stack_ptr).copied();
        let owner_win_opt = VIEW_TO_WINDOW.lock().get(&stack_ptr).copied();
        if let (Some(parent), Some(win_ptr)) = (parent_opt, owner_win_opt) {
            let is_cv = WINDOW_VIEWS.lock().get(&win_ptr).copied() == Some(parent);
            let sole_child = VIEW_SUBVIEWS
                .lock()
                .get(&parent)
                .is_some_and(|v| v.len() == 1 && v[0] == stack_ptr);
            if is_cv && sole_child && total_h >= 40.0 {
                is_sole_root_stack = true;
                let pad_y = 16.0;
                let target_h = (total_h + pad_y).round();
                let target_w = stack_rect.size.width.max(max_child_w).max(240.0).round();
                stack_rect.origin.x = 0.0;
                stack_rect.origin.y = 0.0;
                stack_rect.size.width = target_w;
                stack_rect.size.height = target_h;
                let new_win_frame = {
                    let mut frames = WINDOW_FRAMES.lock();
                    frames.insert(stack_ptr, stack_rect);
                    frames.insert(parent, stack_rect);
                    let mut wf = frames.get(&win_ptr).copied().unwrap_or(stack_rect);
                    let top_y = wf.origin.y + wf.size.height;
                    wf.size.width = target_w;
                    wf.size.height = target_h;
                    wf.origin.y = top_y - target_h;
                    frames.insert(win_ptr, wf);
                    wf
                };
                if let Some(native_id) = WINDOW_IDS.lock().get(&win_ptr).copied() {
                    if native_id != 0 {
                        let (x11_x, x11_y) = cocoa_rect_to_x11_pos(new_win_frame, 0);
                        darwin_gui::x11_backend::set_window_frame(
                            native_id,
                            x11_x,
                            x11_y,
                            target_w as u32,
                            target_h as u32,
                        );
                    }
                }
            }
        }
        let top_pad = if is_sole_root_stack { 8.0 } else { 0.0 };
        let mut cursor_y = stack_rect.size.height - top_pad;
        let mut frames = WINDOW_FRAMES.lock();
        for (ch, ch_w, ch_h) in child_sizes {
            cursor_y -= ch_h;
            frames.insert(
                ch,
                darwin_gui::coregraphics::CGRect {
                    origin: darwin_gui::coregraphics::CGPoint {
                        x: 0.0,
                        y: cursor_y.max(0.0),
                    },
                    size: darwin_gui::coregraphics::CGSize {
                        width: ch_w,
                        height: ch_h,
                    },
                },
            );
            cursor_y -= props.spacing;
        }
    } else {
        let mut cursor_x = 0.0;
        let mut frames = WINDOW_FRAMES.lock();
        for (ch, ch_w, ch_h) in child_sizes {
            frames.insert(
                ch,
                darwin_gui::coregraphics::CGRect {
                    origin: darwin_gui::coregraphics::CGPoint {
                        x: cursor_x,
                        y: 0.0,
                    },
                    size: darwin_gui::coregraphics::CGSize {
                        width: ch_w,
                        height: ch_h,
                    },
                },
            );
            cursor_x += ch_w + props.spacing;
        }
    }
    if let Some(win) = VIEW_TO_WINDOW.lock().get(&stack_ptr).copied() {
        mark_window_dirty(win);
    }
}

pub fn trace_objc() -> bool {
    pub(super) static CACHED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CACHED.get_or_init(|| std::env::var_os("MACRUN_TRACE_OBJC").is_some())
}
