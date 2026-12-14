use crate::objc::*;

#[derive(Clone, Default)]
pub(in crate::objc) struct OutlineRowDisplay {
    pub(in crate::objc) number: String,
    pub(in crate::objc) name: String,
    pub(in crate::objc) target: String,
    pub(in crate::objc) pre_wait: String,
    pub(in crate::objc) duration: String,
    pub(in crate::objc) post_wait: String,
    pub(in crate::objc) is_group: bool,
    pub(in crate::objc) q_type: String,
    pub(in crate::objc) notes: String,
    pub(in crate::objc) continue_mode: usize,
    pub(in crate::objc) armed: bool,
    pub(in crate::objc) flagged: bool,
    pub(in crate::objc) auto_load: bool,
    pub(in crate::objc) has_file_targets: bool,
}
pub(in crate::objc) static OUTLINE_ROW_ITEMS: crate::StateMap<usize, Vec<usize>> = crate::StateMap::new();
pub(in crate::objc) static OUTLINE_ROW_DISPLAY: crate::StateMap<usize, Vec<OutlineRowDisplay>> = crate::StateMap::new();
pub(in crate::objc) static OUTLINE_EXPANDED_ITEMS: crate::StateMap<usize, HashSet<usize>> = crate::StateMap::new();

thread_local! {
    pub(in crate::objc) static SELECT_ROW_DEPTH: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

pub(in crate::objc) fn format_cue_time(secs: f64) -> String {
    if !secs.is_finite() || secs <= 0.0 {
        return "00:00.00".to_string();
    }
    let mins = (secs / 60.0).floor() as u64;
    let rem = secs - (mins as f64) * 60.0;
    format!("{:02}:{:05.2}", mins, rem)
}

pub(in crate::objc) fn read_guest_string_prop(obj: usize, sel_cstr: &CStr) -> String {
    if obj == 0 || !is_valid_ptr(obj) {
        return String::new();
    }
    let sel = sel_register_name(sel_cstr.as_ptr());
    let imp = resolve_macho_imp(obj as *mut c_void, sel);
    if imp == 0 {
        return String::new();
    }
    let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void = unsafe { core::mem::transmute(imp) };
    let ret = f(obj as *mut c_void, sel);
    if ret.is_null() {
        return String::new();
    }
    cf::read_cf_string(ret as *const c_void).unwrap_or_default()
}

pub(in crate::objc) fn read_guest_f64_prop(obj: usize, sel_cstr: &CStr) -> f64 {
    if obj == 0 || !is_valid_ptr(obj) {
        return 0.0;
    }
    let sel = sel_register_name(sel_cstr.as_ptr());
    let imp = resolve_macho_imp(obj as *mut c_void, sel);
    if imp == 0 {
        return 0.0;
    }
    // QLab's Cue -preWait / -duration / -postWait / -currentDuration return `NSNumber *` (ObjC `@16@0:8`),
    // whereas -fileLengthInSeconds returns raw `double` (`d16@0:8`).
    let sname = sel_cstr.to_str().unwrap_or("");
    let returns_obj = matches!(sname, "duration" | "preWait" | "postWait" | "currentDuration");
    if returns_obj {
        let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
            unsafe { core::mem::transmute(imp) };
        let ret = f(obj as *mut c_void, sel);
        if ret.is_null() || !is_valid_ptr(ret as usize) {
            return 0.0;
        }
        let mut d: f64 = 0.0;
        if cf::cf_number_get_value(ret, 13, (&raw mut d) as *mut c_void) != 0 && d.is_finite() {
            return d;
        }
        let mut i: i64 = 0;
        if cf::cf_number_get_value(ret, 4, (&raw mut i) as *mut c_void) != 0 {
            return i as f64;
        }
        return 0.0;
    }
    let f: extern "C" fn(*mut c_void, *const c_char) -> f64 = unsafe { core::mem::transmute(imp) };
    let v = f(obj as *mut c_void, sel);
    if v.is_finite() { v } else { 0.0 }
}

pub(in crate::objc) fn resolve_cue_media_path(cue_ptr: usize) -> Option<String> {
    if cue_ptr == 0 || !is_valid_ptr(cue_ptr) {
        return None;
    }
    if let Some(p) = CUE_TARGET_PATHS.lock().get(&cue_ptr).cloned()
    {
        let norm = crate::video_player::normalize_host_media_path(&p);
        if !norm.is_empty() && std::path::Path::new(&norm).exists() {
            return Some(norm);
        }
    }
    let p1 = read_guest_string_prop(cue_ptr, c"fileTargetPath");
    if !p1.is_empty() {
        let host = crate::video_player::normalize_host_media_path(&p1);
        if !host.is_empty() && std::path::Path::new(&host).exists() {
            return Some(host);
        }
    }
    let ft_sel = sel_register_name(c"fileTarget".as_ptr());
    let ft_imp = resolve_macho_imp(cue_ptr as *mut c_void, ft_sel);
    if ft_imp != 0 {
        let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
            unsafe { core::mem::transmute(ft_imp) };
        let alias = f(cue_ptr as *mut c_void, ft_sel) as usize;
        if alias != 0 && is_valid_ptr(alias) {
            let p2 = read_guest_string_prop(alias, c"lastKnownFullPath");
            if !p2.is_empty() {
                let host = crate::video_player::normalize_host_media_path(&p2);
                if !host.is_empty() && std::path::Path::new(&host).exists() {
                    return Some(host);
                }
            }
        }
    }
    None
}

pub(in crate::objc) fn read_guest_nsnumber_f64(obj: usize, sel_cstr: &CStr) -> Option<f64> {
    if obj == 0 || !is_valid_ptr(obj) {
        return None;
    }
    let sel = sel_register_name(sel_cstr.as_ptr());
    let imp = resolve_macho_imp(obj as *mut c_void, sel);
    if imp == 0 {
        return None;
    }
    let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
        unsafe { core::mem::transmute(imp) };
    let num = f(obj as *mut c_void, sel);
    read_ns_number_f64(num)
}

pub(in crate::objc) fn read_guest_nsnumber_bool(obj: usize, sel_cstr: &CStr) -> Option<bool> {
    read_guest_nsnumber_f64(obj, sel_cstr).map(|v| v != 0.0)
}

pub(in crate::objc) fn read_guest_obj_prop(obj: usize, sel_cstr: &CStr) -> usize {
    if obj == 0 || !is_valid_ptr(obj) {
        return 0;
    }
    let sel = sel_register_name(sel_cstr.as_ptr());
    let imp = resolve_macho_imp(obj as *mut c_void, sel);
    if imp == 0 {
        return 0;
    }
    let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
        unsafe { core::mem::transmute(imp) };
    f(obj as *mut c_void, sel) as usize
}

pub(in crate::objc) fn strip_qlab_audio_device_suffix(title: &str) -> &str {
    let mut s = title.trim();
    if let Some(base) = s.strip_suffix(" - (disconnected)") {
        s = base.trim();
    }
    if let Some(idx) = s.rfind(" - (") {
        let tail = &s[idx + 4..];
        if tail.ends_with(" Out)") || tail.ends_with(" In)") {
            s = s[..idx].trim();
        }
    }
    s
}

pub(in crate::objc) fn match_host_audio_sink_in(
    title: &str,
    devs: &[crate::host_bridges::HostAudioDevice],
) -> Option<String> {
    let clean = strip_qlab_audio_device_suffix(title);
    if clean.is_empty() {
        return None;
    }
    if let Some(dev) = devs
        .iter()
        .find(|d| d.output_channels > 0 && (d.description == clean || d.node_name == clean))
    {
        return Some(dev.node_name.clone());
    }
    devs.iter()
        .filter(|d| {
            d.output_channels > 0
                && !d.description.is_empty()
                && (clean.contains(&d.description) || d.description.contains(clean))
        })
        .max_by_key(|d| d.description.len())
        .map(|d| d.node_name.clone())
}

pub(in crate::objc) fn match_host_audio_sink(title: &str) -> Option<String> {
    let devs = crate::host_bridges::enumerate_host_audio_devices();
    match_host_audio_sink_in(title, &devs)
}

pub(in crate::objc) fn resolve_cue_audio_sink(cue_ptr: usize) -> Option<String> {
    let patch = read_guest_obj_prop(cue_ptr, c"audioOutputPatch");
    if patch == 0 || !is_valid_ptr(patch) {
        return None;
    }
    // Returning None for `useSystemDevice` lets `video_player::selected_audio_sink()`
    // (or PipeWire's default sink when unset) take effect instead of shadowing it.
    if read_guest_nsnumber_bool(patch, c"useSystemDevice") == Some(true) {
        return None;
    }
    let desc = read_guest_obj_prop(patch, c"deviceDescription");
    if desc != 0 && is_valid_ptr(desc) {
        let name = read_guest_string_prop(desc, c"deviceName");
        if !name.is_empty() {
            if let Some(node) = match_host_audio_sink(&name) {
                return Some(node);
            }
        }
    }
    None
}

pub(in crate::objc) fn trigger_selected_cue_media_playback() {
    let Some((live_tv, rows)) = active_cue_list_outline() else {
        return;
    };
    let cue_ptr = active_selected_cue_ptr(live_tv);
    if cue_ptr == 0 {
        return;
    }
    let cls_name = obj_class_label(cue_ptr as *mut c_void);
    if cls_name == "FadeCue" {
        let target_ptr = read_guest_obj_prop(cue_ptr, c"cueTarget");
        let dur = read_guest_nsnumber_f64(cue_ptr, c"duration")
            .unwrap_or(5.0)
            .clamp(0.05, 600.0) as f32;
        let stop_when_done = read_guest_nsnumber_bool(cue_ptr, c"stopTargetWhenDone").unwrap_or(false);
        let do_op = read_guest_nsnumber_bool(cue_ptr, c"doOpacity").unwrap_or(false);
        let do_tr = read_guest_nsnumber_bool(cue_ptr, c"doTranslation").unwrap_or(false);
        let do_sc = read_guest_nsnumber_bool(cue_ptr, c"doScale").unwrap_or(false);
        let do_rot = read_guest_nsnumber_bool(cue_ptr, c"doRotation").unwrap_or(false);
        let fade = crate::video_player::FadeCueSpec {
            duration_secs: dur,
            stop_target_when_done: stop_when_done,
            target_opacity: if do_op {
                read_guest_nsnumber_f64(cue_ptr, c"opacity").map(|v| v as f32)
            } else if stop_when_done {
                Some(0.0)
            } else {
                None
            },
            target_tx: if do_tr {
                read_guest_nsnumber_f64(cue_ptr, c"translationX").map(|v| v as f32)
            } else {
                None
            },
            target_ty: if do_tr {
                read_guest_nsnumber_f64(cue_ptr, c"translationY").map(|v| v as f32)
            } else {
                None
            },
            target_sx: if do_sc {
                read_guest_nsnumber_f64(cue_ptr, c"scaleX").map(|v| v as f32)
            } else {
                None
            },
            target_sy: if do_sc {
                read_guest_nsnumber_f64(cue_ptr, c"scaleY").map(|v| v as f32)
            } else {
                None
            },
            target_rot_deg: if do_rot {
                read_guest_nsnumber_f64(cue_ptr, c"rotation").map(|v| v as f32)
            } else {
                None
            },
            target_volume_gain: if stop_when_done { Some(0.0) } else { None },
        };
        let _ = crate::video_player::start_fade_cue(target_ptr, fade);
        return;
    }

    let Some(path) = resolve_cue_media_path(cue_ptr) else {
        return;
    };
    let sr = TABLE_SELECTED_ROW.lock().get(&live_tv).copied()
        .unwrap_or(0)
        .max(0) as usize;
    let title = rows
        .get(sr)
        .map(|r| r.name.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            std::path::Path::new(&path)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("Video")
                .to_string()
        });
    let start_secs = read_guest_nsnumber_f64(cue_ptr, c"startTime")
        .filter(|v| v.is_finite() && *v >= 0.0)
        .unwrap_or(0.0);
    let end_secs = read_guest_nsnumber_f64(cue_ptr, c"endTime")
        .filter(|v| v.is_finite() && *v > start_secs + 0.05);
    let play_count = read_guest_nsnumber_f64(cue_ptr, c"playCount")
        .filter(|v| v.is_finite() && *v >= 1.0)
        .map(|v| v.round() as u32)
        .unwrap_or(1);
    let infinite_loop = read_guest_nsnumber_bool(cue_ptr, c"infiniteLoop").unwrap_or(false);
    let opacity = read_guest_nsnumber_f64(cue_ptr, c"opacity")
        .filter(|v| v.is_finite())
        .map(|v| v as f32)
        .unwrap_or(1.0);
    let translation_x = read_guest_nsnumber_f64(cue_ptr, c"translationX")
        .filter(|v| v.is_finite())
        .map(|v| v as f32)
        .unwrap_or(0.0);
    let translation_y = read_guest_nsnumber_f64(cue_ptr, c"translationY")
        .filter(|v| v.is_finite())
        .map(|v| v as f32)
        .unwrap_or(0.0);
    let scale_x = read_guest_nsnumber_f64(cue_ptr, c"scaleX")
        .filter(|v| v.is_finite() && v.abs() > 1e-4)
        .map(|v| v as f32)
        .unwrap_or(1.0);
    let scale_y = read_guest_nsnumber_f64(cue_ptr, c"scaleY")
        .filter(|v| v.is_finite() && v.abs() > 1e-4)
        .map(|v| v as f32)
        .unwrap_or(1.0);
    let rotation_deg = read_guest_nsnumber_f64(cue_ptr, c"rotation")
        .filter(|v| v.is_finite())
        .map(|v| v as f32)
        .unwrap_or(0.0);
    let audio_sink = resolve_cue_audio_sink(cue_ptr);
    let spec = crate::video_player::CuePlaybackSpec {
        start_secs,
        end_secs,
        play_count,
        infinite_loop,
        opacity,
        translation_x,
        translation_y,
        scale_x,
        scale_y,
        rotation_deg,
        volume_gain: 1.0,
        audio_sink,
        display_id: None,
        audio_only: cls_name == "AudioCue",
    };
    let _ = crate::video_player::start_media_cue_with_spec(cue_ptr, &path, &title, spec);
}


pub(in crate::objc) fn is_cue_list_outline_view(tv: usize) -> bool {
    if tv == 0 || !is_valid_ptr(tv) {
        return false;
    }
    let sel = sel_register_name(c"cueForIndex:".as_ptr());
    resolve_macho_imp(tv as *mut c_void, sel) != 0
}

pub(in crate::objc) fn looks_like_qlab_toolbox_rows(rows: &[OutlineRowDisplay]) -> bool {
    rows.len() == 25
        && rows.first().is_some_and(|r| r.name.contains("Group Cue"))
        && rows.get(1).is_some_and(|r| r.name.contains("Audio Cue"))
        && rows.get(2).is_some_and(|r| r.name.contains("Mic Cue"))
}

pub(in crate::objc) fn looks_like_cue_lists_sidebar(rows: &[OutlineRowDisplay]) -> bool {
    !rows.is_empty()
        && rows.iter().all(|r| {
            r.q_type.eq_ignore_ascii_case("Cue List")
                || r.q_type.eq_ignore_ascii_case("Cue Cart")
                || r.name == "Main Cue List"
        })
}

pub(in crate::objc) fn active_cue_list_outline() -> Option<(usize, Vec<OutlineRowDisplay>)> {
    let entries: Vec<(usize, Vec<OutlineRowDisplay>)> = Some(OUTLINE_ROW_DISPLAY.with(|m| m.iter().map(|(&tv, rows)| (tv, rows.clone())).collect()))
        .unwrap_or_default();
    entries
        .into_iter()
        .filter(|(tv, rows)| {
            !rows.is_empty()
                && !looks_like_qlab_toolbox_rows(rows)
                && !looks_like_cue_lists_sidebar(rows)
                && is_cue_list_outline_view(*tv)
        })
        .max_by_key(|(_, rows)| rows.len())
}

pub(in crate::objc) fn any_cue_list_outline_tv() -> Option<(usize, usize)> {
    let entries: Vec<(usize, Vec<OutlineRowDisplay>)> = Some(OUTLINE_ROW_DISPLAY.with(|m| m.iter().map(|(&tv, rows)| (tv, rows.clone())).collect()))
        .unwrap_or_default();
    entries
        .into_iter()
        .filter(|(tv, rows)| {
            !looks_like_qlab_toolbox_rows(rows)
                && !looks_like_cue_lists_sidebar(rows)
                && is_cue_list_outline_view(*tv)
        })
        .max_by_key(|(_, rows)| rows.len())
        .map(|(tv, rows)| (tv, rows.len()))
}

/// Helper to fetch the currently selected cue row (if any) from the active `CueListOutlineView`.
pub(in crate::objc) fn active_selected_outline_row() -> Option<OutlineRowDisplay> {
    let (tv, rows) = active_cue_list_outline()?;
    let sr = TABLE_SELECTED_ROW.lock().get(&tv).copied()
        .unwrap_or((rows.len() - 1) as isize);
    rows.get(sr.max(0) as usize).or_else(|| rows.last()).cloned()
}


/// Populate `OUTLINE_ROW_ITEMS` and `OUTLINE_ROW_DISPLAY` from an `NSOutlineView`'s real dataSource.
pub(in crate::objc) fn reload_outline_view_rows(tv: usize) -> bool {
    if tv != 0 && is_valid_ptr(tv) {
        let cfi_sel = sel_register_name(c"cueForIndex:".as_ptr());
        let cfi_imp = resolve_macho_imp(tv as *mut c_void, cfi_sel);
        if cfi_imp != 0 {
            let cfi_fn: extern "C" fn(*mut c_void, *const c_char, isize) -> *mut c_void =
                unsafe { core::mem::transmute(cfi_imp) };
            let mut items = Vec::new();
            let mut rows = Vec::new();
            for i in 0..256isize {
                let item = cfi_fn(tv as *mut c_void, cfi_sel, i) as usize;
                if item == 0 || !is_valid_ptr(item) {
                    break;
                }
                items.push(item);
                let qnum = read_guest_string_prop(item, c"qNumber");
                let qname = {
                    let n = read_guest_string_prop(item, c"displayName");
                    if !n.is_empty() { n } else { read_guest_string_prop(item, c"listName") }
                };
                let qtype = {
                    let t = read_guest_string_prop(item, c"type");
                    if !t.is_empty() { t } else { read_guest_string_prop(item, c"qType") }
                };
                let pre_w = read_guest_f64_prop(item, c"preWait");
                let mut dur = read_guest_f64_prop(item, c"duration");
                if dur <= 0.0 {
                    dur = read_guest_f64_prop(item, c"fileLengthInSeconds");
                }
                if dur <= 0.0 {
                    if let Some(mpath) = resolve_cue_media_path(item) {
                        dur = crate::video_player::cached_media_duration(&mpath);
                    }
                }
                let post_w = read_guest_f64_prop(item, c"postWait");
                let qnotes = read_guest_string_prop(item, c"notes");
                let cmode = (msg_send0(item as *mut c_void, c"continueMode") as usize).min(2);
                let armed = (msg_send0(item as *mut c_void, c"armed") as usize & 0xff) != 0;
                let flagged = (msg_send0(item as *mut c_void, c"flagged") as usize & 0xff) != 0;
                let auto_load = (msg_send0(item as *mut c_void, c"autoLoad") as usize & 0xff) != 0;
                let hft_sel = sel_register_name(c"hasFileTargets".as_ptr());
                let hft_imp = resolve_macho_imp(item as *mut c_void, hft_sel);
                let has_file_targets = if hft_imp != 0 {
                    let f: extern "C" fn(*mut c_void, *const c_char) -> u8 =
                        unsafe { core::mem::transmute(hft_imp) };
                    f(item as *mut c_void, hft_sel) != 0
                } else {
                    matches!(qtype.as_str(), "Audio" | "Video" | "MIDI File")
                };
                let target_str = {
                    let t1 = read_guest_string_prop(item, c"fileTargetName");
                    if !t1.is_empty() {
                        t1
                    } else {
                        let t2 = read_guest_string_prop(item, c"lastKnownFileTargetName");
                        if !t2.is_empty() {
                            t2
                        } else {
                            let p = read_guest_string_prop(item, c"fileTargetPath");
                            std::path::Path::new(&p)
                                .file_name()
                                .and_then(|s| s.to_str())
                                .unwrap_or(&p)
                                .to_string()
                        }
                    }
                };
                rows.push(OutlineRowDisplay {
                    number: if qnum.is_empty() { format!("{}", i + 1) } else { qnum },
                    name: qname,
                    target: target_str,
                    pre_wait: format_cue_time(pre_w),
                    duration: format_cue_time(dur),
                    post_wait: format_cue_time(post_w),
                    is_group: qtype.eq_ignore_ascii_case("Group"),
                    q_type: qtype,
                    notes: qnotes,
                    continue_mode: cmode,
                    armed,
                    flagged,
                    auto_load,
                    has_file_targets,
                });
            }
            let count = items.len();
            if std::env::var_os("MACRUN_TRACE_OUTLINE").is_some() {
                eprintln!("[macrun-outline] CueListOutlineView tv=0x{tv:x} cueForIndex count={count}");
            }
            // Sync QLab's real selectedCue if available
            let sc_sel = sel_register_name(c"selectedCue".as_ptr());
            let sc_imp = resolve_macho_imp(tv as *mut c_void, sc_sel);
            if sc_imp != 0 {
                let sc_fn: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
                    unsafe { core::mem::transmute(sc_imp) };
                let sel_cue = sc_fn(tv as *mut c_void, sc_sel) as usize;
                if sel_cue != 0 {
                    if let Some(idx) = items.iter().position(|&it| it == sel_cue) {
                        TABLE_SELECTED_ROW.lock()
                            .insert(tv, idx as isize);
                    }
                }
            }
            TABLE_ROW_COUNT.lock()
                .insert(tv, count);
            OUTLINE_ROW_ITEMS.lock()
                .insert(tv, items);
            OUTLINE_ROW_DISPLAY.lock()
                .insert(tv, rows);
            return true;
        }
    }
    let ds = TABLE_DATASOURCES.lock().get(&tv).copied()
        .or_else(|| WINDOW_DELEGATES.lock().get(&tv).copied())
        .unwrap_or(0);
    if ds == 0 {
        return false;
    }
    let num_sel = sel_register_name(c"outlineView:numberOfChildrenOfItem:".as_ptr());
    let num_imp = resolve_macho_imp(ds as *mut c_void, num_sel);
    if num_imp == 0 {
        return false;
    }
    let nf: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> isize =
        unsafe { core::mem::transmute(num_imp) };
    let count = nf(ds as *mut c_void, num_sel, tv as *mut c_void, core::ptr::null_mut()).clamp(0, 256) as usize;
    if std::env::var_os("MACRUN_TRACE_OUTLINE").is_some() {
        let tcls = macho_class_name(unsafe { *(tv as *const *const ObjcClass) } as usize).unwrap_or("?");
        let dcls = macho_class_name(unsafe { *(ds as *const *const ObjcClass) } as usize).unwrap_or("?");
        eprintln!("[macrun-outline] reload tv=0x{tv:x}({tcls}) ds=0x{ds:x}({dcls}) root_count={count}");
    }
    let child_sel = sel_register_name(c"outlineView:child:ofItem:".as_ptr());
    let child_imp = resolve_macho_imp(ds as *mut c_void, child_sel);
    OUTLINE_ITEM_LEVELS.lock().retain(|&(t, _), _| t != tv);
    OUTLINE_ITEM_PARENTS.lock().retain(|&(t, _), _| t != tv);
    let expanded_set = OUTLINE_EXPANDED_ITEMS
        .lock()
        .get(&tv)
        .cloned()
        .unwrap_or_default();
    let mut items = Vec::with_capacity(count);
    let mut rows = Vec::with_capacity(count);
    if child_imp != 0 {
        let cf_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void, isize, *mut c_void) -> *mut c_void =
            unsafe { core::mem::transmute(child_imp) };
        let mut visited = HashSet::new();
        #[allow(clippy::too_many_arguments)]
        fn walk_outline_children(
            tv: usize,
            ds: usize,
            num_sel: *const c_char,
            nf: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> isize,
            child_sel: *const c_char,
            cf_fn: extern "C" fn(*mut c_void, *const c_char, *mut c_void, isize, *mut c_void) -> *mut c_void,
            parent_item: usize,
            level: isize,
            expanded_set: &HashSet<usize>,
            visited: &mut HashSet<usize>,
            items: &mut Vec<usize>,
            rows: &mut Vec<OutlineRowDisplay>,
        ) {
            if level > 16 || items.len() >= 512 {
                return;
            }
            let n = nf(
                ds as *mut c_void,
                num_sel,
                tv as *mut c_void,
                parent_item as *mut c_void,
            )
            .clamp(0, 256) as usize;
            for i in 0..n {
                if items.len() >= 512 {
                    break;
                }
                let item = cf_fn(
                    ds as *mut c_void,
                    child_sel,
                    tv as *mut c_void,
                    i as isize,
                    parent_item as *mut c_void,
                ) as usize;
                if item == 0 || !visited.insert(item) {
                    continue;
                }
                items.push(item);
                OUTLINE_ITEM_LEVELS.lock().insert((tv, item), level);
                if parent_item != 0 {
                    OUTLINE_ITEM_PARENTS.lock().insert((tv, item), parent_item);
                }
                let qnum = read_guest_string_prop(item, c"qNumber");
                let qtype = {
                    let t = read_guest_string_prop(item, c"type");
                    if !t.is_empty() {
                        t
                    } else {
                        read_guest_string_prop(item, c"qType")
                    }
                };
                let mut qname = {
                    let n1 = read_guest_string_prop(item, c"displayName");
                    if !n1.is_empty() {
                        n1
                    } else {
                        let n2 = read_guest_string_prop(item, c"listName");
                        if !n2.is_empty() {
                            n2
                        } else {
                            let n3 = read_guest_string_prop(item, c"name");
                            if !n3.is_empty() {
                                n3
                            } else {
                                let n4 = read_guest_string_prop(item, c"title");
                                if !n4.is_empty() {
                                    n4
                                } else {
                                    qtype.clone()
                                }
                            }
                        }
                    }
                };
                if level > 0 && !qname.is_empty() {
                    let indent = "  ".repeat(level as usize);
                    qname = format!("{indent}{qname}");
                }
                let pre_w = read_guest_f64_prop(item, c"preWait");
                let dur = read_guest_f64_prop(item, c"duration");
                let post_w = read_guest_f64_prop(item, c"postWait");
                rows.push(OutlineRowDisplay {
                    number: if qnum.is_empty() {
                        format!("{}", items.len())
                    } else {
                        qnum
                    },
                    name: qname,
                    target: String::new(),
                    pre_wait: format_cue_time(pre_w),
                    duration: format_cue_time(dur),
                    post_wait: format_cue_time(post_w),
                    is_group: qtype.eq_ignore_ascii_case("Group"),
                    q_type: qtype,
                    notes: String::new(),
                    continue_mode: 0,
                    armed: true,
                    flagged: false,
                    auto_load: false,
                    has_file_targets: false,
                });
                if expanded_set.contains(&item) {
                    walk_outline_children(
                        tv,
                        ds,
                        num_sel,
                        nf,
                        child_sel,
                        cf_fn,
                        item,
                        level + 1,
                        expanded_set,
                        visited,
                        items,
                        rows,
                    );
                }
            }
        }
        walk_outline_children(
            tv,
            ds,
            num_sel,
            nf,
            child_sel,
            cf_fn,
            0,
            0,
            &expanded_set,
            &mut visited,
            &mut items,
            &mut rows,
        );
    }
    let total_rows = items.len();
    TABLE_ROW_COUNT.lock()
        .insert(tv, total_rows);
    OUTLINE_ROW_ITEMS.lock()
        .insert(tv, items.clone());
    let has_cue_props = rows.iter().any(|r| !r.q_type.is_empty());
    if !has_cue_props && !items.is_empty() {
        let del = WINDOW_DELEGATES.lock().get(&tv).copied()
            .filter(|&d| d != 0)
            .unwrap_or(ds);
        let vft_sel = sel_register_name(c"outlineView:viewForTableColumn:item:".as_ptr());
        let vft_imp = if del != 0 {
            resolve_macho_imp(del as *mut c_void, vft_sel)
        } else {
            0
        };
        let col_objs: Vec<usize> = TABLE_COLUMN_OBJS.lock().get(&tv)
            .map(|v| v.iter().map(|(p, _, _, _)| *p).collect())
            .unwrap_or_default();
        if vft_imp != 0 && !col_objs.is_empty() {
            let vf: extern "C" fn(
                *mut c_void,
                *const c_char,
                *mut c_void,
                *mut c_void,
                *mut c_void,
            ) -> *mut c_void = unsafe { core::mem::transmute(vft_imp) };
            let mut cell_rows: Vec<Vec<String>> = Vec::with_capacity(items.len());
            for &item in &items {
                let mut rcols = Vec::with_capacity(col_objs.len());
                for &cp in &col_objs {
                    let cell = vf(del as *mut c_void, vft_sel, tv as *mut c_void, cp as *mut c_void, item as *mut c_void);
                    let mut txt = String::new();
                    if !cell.is_null() {
                        let c_addr = cell as usize;
                        let tf = CELL_TEXT_FIELDS.lock().get(&c_addr).copied()
                            .unwrap_or(0);
                        if tf != 0 {
                            if let Some(t) = NIB_VIEW_META.lock().get(&tf).map(|m| m.title.clone()) {
                                txt = t;
                            }
                        }
                        if txt.is_empty() {
                            if let Some(t) = NIB_VIEW_META.lock().get(&c_addr).map(|m| m.title.clone()) {
                                txt = t;
                            }
                        }
                    }
                    rcols.push(txt);
                }
                cell_rows.push(rcols);
            }
            TABLE_CELL_ROWS.lock()
                .insert(tv, cell_rows);
        }
        OUTLINE_ROW_DISPLAY.lock()
            .insert(tv, Vec::new());
    } else {
        OUTLINE_ROW_DISPLAY.lock()
            .insert(tv, rows);
    }
    true
}

/// Draw crisp vector icons for QLab's 25 cue toolbar buttons (matching macOS QLab 5.6.5).
pub(in crate::objc) fn draw_cue_toolbar_icon(
    pixels: &mut [u8],
    w: usize,
    h: usize,
    cx: i32,
    cy: i32,
    col: [u8; 4],
    label: &str,
) -> bool {
    let px = |buf: &mut [u8], x: i32, y: i32| {
        fill_rect_bgra(buf, w, h, x, y, 1, 1, col);
    };
    let circle_outline = |buf: &mut [u8], ox: i32, oy: i32, r: i32| {
        let r2_hi = r * r + r;
        let r2_lo = (r - 1) * (r - 1);
        for dy in -r..=r {
            for dx in -r..=r {
                let d2 = dx * dx + dy * dy;
                if d2 <= r2_hi && d2 >= r2_lo {
                    px(buf, ox + dx, oy + dy);
                }
            }
        }
    };
    match label {
        "Group" => {
            // [ ] corner brackets
            fill_rect_bgra(pixels, w, h, cx - 6, cy - 5, 3, 1, col);
            fill_rect_bgra(pixels, w, h, cx - 6, cy - 5, 1, 3, col);
            fill_rect_bgra(pixels, w, h, cx + 4, cy - 5, 3, 1, col);
            fill_rect_bgra(pixels, w, h, cx + 6, cy - 5, 1, 3, col);
            fill_rect_bgra(pixels, w, h, cx - 6, cy + 5, 3, 1, col);
            fill_rect_bgra(pixels, w, h, cx - 6, cy + 3, 1, 3, col);
            fill_rect_bgra(pixels, w, h, cx + 4, cy + 5, 3, 1, col);
            fill_rect_bgra(pixels, w, h, cx + 6, cy + 3, 1, 3, col);
            true
        }
        "Audio" => {
            // Speaker cone + waves
            fill_rect_bgra(pixels, w, h, cx - 6, cy - 2, 3, 5, col);
            fill_rect_bgra(pixels, w, h, cx - 3, cy - 3, 1, 7, col);
            fill_rect_bgra(pixels, w, h, cx - 2, cy - 4, 1, 9, col);
            fill_rect_bgra(pixels, w, h, cx - 1, cy - 5, 1, 11, col);
            fill_rect_bgra(pixels, w, h, cx + 2, cy - 2, 1, 5, col);
            fill_rect_bgra(pixels, w, h, cx + 4, cy - 4, 1, 9, col);
            true
        }
        "Mic" => {
            // Microphone capsule + stand
            stroke_rect_bgra(pixels, w, h, cx - 2, cy - 6, 5, 7, col);
            fill_rect_bgra(pixels, w, h, cx - 4, cy - 1, 1, 3, col);
            fill_rect_bgra(pixels, w, h, cx + 4, cy - 1, 1, 3, col);
            fill_rect_bgra(pixels, w, h, cx - 3, cy + 2, 7, 1, col);
            fill_rect_bgra(pixels, w, h, cx, cy + 3, 1, 3, col);
            fill_rect_bgra(pixels, w, h, cx - 3, cy + 5, 7, 1, col);
            true
        }
        "Video" => {
            // Filmstrip frame
            stroke_rect_bgra(pixels, w, h, cx - 6, cy - 4, 13, 9, col);
            fill_rect_bgra(pixels, w, h, cx - 3, cy - 4, 1, 9, col);
            fill_rect_bgra(pixels, w, h, cx + 3, cy - 4, 1, 9, col);
            for sy in [-2, 0, 2] {
                fill_rect_bgra(pixels, w, h, cx - 5, cy + sy, 2, 1, col);
                fill_rect_bgra(pixels, w, h, cx + 4, cy + sy, 2, 1, col);
            }
            true
        }
        "Camera" => {
            // Video camera body + lens
            stroke_rect_bgra(pixels, w, h, cx - 6, cy - 4, 9, 9, col);
            fill_rect_bgra(pixels, w, h, cx + 3, cy - 1, 1, 3, col);
            fill_rect_bgra(pixels, w, h, cx + 4, cy - 2, 1, 5, col);
            fill_rect_bgra(pixels, w, h, cx + 5, cy - 3, 1, 7, col);
            true
        }
        "Text" => {
            // Serif T
            fill_rect_bgra(pixels, w, h, cx - 4, cy - 5, 9, 1, col);
            fill_rect_bgra(pixels, w, h, cx - 4, cy - 5, 1, 2, col);
            fill_rect_bgra(pixels, w, h, cx + 4, cy - 5, 1, 2, col);
            fill_rect_bgra(pixels, w, h, cx, cy - 5, 1, 11, col);
            fill_rect_bgra(pixels, w, h, cx - 2, cy + 5, 5, 1, col);
            true
        }
        "Light" => {
            // Lightbulb
            circle_outline(pixels, cx, cy - 2, 4);
            fill_rect_bgra(pixels, w, h, cx - 2, cy + 2, 5, 2, col);
            fill_rect_bgra(pixels, w, h, cx - 1, cy + 5, 3, 1, col);
            true
        }
        "Fade" => {
            // Two vertical fader sliders
            fill_rect_bgra(pixels, w, h, cx - 3, cy - 5, 1, 11, col);
            fill_rect_bgra(pixels, w, h, cx - 5, cy - 2, 5, 2, col);
            fill_rect_bgra(pixels, w, h, cx + 3, cy - 5, 1, 11, col);
            fill_rect_bgra(pixels, w, h, cx + 1, cy + 2, 5, 2, col);
            true
        }
        "Network" => {
            // 6-ray network star
            fill_rect_bgra(pixels, w, h, cx, cy - 5, 1, 11, col);
            fill_rect_bgra(pixels, w, h, cx - 5, cy, 11, 1, col);
            for d in -3..=3 {
                px(pixels, cx + d, cy + d);
                px(pixels, cx + d, cy - d);
            }
            true
        }
        "MIDI" => {
            // 5-pin MIDI DIN circle
            circle_outline(pixels, cx, cy, 5);
            for &(dx, dy) in &[(-2, -1), (0, -2), (2, -1), (-2, 1), (2, 1)] {
                px(pixels, cx + dx, cy + dy);
            }
            true
        }
        "MIDI File" => {
            // Musical eighth note
            fill_rect_bgra(pixels, w, h, cx - 3, cy + 2, 3, 3, col);
            fill_rect_bgra(pixels, w, h, cx + 2, cy + 1, 3, 3, col);
            fill_rect_bgra(pixels, w, h, cx - 1, cy - 4, 1, 7, col);
            fill_rect_bgra(pixels, w, h, cx + 4, cy - 5, 1, 7, col);
            fill_rect_bgra(pixels, w, h, cx - 1, cy - 5, 6, 2, col);
            true
        }
        "Timecode" => {
            // Clock
            circle_outline(pixels, cx, cy, 5);
            fill_rect_bgra(pixels, w, h, cx, cy - 3, 1, 4, col);
            fill_rect_bgra(pixels, w, h, cx, cy, 3, 1, col);
            true
        }
        "Start" => {
            circle_outline(pixels, cx, cy, 5);
            fill_rect_bgra(pixels, w, h, cx - 2, cy - 3, 1, 7, col);
            fill_rect_bgra(pixels, w, h, cx - 1, cy - 2, 1, 5, col);
            fill_rect_bgra(pixels, w, h, cx, cy - 1, 1, 3, col);
            px(pixels, cx + 1, cy);
            true
        }
        "Stop" => {
            circle_outline(pixels, cx, cy, 5);
            fill_rect_bgra(pixels, w, h, cx - 2, cy - 2, 5, 5, col);
            true
        }
        "Pause" => {
            circle_outline(pixels, cx, cy, 5);
            fill_rect_bgra(pixels, w, h, cx - 2, cy - 2, 1, 5, col);
            fill_rect_bgra(pixels, w, h, cx + 1, cy - 2, 1, 5, col);
            true
        }
        "Load" => {
            circle_outline(pixels, cx, cy, 5);
            fill_rect_bgra(pixels, w, h, cx, cy - 4, 4, 4, col);
            true
        }
        "Reset" => {
            circle_outline(pixels, cx, cy, 5);
            fill_rect_bgra(pixels, w, h, cx - 2, cy - 2, 1, 5, col);
            fill_rect_bgra(pixels, w, h, cx, cy - 1, 1, 3, col);
            fill_rect_bgra(pixels, w, h, cx + 1, cy - 2, 1, 5, col);
            true
        }
        "Devamp" => {
            circle_outline(pixels, cx, cy, 4);
            fill_rect_bgra(pixels, w, h, cx + 2, cy - 5, 3, 2, col);
            true
        }
        "GoTo" => {
            fill_rect_bgra(pixels, w, h, cx - 5, cy, 9, 1, col);
            px(pixels, cx + 2, cy - 2);
            px(pixels, cx + 3, cy - 1);
            px(pixels, cx + 4, cy);
            px(pixels, cx + 3, cy + 1);
            px(pixels, cx + 2, cy + 2);
            true
        }
        "Target" => {
            circle_outline(pixels, cx, cy, 5);
            fill_rect_bgra(pixels, w, h, cx - 1, cy - 1, 3, 3, col);
            true
        }
        "Arm" => {
            circle_outline(pixels, cx, cy + 1, 4);
            fill_rect_bgra(pixels, w, h, cx, cy - 5, 1, 5, col);
            true
        }
        "Disarm" => {
            circle_outline(pixels, cx, cy, 5);
            fill_rect_bgra(pixels, w, h, cx, cy - 3, 1, 6, col);
            true
        }
        "Wait" => {
            // Hourglass
            fill_rect_bgra(pixels, w, h, cx - 3, cy - 5, 7, 1, col);
            fill_rect_bgra(pixels, w, h, cx - 3, cy + 5, 7, 1, col);
            fill_rect_bgra(pixels, w, h, cx - 2, cy - 4, 5, 2, col);
            fill_rect_bgra(pixels, w, h, cx - 1, cy - 2, 3, 5, col);
            fill_rect_bgra(pixels, w, h, cx - 2, cy + 3, 5, 2, col);
            true
        }
        "Memo" => {
            // Speech bubble
            stroke_rect_bgra(pixels, w, h, cx - 5, cy - 4, 11, 7, col);
            fill_rect_bgra(pixels, w, h, cx - 3, cy - 1, 1, 1, col);
            fill_rect_bgra(pixels, w, h, cx, cy - 1, 1, 1, col);
            fill_rect_bgra(pixels, w, h, cx + 3, cy - 1, 1, 1, col);
            fill_rect_bgra(pixels, w, h, cx - 2, cy + 3, 2, 2, col);
            true
        }
        "Script" => {
            // 4-dot grid
            fill_rect_bgra(pixels, w, h, cx - 3, cy - 3, 2, 2, col);
            fill_rect_bgra(pixels, w, h, cx + 1, cy - 3, 2, 2, col);
            fill_rect_bgra(pixels, w, h, cx - 3, cy + 1, 2, 2, col);
            fill_rect_bgra(pixels, w, h, cx + 1, cy + 1, 2, 2, col);
            true
        }
        _ => false,
    }
}
