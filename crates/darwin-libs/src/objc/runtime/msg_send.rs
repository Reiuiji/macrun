use crate::objc::*;

#[inline]
pub(in crate::objc) fn builtin_float_imp(sname: &str) -> usize {
    match sname {
        "rangeOfString:" | "rangeOfString:options:" => {
            objc_string_range_of_string as *const () as usize
        }
        "backingScaleFactor" | "contentsScale" | "userSpaceScaleFactor" | "dividerThickness" => {
            objc_return_one_f64 as *const () as usize
        }
        "alphaValue" => objc_window_alpha_value as *const () as usize,
        "minPossiblePositionOfDividerAtIndex:" => objc_split_min_possible_pos as *const () as usize,
        "maxPossiblePositionOfDividerAtIndex:" => objc_split_max_possible_pos as *const () as usize,
        "constant" => objc_constraint_constant as *const () as usize,
        "doubleValue" => objc_number_double_value as *const () as usize,
        "floatValue" => objc_number_float_value as *const () as usize,
        "setDoubleValue:" => objc_control_set_double_value as *const () as usize,
        "setFloatValue:" => objc_control_set_float_value as *const () as usize,
        "setMinValue:" => objc_control_set_min_value as *const () as usize,
        "setMaxValue:" => objc_control_set_max_value as *const () as usize,
        "doubleForKey:" => objc_defaults_double_for_key as *const () as usize,
        "floatForKey:" => objc_defaults_float_for_key as *const () as usize,
        "setDouble:forKey:" => objc_defaults_set_double_for_key as *const () as usize,
        "setFloat:forKey:" => objc_defaults_set_float_for_key as *const () as usize,
        "systemFontSizeForControlSize:" => {
            objc_system_font_size_for_control_size as *const () as usize
        }
        "scrollerWidthForControlSize:scrollerStyle:" => {
            objc_scroller_width as *const () as usize
        }
        "contentSize" | "fittingSize" => objc_view_content_size as *const () as usize,
        "naturalSize" | "presentationSize" => crate::avfoundation::av_track_natural_size as *const () as usize,
        "nominalFrameRate" => crate::avfoundation::av_track_nominal_frame_rate as *const () as usize,
        "rate" => crate::avfoundation::av_player_rate as *const () as usize,
        "setRate:" => crate::avfoundation::av_player_set_rate as *const () as usize,
        "seekToTime:" => crate::avfoundation::av_player_seek_to_time as *const () as usize,
        "seekToTime:toleranceBefore:toleranceAfter:" => {
            crate::avfoundation::av_player_seek_to_time_tolerance as *const () as usize
        }
        "seekToTime:toleranceBefore:toleranceAfter:completionHandler:" => {
            crate::avfoundation::av_player_seek_to_time_tolerance_completion as *const () as usize
        }
        "hasNewPixelBufferForItemTime:" => {
            crate::avfoundation::av_video_output_has_new_pixel_buffer as *const () as usize
        }
        "copyPixelBufferForItemTime:itemTimeForDisplay:" => {
            crate::avfoundation::av_video_output_copy_pixel_buffer as *const () as usize
        }
        "initStandardFormatWithSampleRate:channels:" => objc_avaudio_format_init_standard as *const () as usize,
        "sampleRate" => objc_avaudio_format_sample_rate as *const () as usize,
        "rangeAtIndex:" => crate::objc::dispatch::foundation_ext_real::objc_text_checking_range_at_index as *const () as usize,
        "initWithDoubleValue:unit:" => crate::objc::dispatch::foundation_ext_real::objc_measurement_init as *const () as usize,
        "setTimeRange:" => objc_set_time_range_imp as *const () as usize,
        "intrinsicContentSize" => objc_intrinsic_content_size as *const () as usize,
        "decodeDoubleForKey:" => objc_decode_double_for_key as *const () as usize,
        "decodeFloatForKey:" => objc_decode_float_for_key as *const () as usize,
        "systemUptime" => objc_system_uptime as *const () as usize,
        "convertSizeToBacking:"
        | "convertSizeFromBacking:"
        | "convertPointToBacking:"
        | "convertPointFromBacking:" => objc_identity_cgsize as *const () as usize,
        "locationInWindow" => objc_event_location_in_window as *const () as usize,
        "mouseLocation" => objc_event_mouse_location as *const () as usize,
        "draggingLocation" => objc_dragging_location as *const () as usize,
        "size" => objc_image_size as *const () as usize,
        "deltaY" | "scrollingDeltaY" => objc_event_delta_y as *const () as usize,
        "deltaX" | "scrollingDeltaX" => objc_event_delta_zero as *const () as usize,
        "timestamp" => objc_event_timestamp as *const () as usize,
        "convertPoint:toView:" => objc_convert_point_to_view as *const () as usize,
        "convertPoint:fromView:" => objc_convert_point_from_view as *const () as usize,
        "hitTest:" => objc_view_hit_test as *const () as usize,
        "scrollToPoint:" => objc_scroll_to_point as *const () as usize,
        "magnification" => objc_scroll_magnification as *const () as usize,
        "setMagnification:" => objc_scroll_set_magnification as *const () as usize,
        "moveToPoint:" => objc_bezier_move_to as *const () as usize,
        "lineToPoint:" => objc_bezier_line_to as *const () as usize,
        "curveToPoint:controlPoint1:controlPoint2:" => objc_bezier_curve_to as *const () as usize,
        "appendBezierPathWithOvalInRect:" => objc_bezier_append_oval as *const () as usize,
        "appendBezierPathWithArcWithCenter:radius:startAngle:endAngle:" => {
            objc_bezier_append_arc as *const () as usize
        }
        "position" => objc_calayer_position as *const () as usize,
        "setPosition:" => objc_calayer_set_position as *const () as usize,
        "anchorPoint" => objc_calayer_anchor_point as *const () as usize,
        "setAnchorPoint:" => objc_calayer_set_anchor_point as *const () as usize,
        "setDuration:" => objc_ca_anim_set_duration as *const () as usize,
        "duration" => objc_ca_anim_duration as *const () as usize,
        "opacity" => objc_calayer_opacity as *const () as usize,
        "pressure" => objc_event_pressure as *const () as usize,
        "drawableSize" => objc_metal_drawable_size as *const () as usize,
        "setDrawableSize:" => objc_metal_set_drawable_size as *const () as usize,
        "redComponent" => objc_color_red_component as *const () as usize,
        "greenComponent" => objc_color_green_component as *const () as usize,
        "blueComponent" => objc_color_blue_component as *const () as usize,
        "alphaComponent" => objc_color_alpha_component as *const () as usize,
        "blendedColorWithFraction:ofColor:" => objc_color_blended_with_fraction as *const () as usize,
        "minSize" => objc_window_min_size as *const () as usize,
        "setMinSize:" => objc_window_set_min_size as *const () as usize,
        "maxSize" => objc_window_max_size as *const () as usize,
        "setMaxSize:" => objc_window_set_max_size as *const () as usize,
        "multiplier" => objc_constraint_multiplier as *const () as usize,
        "priority" => objc_constraint_priority as *const () as usize,
        "setPriority:" => objc_constraint_set_priority as *const () as usize,
        "rowAtPoint:" => objc_table_row_at_point as *const () as usize,
        "columnAtPoint:" => objc_table_column_at_point as *const () as usize,
        "indentationPerLevel" => objc_outline_indentation_per_level as *const () as usize,
        "transformPoint:" => objc_affine_transform_point as *const () as usize,
        "shadowBlurRadius" => objc_shadow_blur_radius as *const () as usize,
        "lineSpacing" => objc_paragraph_line_spacing as *const () as usize,
        "setFrameSize:" => objc_set_frame_size as *const () as usize,
        "setFrameOrigin:" => objc_set_frame_origin as *const () as usize,
        "resizeSubviewsWithOldSize:" => objc_resize_subviews_with_old_size as *const () as usize,
        "resizeWithOldSuperviewSize:" => objc_resize_with_old_superview_size as *const () as usize,
        "dateWithTimeIntervalSinceNow:" => {
            objc_date_with_time_interval_since_now as *const () as usize
        }
        "initWithTimeIntervalSinceNow:" => {
            objc_init_with_time_interval_since_now as *const () as usize
        }
        "dateWithTimeIntervalSinceReferenceDate:" => {
            objc_date_with_time_interval_since_ref as *const () as usize
        }
        "initWithTimeIntervalSinceReferenceDate:" => {
            objc_init_with_time_interval_since_ref as *const () as usize
        }
        "dateWithTimeIntervalSince1970:" => {
            objc_date_with_time_interval_since_1970 as *const () as usize
        }
        "initWithTimeIntervalSince1970:" => {
            objc_init_with_time_interval_since_1970 as *const () as usize
        }
        "dateWithTimeInterval:sinceDate:" => {
            objc_date_with_time_interval_since_date as *const () as usize
        }
        "initWithTimeInterval:sinceDate:" => {
            objc_init_with_time_interval_since_date as *const () as usize
        }
        "timeIntervalSinceNow" => objc_time_interval_since_now as *const () as usize,
        "timeIntervalSinceReferenceDate" => objc_time_interval_since_ref as *const () as usize,
        "timeIntervalSince1970" => objc_time_interval_since_1970 as *const () as usize,
        "timeIntervalSinceDate:" => objc_time_interval_since_date as *const () as usize,
        "systemFontOfSize:"
        | "userFontOfSize:"
        | "labelFontOfSize:"
        | "menuFontOfSize:"
        | "menuBarFontOfSize:"
        | "titleBarFontOfSize:"
        | "toolTipsFontOfSize:"
        | "controlContentFontOfSize:"
        | "messageFontOfSize:" => objc_nsfont_system as *const () as usize,
        "systemFontOfSize:weight:" => objc_nsfont_system_weight as *const () as usize,
        "boldSystemFontOfSize:" => objc_nsfont_bold_system as *const () as usize,
        "monospacedSystemFontOfSize:weight:"
        | "monospacedDigitSystemFontOfSize:weight:" => objc_nsfont_mono as *const () as usize,
        "userFixedPitchFontOfSize:" => objc_nsfont_mono_simple as *const () as usize,
        "fontWithName:size:" => objc_nsfont_with_name_size as *const () as usize,
        "fontWithDescriptor:size:" => objc_nsfont_with_desc_size as *const () as usize,
        "fontWithSize:" => objc_nsfont_copy_with_size as *const () as usize,
        "systemFontSize" => objc_nsfont_system_size as *const () as usize,
        "smallSystemFontSize" => objc_nsfont_small_size as *const () as usize,
        "labelFontSize" => objc_nsfont_label_size as *const () as usize,
        "pointSize" => objc_nsfont_point_size as *const () as usize,
        "ascender" => objc_nsfont_ascender as *const () as usize,
        "descender" => objc_nsfont_descender as *const () as usize,
        "leading" => objc_nsfont_leading as *const () as usize,
        "capHeight" => objc_nsfont_cap_height as *const () as usize,
        "xHeight" => objc_nsfont_x_height as *const () as usize,
        "underlinePosition" => objc_nsfont_underline_pos as *const () as usize,
        "underlineThickness" => objc_nsfont_underline_thick as *const () as usize,
        "italicAngle" => objc_nsfont_italic_angle as *const () as usize,
        _ => 0,
    }
}

pub(in crate::objc) static AVAUDIO_FORMATS: std::sync::LazyLock<
    std::sync::Mutex<HashMap<usize, (f64, u32)>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

pub(in crate::objc) extern "C" fn objc_avaudio_format_init_standard(
    self_obj: *mut c_void,
    _sel: *const c_char,
    channels: u32,
    sample_rate: f64,
) -> *mut c_void {
    if !self_obj.is_null() {
        AVAUDIO_FORMATS
            .lock()
            .unwrap()
            .insert(self_obj as usize, (sample_rate, channels.max(1)));
    }
    self_obj
}

pub(in crate::objc) extern "C" fn objc_avaudio_format_sample_rate(
    self_obj: *mut c_void,
    _sel: *const c_char,
) -> f64 {
    AVAUDIO_FORMATS
        .lock()
        .unwrap()
        .get(&(self_obj as usize))
        .map(|&(sr, _)| sr)
        .unwrap_or(44100.0)
}

extern "C" fn objc_kvo_setter_trampoline(
    self_obj: *mut c_void,
    sel: *const c_char,
    a1: usize,
    a2: usize,
    a3: usize,
    a4: usize,
) -> *mut c_void {
    let sname = sel_str(sel);
    let cls = unsafe { *(self_obj as *const *const MachOObjcClass) };
    let imp = lookup_imp_from_class(cls, sname);
    let ret = if imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char, usize, usize, usize, usize) -> *mut c_void =
            unsafe { core::mem::transmute(imp) };
        f(self_obj, sel, a1, a2, a3, a4)
    } else {
        core::ptr::null_mut()
    };
    if let Some(stem) = sname.strip_prefix("set").and_then(|s| s.strip_suffix(':')) {
        let mut chars = stem.chars();
        if let Some(first) = chars.next() {
            let key = format!("{}{}", first.to_lowercase(), chars.as_str());
            notify_kvo_and_bindings(self_obj, &key);
        }
    }
    ret
}

pub(in crate::objc) fn resolve_guest_macho_imp(self_obj: *mut c_void, sel: *const c_char) -> usize {
    let saddr = self_obj as usize;
    if !is_valid_ptr(saddr) || sel.is_null() {
        return 0;
    }
    let sname = sel_str(sel);
    if sname.is_empty() {
        return 0;
    }
    let cls = unsafe { *(self_obj as *const *const MachOObjcClass) };
    let imp = lookup_imp_from_class(cls, sname);
    if let Some(filter) = trace_sel_filter() {
        if filter.iter().any(|f| f == sname || f == "*") {
            eprintln!(
                "[macrun-sel] -[{} {sname}] self=0x{saddr:x} -> {}",
                obj_class_label(self_obj),
                if imp != 0 { "guest" } else { "builtin" }
            );
        }
    }
    if imp != 0 {
        if sname.len() > 4
            && sname.starts_with("set")
            && sname.ends_with(':')
            && sname.bytes().filter(|&b| b == b':').count() == 1
            && (KVO_OBSERVERS.with(|m| m.contains_key(&saddr))
                || bindings::is_object_observed_by_bindings(saddr))
        {
            return objc_kvo_setter_trampoline as *const () as usize;
        }
        return imp;
    }
    0
}

pub(in crate::objc) extern "C" fn resolve_macho_imp(self_obj: *mut c_void, sel: *const c_char) -> usize {
    if !self_obj.is_null() && !sel.is_null() && is_objc_class(self_obj as *const c_void) {
        let sname = sel_str(sel);
        if !matches!(sname, "initialize" | "load") {
            ensure_class_initialized(self_obj as *const c_void);
        }
    }
    let imp = resolve_guest_macho_imp(self_obj, sel);
    if imp != 0 {
        return imp;
    }
    if sel.is_null() {
        return 0;
    }
    builtin_float_imp(sel_str(sel))
}

pub(in crate::objc) extern "C" fn resolve_macho_super_imp(sup: *const MachOObjcSuper, sel: *const c_char) -> usize {
    if !is_valid_ptr(sup as usize) || sel.is_null() {
        return 0;
    }
    let sname = sel_str(sel);
    if sname.is_empty() {
        return 0;
    }
    let cur_cls = unsafe { (*sup).current_class };
    if !is_valid_ptr(cur_cls as usize) {
        return 0;
    }
    let super_cls = unsafe { (*cur_cls).superclass };
    let imp = lookup_imp_from_class(super_cls, sname);
    if imp != 0 {
        return imp;
    }
    builtin_float_imp(sname)
}

/// Register-preserving x86_64 `objc_msgSend` trampoline.
/// Tail-jumps to real compiled Mach-O `IMP`s with all GPRs, XMMs, and stack arguments intact,
/// falling back to `objc_msg_send_builtin` for AppKit/Foundation built-in classes.
#[unsafe(naked)]
pub unsafe extern "C" fn objc_msg_send() {
    core::arch::naked_asm!(
        "test rdi, rdi",
        "jz 3f",
        "sub rsp, 184",
        "mov [rsp + 0], rdi",
        "mov [rsp + 8], rsi",
        "mov [rsp + 16], rdx",
        "mov [rsp + 24], rcx",
        "mov [rsp + 32], r8",
        "mov [rsp + 40], r9",
        "movaps [rsp + 48], xmm0",
        "movaps [rsp + 64], xmm1",
        "movaps [rsp + 80], xmm2",
        "movaps [rsp + 96], xmm3",
        "movaps [rsp + 112], xmm4",
        "movaps [rsp + 128], xmm5",
        "movaps [rsp + 144], xmm6",
        "movaps [rsp + 160], xmm7",
        "call {resolve}",
        "movaps xmm7, [rsp + 160]",
        "movaps xmm6, [rsp + 144]",
        "movaps xmm5, [rsp + 128]",
        "movaps xmm4, [rsp + 112]",
        "movaps xmm3, [rsp + 96]",
        "movaps xmm2, [rsp + 80]",
        "movaps xmm1, [rsp + 64]",
        "movaps xmm0, [rsp + 48]",
        "mov r9, [rsp + 40]",
        "mov r8, [rsp + 32]",
        "mov rcx, [rsp + 24]",
        "mov rdx, [rsp + 16]",
        "mov rsi, [rsp + 8]",
        "mov rdi, [rsp + 0]",
        "add rsp, 184",
        "test rax, rax",
        "jz 2f",
        "jmp rax",
        "2:",
        "jmp {builtin}",
        "3:",
        "xor eax, eax",
        "xor edx, edx",
        "pxor xmm0, xmm0",
        "pxor xmm1, xmm1",
        "ret",
        resolve = sym resolve_macho_imp,
        builtin = sym objc_msg_send_builtin,
    );
}

/// Register-preserving x86_64 `objc_msgSendSuper2` trampoline.
#[unsafe(naked)]
pub unsafe extern "C" fn objc_msg_send_super2() {
    core::arch::naked_asm!(
        "test rdi, rdi",
        "jz 3f",
        "sub rsp, 184",
        "mov [rsp + 0], rdi",
        "mov [rsp + 8], rsi",
        "mov [rsp + 16], rdx",
        "mov [rsp + 24], rcx",
        "mov [rsp + 32], r8",
        "mov [rsp + 40], r9",
        "movaps [rsp + 48], xmm0",
        "movaps [rsp + 64], xmm1",
        "movaps [rsp + 80], xmm2",
        "movaps [rsp + 96], xmm3",
        "movaps [rsp + 112], xmm4",
        "movaps [rsp + 128], xmm5",
        "movaps [rsp + 144], xmm6",
        "movaps [rsp + 160], xmm7",
        "call {resolve_super}",
        "movaps xmm7, [rsp + 160]",
        "movaps xmm6, [rsp + 144]",
        "movaps xmm5, [rsp + 128]",
        "movaps xmm4, [rsp + 112]",
        "movaps xmm3, [rsp + 96]",
        "movaps xmm2, [rsp + 80]",
        "movaps xmm1, [rsp + 64]",
        "movaps xmm0, [rsp + 48]",
        "mov r9, [rsp + 40]",
        "mov r8, [rsp + 32]",
        "mov rcx, [rsp + 24]",
        "mov rdx, [rsp + 16]",
        "mov rsi, [rsp + 8]",
        "mov rdi, [rsp + 0]",
        "add rsp, 184",
        "mov rdi, [rdi]",
        "test rdi, rdi",
        "jz 3f",
        "test rax, rax",
        "jz 2f",
        "jmp rax",
        "2:",
        "jmp {builtin}",
        "3:",
        "xor eax, eax",
        "xor edx, edx",
        "pxor xmm0, xmm0",
        "pxor xmm1, xmm1",
        "ret",
        resolve_super = sym resolve_macho_super_imp,
        builtin = sym objc_msg_send_builtin,
    );
}

pub(in crate::objc) fn sel_str<'a>(sel: *const c_char) -> &'a str {
    if sel.is_null() {
        return "";
    }
    unsafe { CStr::from_ptr(sel) }.to_str().unwrap_or("")
}

pub extern "C" fn objc_autorelease_pool_push() -> *mut c_void {
    0x1 as *mut c_void
}

pub extern "C" fn objc_autorelease_pool_pop(_pool: *mut c_void) {}

static OBJC_REFCOUNTS: std::sync::LazyLock<std::sync::Mutex<HashMap<usize, usize>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

pub extern "C" fn objc_retain(obj: *mut c_void) -> *mut c_void {
    let _ = retain_nsgl_object(obj);
    if !obj.is_null() {
        if let Some(rc) = OBJC_REFCOUNTS.lock().unwrap().get_mut(&(obj as usize)) {
            *rc = rc.saturating_add(1);
        }
    }
    obj
}

/// Objects that have been handed to built-in AppKit/Foundation code (as message arguments or as
/// nib-instantiated objects). Built-in containers do not participate in retain/release, so the
/// guest-visible retain count of these objects is not authoritative and they must never be
/// treated as deallocated (which would zero `__weak` references to still-live objects).
static OBJC_ESCAPED: std::sync::LazyLock<std::sync::Mutex<std::collections::HashSet<usize>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(std::collections::HashSet::new()));

/// Mark a tracked guest object as retained by built-in runtime state.
pub(in crate::objc) fn mark_objc_escaped(obj: usize) {
    if obj == 0 {
        return;
    }
    if OBJC_REFCOUNTS.lock().unwrap().contains_key(&obj) {
        OBJC_ESCAPED.lock().unwrap().insert(obj);
    }
}

pub extern "C" fn objc_release(obj: *mut c_void) {
    let _ = release_nsgl_object(obj);
    if !obj.is_null() {
        let mut zeroed = false;
        {
            let mut map = OBJC_REFCOUNTS.lock().unwrap();
            if let Some(rc) = map.get_mut(&(obj as usize)) {
                if *rc <= 1 {
                    map.remove(&(obj as usize));
                    zeroed = true;
                } else {
                    *rc -= 1;
                }
            }
        }
        // Only objects owned exclusively by guest code are considered deallocated when their
        // retain count reaches zero; escaped objects may still be referenced by built-in state.
        if zeroed && !OBJC_ESCAPED.lock().unwrap().contains(&(obj as usize)) {
            crate::objc_extra::zero_weak_refs_for(obj as usize);
        }
    }
}

pub extern "C" fn objc_autorelease(obj: *mut c_void) -> *mut c_void {
    obj
}

pub extern "C" fn objc_autorelease_return_value(obj: *mut c_void) -> *mut c_void {
    obj
}

pub extern "C" fn objc_retain_autoreleased_return_value(obj: *mut c_void) -> *mut c_void {
    obj
}

pub extern "C" fn objc_store_strong(location: *mut *mut c_void, obj: *mut c_void) {
    if !location.is_null() {
        let prev = unsafe { *location };
        if prev == obj {
            return;
        }
        objc_retain(obj);
        unsafe { *location = obj };
        objc_release(prev);
    }
}

unsafe extern "C" {
    pub(in crate::objc) fn calloc(nmemb: usize, size: usize) -> *mut c_void;
}

pub extern "C" fn objc_alloc(cls: *mut c_void) -> *mut c_void {
    objc_alloc_extra(cls, 0)
}

static INITIALIZED_CLASSES: std::sync::LazyLock<
    std::sync::RwLock<std::collections::HashSet<usize>>,
> = std::sync::LazyLock::new(|| std::sync::RwLock::new(std::collections::HashSet::new()));

/// Invoke `+initialize` on a guest/dynamic Objective-C class once (superclass first),
/// without holding `INITIALIZED_CLASSES` across guest code.
pub(crate) fn ensure_class_initialized(cls: *const c_void) {
    let cls_addr = cls as usize;
    if !is_valid_ptr(cls_addr) {
        return;
    }
    if INITIALIZED_CLASSES.read().unwrap().contains(&cls_addr) {
        return;
    }
    if !is_objc_class(cls) {
        return;
    }
    let mc = unsafe { &*(cls as *const MachOObjcClass) };
    let meta = mc.isa;
    if !is_valid_ptr(meta as usize)
        || (meta as usize) == (&raw const OBJC_METACLASS_NSOBJECT) as usize
    {
        return;
    }
    {
        let mut guard = INITIALIZED_CLASSES.write().unwrap();
        if !guard.insert(cls_addr) {
            return;
        }
    }
    let sup = mc.superclass as *const c_void;
    if !sup.is_null() && sup != cls {
        ensure_class_initialized(sup);
    }
    let imp = lookup_imp_from_class(meta, "initialize");
    if imp != 0 {
        let init_sel = sel_register_name(c"initialize".as_ptr());
        let f: extern "C" fn(*mut c_void, *const c_char) = unsafe { core::mem::transmute(imp) };
        f(cls as *mut c_void, init_sel);
    }
}

/// Real `_objc_opt_self`: ensures class `+initialize` runs when called on a class object,
/// and returns `obj` directly without retaining.
pub extern "C" fn objc_opt_self(obj: *mut c_void) -> *mut c_void {
    if !obj.is_null() && is_objc_class(obj as *const c_void) {
        ensure_class_initialized(obj as *const c_void);
    }
    obj
}

pub fn objc_alloc_extra(cls: *mut c_void, extra_bytes: usize) -> *mut c_void {
    if cls.is_null() {
        return core::ptr::null_mut();
    }
    ensure_class_initialized(cls as *const c_void);
    let sz = macho_instance_size(cls).saturating_add(extra_bytes.min(1024 * 1024));
    let mem = unsafe { calloc(1, sz) };
    if !mem.is_null() {
        unsafe { *(mem as *mut *const ObjcClass) = cls as *const ObjcClass };
        OBJC_REFCOUNTS.lock().unwrap().insert(mem as usize, 1);
    }
    mem
}

pub extern "C" fn objc_alloc_init(cls: *mut c_void) -> *mut c_void {
    objc_opt_new(cls as *const c_void)
}

pub(crate) fn is_objc_class(obj: *const c_void) -> bool {
    if !is_valid_ptr(obj as usize) {
        return false;
    }
    let mc = unsafe { &*(obj as *const MachOObjcClass) };
    if mc.vtable as usize == OBJC_CLASS_MAGIC {
        return true;
    }
    let cls = mc.isa;
    if is_valid_ptr(cls as usize) {
        let cls_mc = unsafe { &*cls };
        if cls_mc.vtable as usize != OBJC_CLASS_MAGIC {
            let ro_addr = cls_mc.data & !7usize;
            if is_valid_ptr(ro_addr) {
                let flags = unsafe { (*(ro_addr as *const MachOClassRo)).flags };
                if (flags & 1) != 0 {
                    return true;
                }
            }
        }
    }
    false
}


pub(in crate::objc) fn trace_unknown_sel() -> bool {
    pub(in crate::objc) static CACHED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *CACHED.get_or_init(|| std::env::var_os("MACRUN_TRACE_UNKNOWN").is_some())
}

pub(in crate::objc) fn obj_class_label(obj: *mut c_void) -> String {
    if obj.is_null() {
        return "nil".into();
    }
    if cf::read_cf_string(obj).is_some() {
        return "NSString".into();
    }
    let cls = objc_class_of(obj as *const c_void) as usize;
    macho_class_name(cls).map(|s| s.to_string()).unwrap_or_else(|| "?".into())
}

/// `MACRUN_TRACE_SEL=sel1,sel2` prints guest dispatches of the listed selectors.
pub(in crate::objc) fn trace_sel_filter() -> &'static Option<Vec<String>> {
    pub(in crate::objc) static CACHED: std::sync::OnceLock<Option<Vec<String>>> = std::sync::OnceLock::new();
    CACHED.get_or_init(|| {
        std::env::var("MACRUN_TRACE_SEL")
            .ok()
            .map(|v| v.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect())
    })
}

/// System V AMD64 hidden `sret` return for struct-returning ObjC methods (> 16 bytes),
/// dispatching guest Mach-O `stret` methods first and falling back to built-in framework handlers.
#[allow(clippy::too_many_arguments)]
pub extern "C" fn objc_msg_send_stret_abi(
    sret: *mut c_void,
    self_obj: *mut c_void,
    sel: *const c_char,
    a1: usize,
    a2: usize,
    a3: usize,
    xmm0: f64,
    xmm1: f64,
    xmm2: f64,
    xmm3: f64,
    stack_rect: darwin_gui::coregraphics::CGRect,
) -> *mut c_void {
    if !self_obj.is_null() && !sel.is_null() {
        let imp = resolve_guest_macho_imp(self_obj, sel);
        if imp != 0 {
            let f: extern "C" fn(
                *mut c_void,
                *mut c_void,
                *const c_char,
                usize,
                usize,
                usize,
                f64,
                f64,
                f64,
                f64,
                darwin_gui::coregraphics::CGRect,
            ) -> *mut c_void = unsafe { core::mem::transmute(imp) };
            return f(sret, self_obj, sel, a1, a2, a3, xmm0, xmm1, xmm2, xmm3, stack_rect);
        }
    }
    objc_msg_send_stret(sret, self_obj, sel, a1, a2, a3, stack_rect)
}

pub extern "C" fn objc_msg_send_stret(
    sret: *mut c_void,
    self_obj: *mut c_void,
    sel: *const c_char,
    _a1: usize,
    _a2: usize,
    _a3: usize,
    stack_rect: darwin_gui::coregraphics::CGRect,
) -> *mut c_void {
    let sname = sel_str(sel);
    if trace_objc() {
        eprintln!("[macrun-objc-stret] {sname}");
    }
    if !sret.is_null() {
        match sname {
            "duration" => {
                if let Some(t) = crate::avfoundation::av_duration_cmtime(self_obj as usize) {
                    unsafe { *(sret as *mut crate::media::CMTime) = t };
                } else {
                    unsafe { core::ptr::write_bytes(sret as *mut u8, 0, 24) };
                }
            }
            "preferredTransform" => unsafe {
                let id = [1.0f64, 0.0, 0.0, 1.0, 0.0, 0.0];
                core::ptr::copy_nonoverlapping(id.as_ptr(), sret as *mut f64, 6);
            },
            "currentTime" | "itemTimeForHostTime:" => unsafe {
                *(sret as *mut crate::media::CMTime) =
                    crate::avfoundation::av_player_current_cmtime(self_obj as usize).unwrap_or(
                        crate::media::CMTime {
                            value: 0,
                            timescale: 600,
                            flags: 1,
                            epoch: 0,
                        },
                    );
            },
            "timeRange" => {
                if let Some(r) = crate::avfoundation::av_time_range(self_obj as usize) {
                    unsafe { *(sret as *mut crate::media::CMTimeRange) = r };
                } else {
                    unsafe { core::ptr::write_bytes(sret as *mut u8, 0, 48) };
                }
            }
            "operatingSystemVersion" => unsafe {
                let os = darwin_sys::os_version::active_os_strings();
                let ver = sret as *mut NsOperatingSystemVersion;
                (*ver).major = os.major as i64;
                (*ver).minor = os.minor as i64;
                (*ver).patch = os.patch as i64;
            },
            "boundingRectForFont" => unsafe {
                *(sret as *mut darwin_gui::coregraphics::CGRect) =
                    darwin_gui::coretext::ct_font_get_bbox(self_obj);
            },
            "rectValue" => unsafe {
                *(sret as *mut darwin_gui::coregraphics::CGRect) =
                    crate::objc::dispatch::foundation_io::nsvalue_read_rect(self_obj as usize)
                        .unwrap_or_default();
            },
            "convertRectToBacking:"
            | "convertRectFromBacking:"
            | "contentRectForFrameRect:"
            | "frameRectForContentRect:"
            | "contentRectForFrameRect:styleMask:"
            | "frameRectForContentRect:styleMask:"
            | "constrainFrameRect:toScreen:" => unsafe {
                *(sret as *mut darwin_gui::coregraphics::CGRect) = sanitize_view_rect(stack_rect);
            },
            "convertRect:toView:" => unsafe {
                *(sret as *mut darwin_gui::coregraphics::CGRect) =
                    convert_rect_impl(self_obj as usize, stack_rect, _a1, true);
            },
            "convertRect:fromView:" => unsafe {
                *(sret as *mut darwin_gui::coregraphics::CGRect) =
                    convert_rect_impl(self_obj as usize, stack_rect, _a1, false);
            },
            "rectOfRow:" => unsafe {
                *(sret as *mut darwin_gui::coregraphics::CGRect) =
                    table_rect_of_row(self_obj as usize, _a1 as isize);
            },
            "rectOfColumn:" => unsafe {
                *(sret as *mut darwin_gui::coregraphics::CGRect) =
                    table_rect_of_column(self_obj as usize, _a1 as isize);
            },
            "convertRectToScreen:" => {
                sync_window_origin_from_x11(self_obj as usize);
                let frame = window_frame_or_default(self_obj as usize);
                let ox = if stack_rect.origin.x.is_finite() {
                    stack_rect.origin.x
                } else {
                    0.0
                };
                let oy = if stack_rect.origin.y.is_finite() {
                    stack_rect.origin.y
                } else {
                    0.0
                };
                let sw = if stack_rect.size.width.is_finite() {
                    stack_rect.size.width
                } else {
                    0.0
                };
                let sh = if stack_rect.size.height.is_finite() {
                    stack_rect.size.height
                } else {
                    0.0
                };
                unsafe {
                    *(sret as *mut darwin_gui::coregraphics::CGRect) =
                        darwin_gui::coregraphics::CGRect {
                            origin: darwin_gui::coregraphics::CGPoint {
                                x: frame.origin.x + ox,
                                y: frame.origin.y + oy,
                            },
                            size: darwin_gui::coregraphics::CGSize {
                                width: sw,
                                height: sh,
                            },
                        };
                }
            }
            "convertRectFromScreen:" => {
                sync_window_origin_from_x11(self_obj as usize);
                let frame = window_frame_or_default(self_obj as usize);
                let ox = if stack_rect.origin.x.is_finite() {
                    stack_rect.origin.x
                } else {
                    0.0
                };
                let oy = if stack_rect.origin.y.is_finite() {
                    stack_rect.origin.y
                } else {
                    0.0
                };
                let sw = if stack_rect.size.width.is_finite() {
                    stack_rect.size.width
                } else {
                    0.0
                };
                let sh = if stack_rect.size.height.is_finite() {
                    stack_rect.size.height
                } else {
                    0.0
                };
                unsafe {
                    *(sret as *mut darwin_gui::coregraphics::CGRect) =
                        darwin_gui::coregraphics::CGRect {
                            origin: darwin_gui::coregraphics::CGPoint {
                                x: ox - frame.origin.x,
                                y: oy - frame.origin.y,
                            },
                            size: darwin_gui::coregraphics::CGSize {
                                width: sw,
                                height: sh,
                            },
                        };
                }
            }
            "frame" | "visibleFrame" | "bounds" | "documentVisibleRect" => {
                if sname == "frame" {
                    sync_window_origin_from_x11(self_obj as usize);
                }
                let frame_view_win = FRAME_VIEW_TO_WINDOW
                    .lock()
                    .get(&(self_obj as usize))
                    .copied();
                let mut rect_val = if let Some(w) = frame_view_win {
                    let wf = WINDOW_FRAMES
                        .lock()
                        .get(&w)
                        .copied()
                        .unwrap_or_else(|| window_frame_or_default(w));
                    darwin_gui::coregraphics::CGRect {
                        origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                        size: wf.size,
                    }
                } else {
                    let stored = {
                        let map = WINDOW_FRAMES.lock();
                        let self_frame = map.get(&(self_obj as usize)).copied();
                        self_frame.or_else(|| {
                            if sname == "bounds" || sname == "documentVisibleRect" {
                                VIEW_TO_WINDOW
                                    .lock()
                                    .get(&(self_obj as usize))
                                    .copied()
                                    .and_then(|w| map.get(&w).copied())
                            } else {
                                None
                            }
                        })
                    };
                    if let Some(r) = stored {
                        if sname == "documentVisibleRect" {
                            let (ox, oy) = SCROLL_ORIGINS
                                .lock()
                                .get(&(self_obj as usize))
                                .copied()
                                .unwrap_or((0.0, 0.0));
                            darwin_gui::coregraphics::CGRect {
                                origin: darwin_gui::coregraphics::CGPoint { x: ox, y: oy },
                                size: r.size,
                            }
                        } else if sname == "bounds" {
                            darwin_gui::coregraphics::CGRect {
                                origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                                size: r.size,
                            }
                        } else {
                            r
                        }
                    } else {
                        let (w, h) = darwin_gui::x11_backend::screen_dimensions();
                        darwin_gui::coregraphics::CGRect {
                            origin: darwin_gui::coregraphics::CGPoint { x: 0.0, y: 0.0 },
                            size: darwin_gui::coregraphics::CGSize {
                                width: w,
                                height: h,
                            },
                        }
                    }
                };
                if sname == "visibleFrame" {
                    let is_screen = self_obj as usize
                        == (&raw const NSSCREEN_MAIN_SINGLETON) as usize
                        || objc_opt_is_kind_of_class(
                            self_obj as *const c_void,
                            (&raw const OBJC_CLASS_NSSCREEN) as *const c_void,
                        ) != 0
                        || NSSCREEN_REGISTRY
                            .lock()
                            .unwrap()
                            .as_ref()
                            .is_some_and(|list| list.iter().any(|(p, _, _)| *p == self_obj as usize));
                    if is_screen && rect_val.size.height >= 400.0 {
                        // Reserve space for desktop taskbar/dock (bottom in Cocoa coords)
                        // and macrun menu bar (26px) + compositor window titlebar (top).
                        const BOTTOM_DOCK_RESERVE: f64 = 56.0;
                        const TOP_CHROME_RESERVE: f64 = 60.0;
                        rect_val.origin.y += BOTTOM_DOCK_RESERVE;
                        rect_val.size.height =
                            (rect_val.size.height - BOTTOM_DOCK_RESERVE - TOP_CHROME_RESERVE)
                                .max(240.0);
                    }
                }
                unsafe {
                    *(sret as *mut darwin_gui::coregraphics::CGRect) = rect_val;
                }
            }
            _ => unsafe {
                core::ptr::write_bytes(sret as *mut u8, 0, 32);
            },
        }
    }
    sret
}

/// `-[NSEvent pressure]` returns `float` in `xmm0` on x86_64 SysV ABI.
pub(in crate::objc) extern "C" fn objc_event_pressure(
    _self_obj: *mut c_void,
    _sel: *const c_char,
) -> f32 {
    1.0
}

pub extern "C" fn objc_msg_send_fpret(self_obj: *mut c_void, sel: *const c_char) -> f64 {
    match sel_str(sel) {
        "backingScaleFactor" | "userSpaceScaleFactor" => 1.0,
        "alphaValue" => objc_window_alpha_value(self_obj, sel),
        "systemUptime" => objc_system_uptime(self_obj, sel),
        "timeIntervalSinceNow" => ns_date_abs_time(self_obj as usize)
            .map(|t| t - current_cf_absolute_time())
            .unwrap_or(0.0),
        "timeIntervalSinceReferenceDate" => {
            if is_objc_class(self_obj) {
                current_cf_absolute_time()
            } else {
                ns_date_abs_time(self_obj as usize).unwrap_or(0.0)
            }
        }
        "timeIntervalSince1970" => ns_date_abs_time(self_obj as usize)
            .map(|t| t + NSDATE_EPOCH_OFFSET)
            .unwrap_or(0.0),
        _ => 0.0,
    }
}

pub extern "C" fn objc_set_associated_object(
    obj: *mut c_void,
    key: *const c_void,
    value: *mut c_void,
    policy: usize,
) {
    let store_val = if !value.is_null() && (policy & 0x3) == 3 {
        if let Some(s) = cf::read_cf_string(value) {
            cf::create_cf_string_from_str(&s)
        } else {
            let copied = msg_send0(value, c"copy");
            if copied.is_null() { value } else { copied }
        }
    } else {
        value
    };
    let mut guard = ASSOC_OBJECTS.lock();
    let map = &mut *guard;
    if store_val.is_null() {
        map.remove(&(obj as usize, key as usize));
    } else {
        map.insert((obj as usize, key as usize), store_val as usize);
    }
}

pub extern "C" fn objc_get_associated_object(obj: *const c_void, key: *const c_void) -> *mut c_void {
    let guard = ASSOC_OBJECTS.lock();
    guard.get(&(obj as usize, key as usize)).copied()
        .map(|p| p as *mut c_void)
        .unwrap_or(core::ptr::null_mut())
}

pub extern "C" fn objc_get_property(
    obj: *const c_void,
    _sel: *const c_char,
    offset: isize,
    _atomic: u8,
) -> *mut c_void {
    if obj.is_null() || offset < 0 {
        return core::ptr::null_mut();
    }
    let val = unsafe { *((obj as *const u8).offset(offset) as *const *mut c_void) };
    objc_retain(val)
}

pub extern "C" fn objc_set_property(
    obj: *mut c_void,
    sel: *const c_char,
    offset: isize,
    new_val: *mut c_void,
    _atomic: u8,
    copy: u8,
) {
    if copy != 0 {
        objc_set_property_copy(obj, sel, new_val, offset);
        return;
    }
    if obj.is_null() || offset < 0 {
        return;
    }
    let slot = unsafe { (obj as *mut u8).offset(offset) as *mut *mut c_void };
    objc_store_strong(slot, new_val);
}

pub extern "C" fn objc_set_property_copy(
    obj: *mut c_void,
    _sel: *const c_char,
    new_val: *mut c_void,
    offset: isize,
) {
    if obj.is_null() || offset < 0 {
        return;
    }
    let slot = unsafe { (obj as *mut u8).offset(offset) as *mut *mut c_void };
    let prev = unsafe { *slot };
    if prev == new_val && !is_objc_block(new_val) {
        return;
    }
    let copied = if new_val.is_null() {
        core::ptr::null_mut()
    } else if is_objc_block(new_val) {
        crate::dispatch::block_copy(new_val)
    } else {
        let c = msg_send0(new_val, c"copy");
        if c.is_null() { new_val } else { c }
    };
    if copied == new_val && !copied.is_null() && !is_objc_block(copied) {
        objc_retain(copied);
    }
    unsafe { *slot = copied };
    objc_release(prev);
}

pub extern "C" fn objc_set_property_simple(
    obj: *mut c_void,
    _sel: *const c_char,
    new_val: *mut c_void,
    offset: isize,
) {
    if obj.is_null() || offset < 0 {
        return;
    }
    let slot = unsafe { (obj as *mut u8).offset(offset) as *mut *mut c_void };
    objc_store_strong(slot, new_val);
}

pub extern "C" fn sel_register_name(name: *const c_char) -> *const c_char {
    if name.is_null() {
        return core::ptr::null();
    }
    let s = unsafe { CStr::from_ptr(name) }.to_string_lossy().into_owned();
    let mut guard = SELECTORS.lock();
    let map = &mut *guard;
    if let Some(&ptr) = map.get(&s) {
        return ptr as *const c_char;
    }
    let leaked = CString::new(s.as_str()).unwrap().into_raw() as usize;
    map.insert(s, leaked);
    leaked as *const c_char
}

pub extern "C" fn objc_look_up_class(name: *const c_char) -> *const c_void {
    if name.is_null() {
        return core::ptr::null();
    }
    let s = unsafe { CStr::from_ptr(name) }.to_string_lossy();
    match s.as_ref() {
        "NSObject" => return (&raw const OBJC_CLASS_NSOBJECT) as *const c_void,
        "NSProcessInfo" => return (&raw const OBJC_CLASS_NSPROCESSINFO) as *const c_void,
        "NSBundle" => return (&raw const OBJC_CLASS_NSBUNDLE) as *const c_void,
        "NSString" => return (&raw const OBJC_CLASS_NSSTRING) as *const c_void,
        "NSAutoreleasePool" => return (&raw const OBJC_CLASS_NSAUTORELEASEPOOL) as *const c_void,
        "NSNotificationCenter" => {
            return (&raw const OBJC_CLASS_NSNOTIFICATIONCENTER) as *const c_void;
        }
        "NSLocale" => return (&raw const OBJC_CLASS_NSLOCALE) as *const c_void,
        "NSUserDefaults" => return (&raw const OBJC_CLASS_NSUSERDEFAULTS) as *const c_void,
        "NSFileManager" => return (&raw const OBJC_CLASS_NSFILEMANAGER) as *const c_void,
        "NSThread" => return (&raw const OBJC_CLASS_NSTHREAD) as *const c_void,
        "NSRunLoop" => return (&raw const OBJC_CLASS_NSRUNLOOP) as *const c_void,
        "NSDate" => return (&raw const OBJC_CLASS_NSDATE) as *const c_void,
        "NSApplication" => return (&raw const OBJC_CLASS_NSAPPLICATION) as *const c_void,
        "NSScreen" => return (&raw const OBJC_CLASS_NSSCREEN) as *const c_void,
        "NSWindow" => return (&raw const OBJC_CLASS_NSWINDOW) as *const c_void,
        "NSPanel" => return (&raw const OBJC_CLASS_NSPANEL) as *const c_void,
        "NSView" => return (&raw const OBJC_CLASS_NSVIEW) as *const c_void,
        "NSImage" => return (&raw const OBJC_CLASS_NSIMAGE) as *const c_void,
        "NSFont" => return (&raw const OBJC_CLASS_NSFONT) as *const c_void,
        "NSFontManager" => return (&raw const OBJC_CLASS_NSFONTMANAGER) as *const c_void,
        "NSAlert" => return (&raw const OBJC_CLASS_NSALERT) as *const c_void,
        "NSButton" => return (&raw const OBJC_CLASS_NSBUTTON) as *const c_void,
        "NSPopUpButton" => return (&raw const OBJC_CLASS_NSPOPUPBUTTON) as *const c_void,
        "NSPopUpButtonCell" => return (&raw const OBJC_CLASS_NSPOPUPBUTTONCELL) as *const c_void,
        "NSTextField" => return (&raw const OBJC_CLASS_NSTEXTFIELD) as *const c_void,
        "NSOpenPanel" => return (&raw const OBJC_CLASS_NSOPENPANEL) as *const c_void,
        "NSSavePanel" => return (&raw const OBJC_CLASS_NSSAVEPANEL) as *const c_void,
        "NSOpenGLContext" => return (&raw const OBJC_CLASS_NSOPENGLCONTEXT) as *const c_void,
        "NSOpenGLPixelFormat" => {
            return (&raw const OBJC_CLASS_NSOPENGLPIXELFORMAT) as *const c_void;
        }
        "NSOpenGLView" => return (&raw const OBJC_CLASS_NSOPENGLVIEW) as *const c_void,
        "CALayer" => return (&raw const OBJC_CLASS_CALAYER) as *const c_void,
        "CATransaction" => return (&raw const OBJC_CLASS_CATRANSACTION) as *const c_void,
        "NSBitmapImageRep" => return (&raw const OBJC_CLASS_NSBITMAPIMAGEREP) as *const c_void,
        "NSGraphicsContext" => return (&raw const OBJC_CLASS_NSGRAPHICSCONTEXT) as *const c_void,
        "NSArray" => return (&raw const OBJC_CLASS_NSARRAY) as *const c_void,
        "NSConstantArray" => return (&raw const OBJC_CLASS_NSCONSTANTARRAY) as *const c_void,
        "NSData" => return (&raw const OBJC_CLASS_NSDATA) as *const c_void,
        "NSTimeZone" => return (&raw const OBJC_CLASS_NSTIMEZONE) as *const c_void,
        "NSHost" => return (&raw const OBJC_CLASS_NSHOST) as *const c_void,
        "NSUUID" => return (&raw const OBJC_CLASS_NSUUID) as *const c_void,
        "MTLCaptureManager" => return (&raw const OBJC_CLASS_MTLCAPTUREMANAGER) as *const c_void,
        "MTLCompileOptions" => return (&raw const OBJC_CLASS_MTLCOMPILEOPTIONS) as *const c_void,
        "MTLComputePipelineDescriptor" => return (&raw const OBJC_CLASS_MTLCOMPUTEPIPELINEDESCRIPTOR) as *const c_void,
        "MTLDepthStencilDescriptor" => return (&raw const OBJC_CLASS_MTLDEPTHSTENCILDESCRIPTOR) as *const c_void,
        "MTLRenderPassDescriptor" => return (&raw const OBJC_CLASS_MTLRENDERPASSDESCRIPTOR) as *const c_void,
        "MTLRenderPipelineDescriptor" => return (&raw const OBJC_CLASS_MTLRENDERPIPELINEDESCRIPTOR) as *const c_void,
        "MTLSamplerDescriptor" => return (&raw const OBJC_CLASS_MTLSAMPLERDESCRIPTOR) as *const c_void,
        "MTLStageInputOutputDescriptor" => return (&raw const OBJC_CLASS_MTLSTAGEINPUTOUTPUTDESCRIPTOR) as *const c_void,
        "MTLStencilDescriptor" => return (&raw const OBJC_CLASS_MTLSTENCILDESCRIPTOR) as *const c_void,
        "MTLTextureDescriptor" => return (&raw const OBJC_CLASS_MTLTEXTUREDESCRIPTOR) as *const c_void,
        "MTLVertexDescriptor" => return (&raw const OBJC_CLASS_MTLVERTEXDESCRIPTOR) as *const c_void,
        _ => {}
    }
    if let Some(p) = crate::objc_extra::lookup_extra_class(s.as_ref()) {
        return p;
    }
    let registered = CLASSES.lock().get(s.as_ref()).copied();
    if let Some(p) = registered {
        return p as *const c_void;
    }
    let guest = lookup_guest_class(s.as_ref());
    if !guest.is_null() {
        return guest;
    }
    crate::stubs::lookup_or_materialize_sdk_class(s.as_ref())
        .map(|(cls_ptr, _)| cls_ptr as *const c_void)
        .unwrap_or(core::ptr::null())
}



pub extern "C" fn class_get_superclass(cls: *const ObjcClass) -> *const ObjcClass {
    if cls.is_null() {
        core::ptr::null()
    } else {
        unsafe { (*cls).superclass }
    }
}

pub extern "C" fn object_get_class(obj: *const *const ObjcClass) -> *const ObjcClass {
    if obj.is_null() {
        core::ptr::null()
    } else {
        unsafe { *obj }
    }
}

pub extern "C" fn object_get_class_name(obj: *const *const ObjcClass) -> *const c_char {
    let obj_addr = obj as usize;
    if obj_addr < 0x10000 || obj_addr >= 0x0000_7fff_ffff_ffff || (obj_addr & 7) != 0 {
        return c"TaggedOrNil".as_ptr();
    }
    let cls = object_get_class(obj);
    let cls_addr = cls as usize;
    if cls_addr < 0x10000 || cls_addr >= 0x0000_7fff_ffff_ffff || (cls_addr & 7) != 0 {
        return c"MachOObject".as_ptr();
    }
    // Only read `(*cls).name` on our own ObjcClass descriptors; real Mach-O objc2 classes
    // store `class_rw_t*` bits at offset 32, not a `const char*`.
    let magic = unsafe { (*cls).vtable as usize };
    if magic != OBJC_CLASS_MAGIC {
        return c"MachOObject".as_ptr();
    }
    let name = unsafe { (*cls).name };
    if name.is_null() {
        c"NSObject".as_ptr()
    } else {
        name
    }
}

pub(in crate::objc) fn objc_class_of(obj: *const c_void) -> *const c_void {
    if !is_valid_ptr(obj as usize) {
        return core::ptr::null();
    }
    let self_mc = unsafe { &*(obj as *const MachOObjcClass) };
    if self_mc.vtable as usize == OBJC_CLASS_MAGIC {
        return obj;
    }
    let cls = self_mc.isa;
    if is_valid_ptr(cls as usize) {
        let cls_mc = unsafe { &*cls };
        if cls_mc.vtable as usize != OBJC_CLASS_MAGIC {
            let ro_addr = cls_mc.data & !7usize;
            if is_valid_ptr(ro_addr) {
                let flags = unsafe { (*(ro_addr as *const MachOClassRo)).flags };
                if (flags & 1) != 0 {
                    // `cls` is a metaclass -> `obj` is already a class object (`+class` returns self)
                    return obj;
                }
            }
        }
        return cls as *const c_void;
    }
    core::ptr::null()
}

pub extern "C" fn objc_opt_class(obj: *const *const ObjcClass) -> *const ObjcClass {
    let cls = objc_class_of(obj as *const c_void) as *const ObjcClass;
    if !cls.is_null() {
        ensure_class_initialized(cls as *const c_void);
    }
    cls
}

pub extern "C" fn objc_opt_responds_to_selector(obj: *const c_void, sel: *const c_void) -> c_int {
    if !is_valid_ptr(obj as usize) || sel.is_null() {
        return 0;
    }
    if resolve_guest_macho_imp(obj as *mut c_void, sel as *const c_char) != 0 {
        return 1;
    }
    let sname = sel_str(sel as *const c_char);
    // Universal `<NSObject>` root protocol selectors supported on every valid ObjC receiver.
    if matches!(
        sname,
        "class"
            | "superclass"
            | "self"
            | "isEqual:"
            | "hash"
            | "isKindOfClass:"
            | "isMemberOfClass:"
            | "conformsToProtocol:"
            | "respondsToSelector:"
            | "performSelector:"
            | "performSelector:withObject:"
            | "performSelector:withObject:withObject:"
            | "description"
            | "debugDescription"
            | "retain"
            | "release"
            | "autorelease"
            | "retainCount"
            | "zone"
            | "isProxy"
            | "methodSignatureForSelector:"
            | "doesNotRecognizeSelector:"
    ) {
        return 1;
    }
    if crate::objc::webkit::responds_to_selector(obj, sname) {
        return 1;
    }
    if matches!(
        sname,
        "setWantsBestResolutionOpenGLSurface:"
            | "wantsBestResolutionOpenGLSurface"
            | "addSubview:"
            | "addSubview:positioned:relativeTo:"
            | "removeFromSuperview"
            | "superview"
            | "subviews"
    ) && (obj == (&raw const OBJC_CLASS_NSVIEW) as *const c_void
        || objc_opt_is_kind_of_class(obj, (&raw const OBJC_CLASS_NSVIEW) as *const c_void) != 0)
    {
        return 1;
    }
    if matches!(
        sname,
        "initWithFormat:shareContext:"
            | "initWithCGLContextObj:"
            | "CGLContextObj"
            | "pixelFormat"
            | "setView:"
            | "view"
            | "clearDrawable"
            | "update"
            | "makeCurrentContext"
            | "clearCurrentContext"
            | "currentContext"
            | "flushBuffer"
            | "setValues:forParameter:"
            | "getValues:forParameter:"
    ) && is_nsgl_context_receiver(obj)
    {
        return 1;
    }
    if matches!(
        sname,
        "initWithAttributes:"
            | "initWithCGLPixelFormatObj:"
            | "CGLPixelFormatObj"
            | "getValues:forAttribute:forVirtualScreen:"
            | "numberOfVirtualScreens"
    ) && is_nsgl_pixfmt_receiver(obj)
    {
        return 1;
    }
    if matches!(
        sname,
        "distantFuture"
            | "distantPast"
            | "date"
            | "init"
            | "dateWithTimeIntervalSinceNow:"
            | "initWithTimeIntervalSinceNow:"
            | "dateWithTimeIntervalSinceReferenceDate:"
            | "initWithTimeIntervalSinceReferenceDate:"
            | "dateWithTimeIntervalSince1970:"
            | "initWithTimeIntervalSince1970:"
            | "dateWithTimeInterval:sinceDate:"
            | "initWithTimeInterval:sinceDate:"
            | "timeIntervalSinceNow"
            | "timeIntervalSinceReferenceDate"
            | "timeIntervalSince1970"
            | "timeIntervalSinceDate:"
            | "isEqualToDate:"
            | "compare:"
    ) && is_ns_date_receiver(obj)
    {
        return 1;
    }
    if matches!(
        sname,
        "mainRunLoop"
            | "currentRunLoop"
            | "getCFRunLoop"
            | "currentMode"
            | "runMode:beforeDate:"
            | "runUntilDate:"
            | "run"
            | "addTimer:forMode:"
            | "performBlock:"
            | "performInModes:block:"
            | "addPort:forMode:"
            | "removePort:forMode:"
    ) && is_ns_runloop_receiver(obj)
    {
        return 1;
    }
    0
}

pub extern "C" fn objc_opt_is_kind_of_class(obj: *const c_void, target_cls: *const c_void) -> c_int {
    if !is_valid_ptr(obj as usize) || !is_valid_ptr(target_cls as usize) {
        return 0;
    }
    let raw_isa = unsafe { *(obj as *const *const MachOObjcClass) };
    let mut cur = if is_valid_ptr(raw_isa as usize) {
        raw_isa
    } else {
        objc_class_of(obj as *mut c_void) as *const MachOObjcClass
    };
    for _ in 0..16 {
        if !is_valid_ptr(cur as usize) {
            break;
        }
        if cur as *const c_void == target_cls {
            return 1;
        }
        let next = unsafe { (*cur).superclass };
        if next == cur {
            break;
        }
        cur = next;
    }
    0
}

pub extern "C" fn objc_opt_new(cls: *const c_void) -> *mut c_void {
    let addr = cls as usize;
    if !is_valid_ptr(addr) || !is_objc_class(cls) {
        return core::ptr::null_mut();
    }
    if addr == (&raw const OBJC_CLASS_NSARRAY) as usize
        || addr == (&raw const OBJC_CLASS_NSMUTABLEARRAY) as usize
    {
        return cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null());
    }
    if addr == (&raw const OBJC_CLASS_NSDICTIONARY) as usize
        || addr == (&raw const crate::objc_extra::OBJC_CLASS_NSMUTABLEDICTIONARY) as usize
    {
        return cf::cf_dictionary_create_mutable(
            core::ptr::null(),
            0,
            core::ptr::null(),
            core::ptr::null(),
        );
    }
    if addr == (&raw const crate::objc_extra::OBJC_CLASS_NSSET) as usize
        || addr == (&raw const OBJC_CLASS_NSMUTABLESET) as usize
    {
        let obj = objc_alloc((&raw const OBJC_CLASS_NSMUTABLESET) as *mut c_void);
        if !obj.is_null() {
            MUTABLE_SETS.lock()
                .insert(obj as usize, Vec::new());
        }
        return obj;
    }
    if addr == (&raw const OBJC_CLASS_NSSTRING) as usize
        || addr == (&raw const OBJC_CLASS_NSMUTABLESTRING) as usize
    {
        return cf::create_cf_string_from_str("");
    }
    let inst = msg_send0(cls as *mut c_void, c"alloc");
    if inst.is_null() {
        return core::ptr::null_mut();
    }
    msg_send0(inst, c"init")
}

pub extern "C" fn objc_enumeration_mutation(_obj: *const c_void) {}

pub extern "C" fn objc_class_add_method(
    cls: *mut c_void,
    sel: *const c_char,
    imp: *const c_void,
    _types: *const c_char,
) -> u8 {
    if !cls.is_null() && !sel.is_null() && !imp.is_null() {
        let sname = sel_str(sel).to_string();
        DYNAMIC_METHODS.lock()
            .insert((cls as usize, sname), imp as usize);
    }
    1
}

struct ObjcMethodHandle {
    cls: usize,
    sel: String,
    original_imp: usize,
}

static OBJC_METHOD_HANDLES: std::sync::LazyLock<
    std::sync::Mutex<HashMap<(usize, String), usize>>,
> = std::sync::LazyLock::new(|| std::sync::Mutex::new(HashMap::new()));

pub extern "C" fn objc_class_get_instance_method(
    cls: *const c_void,
    sel: *const c_char,
) -> *mut c_void {
    if cls.is_null() || sel.is_null() {
        return core::ptr::null_mut();
    }
    let sname = sel_str(sel);
    if sname.is_empty() {
        return core::ptr::null_mut();
    }
    let imp = lookup_imp_from_class(cls as *const MachOObjcClass, sname);
    if imp == 0 {
        return core::ptr::null_mut();
    }
    let key = (cls as usize, sname.to_string());
    let mut map = OBJC_METHOD_HANDLES.lock().unwrap();
    if let Some(&ptr) = map.get(&key) {
        return ptr as *mut c_void;
    }
    let boxed = Box::into_raw(Box::new(ObjcMethodHandle {
        cls: cls as usize,
        sel: sname.to_string(),
        original_imp: imp,
    })) as usize;
    map.insert(key, boxed);
    boxed as *mut c_void
}

pub extern "C" fn objc_method_get_imp(m: *const c_void) -> *const c_void {
    if m.is_null() {
        return core::ptr::null();
    }
    let h = unsafe { &*(m as *const ObjcMethodHandle) };
    let imp = DYNAMIC_METHODS
        .lock()
        .get(&(h.cls, h.sel.clone()))
        .copied()
        .unwrap_or(h.original_imp);
    imp as *const c_void
}

pub extern "C" fn objc_method_set_imp(m: *mut c_void, imp: *const c_void) -> *const c_void {
    if m.is_null() {
        return core::ptr::null();
    }
    let h = unsafe { &*(m as *const ObjcMethodHandle) };
    let prev = objc_method_get_imp(m);
    DYNAMIC_METHODS
        .lock()
        .insert((h.cls, h.sel.clone()), imp as usize);
    prev
}

pub extern "C" fn objc_method_get_type_encoding(_m: *const c_void) -> *const c_char {
    c"v@:".as_ptr()
}

pub extern "C" fn objc_allocate_class_pair(
    superclass: *const ObjcClass,
    name: *const c_char,
    _extra: usize,
) -> *mut c_void {
    let resolved_super = if superclass.is_null() {
        &raw const OBJC_CLASS_NSOBJECT
    } else {
        superclass
    };
    let super_meta = unsafe {
        if is_valid_ptr(resolved_super as usize) && is_valid_ptr((*resolved_super).isa as usize) {
            (*resolved_super).isa
        } else {
            &raw const OBJC_METACLASS_NSOBJECT
        }
    };
    let cls_name = if !name.is_null() {
        let s = unsafe { CStr::from_ptr(name) }.to_string_lossy();
        CString::new(s.as_ref())
            .map(|c| c.into_raw() as *const c_char)
            .unwrap_or_else(|_| c"AnonymousClass".as_ptr())
    } else {
        c"AnonymousClass".as_ptr()
    };
    let meta = Box::into_raw(Box::new(ObjcClass {
        isa: &raw const OBJC_METACLASS_NSOBJECT,
        superclass: super_meta,
        cache: (&raw const OBJC_EMPTY_CACHE) as *const c_void,
        vtable: OBJC_CLASS_MAGIC as *const c_void,
        data: 0,
        name: cls_name,
    }));
    let cls = Box::into_raw(Box::new(ObjcClass {
        isa: meta,
        superclass: resolved_super,
        cache: (&raw const OBJC_EMPTY_CACHE) as *const c_void,
        vtable: OBJC_CLASS_MAGIC as *const c_void,
        data: 0,
        name: cls_name,
    }));
    cls as *mut c_void
}

pub extern "C" fn objc_register_class_pair(cls: *mut c_void) {
    if !is_valid_ptr(cls as usize) {
        return;
    }
    let name_ptr = unsafe { (*(cls as *const ObjcClass)).name };
    if name_ptr.is_null() {
        return;
    }
    if let Ok(name_str) = unsafe { CStr::from_ptr(name_ptr) }.to_str() {
        if !name_str.is_empty() {
            CLASSES.lock()
                .insert(name_str.to_string(), cls as usize);
        }
    }
}
