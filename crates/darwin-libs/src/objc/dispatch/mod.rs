mod bindings_controllers;
mod collections;
mod controls_tables;
mod documents_panels;
pub(in crate::objc) mod foundation_ext_real;
pub(in crate::objc) mod foundation_io;
mod graphics_views;
mod kvo_archiver;
mod menus_windows;
mod nsobject_events;
mod strings_values;
pub(in crate::objc) use strings_values::user_defaults_app_id;

use std::sync::LazyLock;

use crate::objc::*;

#[derive(Copy, Clone)]
pub(super) struct MsgArgs {
    pub self_obj: *mut c_void,
    pub sel: *const c_char,
    pub sname: &'static str,
    pub a1: *mut c_void,
    pub a2: usize,
    pub a3: usize,
    pub a4: usize,
    pub xmm0: f64,
    pub xmm1: f64,
    pub xmm2: f64,
    pub xmm3: f64,
    pub stack_rect: darwin_gui::coregraphics::CGRect,
}

type DomainDispatcher = fn(&MsgArgs, &mut bool) -> *mut c_void;

const DOMAIN_MODULES: &[(&str, &[&str], DomainDispatcher)] = &[
    ("bindings_controllers", bindings_controllers::SELECTORS, bindings_controllers::dispatch),
    ("collections", collections::SELECTORS, collections::dispatch),
    ("foundation_ext_real", foundation_ext_real::SELECTORS, foundation_ext_real::dispatch),
    ("foundation_io", foundation_io::SELECTORS, foundation_io::dispatch),
    ("kvo_archiver", kvo_archiver::SELECTORS, kvo_archiver::dispatch),
    ("strings_values", strings_values::SELECTORS, strings_values::dispatch),
    ("menus_windows", menus_windows::SELECTORS, menus_windows::dispatch),
    ("controls_tables", controls_tables::SELECTORS, controls_tables::dispatch),
    ("documents_panels", documents_panels::SELECTORS, documents_panels::dispatch),
    ("nsobject_events", nsobject_events::SELECTORS, nsobject_events::dispatch),
    ("graphics_views", graphics_views::SELECTORS, graphics_views::dispatch),
];

/// O(1) selector -> domain-dispatcher routing table across all 891 built-in selectors.
static SELECTOR_TABLE: LazyLock<HashMap<&'static str, DomainDispatcher>> = LazyLock::new(|| {
    let total: usize = DOMAIN_MODULES.iter().map(|(_, s, _)| s.len()).sum();
    let mut map = HashMap::with_capacity(total);
    for &(mod_name, selectors, handler) in DOMAIN_MODULES {
        for &sel in selectors {
            let prev = map.insert(sel, handler);
            assert!(
                prev.is_none(),
                "duplicate built-in ObjC selector '{sel}' registered in {mod_name}"
            );
        }
    }
    map
});

#[inline]
pub(in crate::objc) fn has_builtin_selector(sname: &str) -> bool {
    SELECTOR_TABLE.contains_key(sname) || crate::objc::webkit::has_webkit_selector(sname)
}

#[allow(clippy::too_many_arguments)]
pub extern "C" fn objc_msg_send_builtin(
    self_obj: *mut c_void,
    sel: *const c_char,
    a1: *mut c_void,
    a2: usize,
    a3: usize,
    a4: usize,
    xmm0: f64,
    xmm1: f64,
    xmm2: f64,
    xmm3: f64,
    stack_rect: darwin_gui::coregraphics::CGRect,
) -> *mut c_void {
    let ret = objc_msg_send_builtin_inner(
        self_obj, sel, a1, a2, a3, a4, xmm0, xmm1, xmm2, xmm3, stack_rect,
    );
    // Objects returned by non-owning built-in getters (e.g. `-[NSMenuItem submenu]`) are kept
    // alive by built-in state; a guest `objc_release` after `objc_retainAutoreleasedReturnValue`
    // must not zero `__weak` references to them. Ownership-transferring families are excluded.
    if !ret.is_null() && !sel.is_null() {
        let sname = sel_str(sel);
        let owning = sname.starts_with("init")
            || sname.starts_with("alloc")
            || sname.starts_with("new")
            || sname.starts_with("copy")
            || sname.starts_with("mutableCopy")
            || matches!(sname, "retain" | "autorelease" | "self");
        if !owning {
            mark_objc_escaped(ret as usize);
        }
    }
    ret
}

#[allow(clippy::too_many_arguments)]
fn objc_msg_send_builtin_inner(
    self_obj: *mut c_void,
    sel: *const c_char,
    a1: *mut c_void,
    a2: usize,
    a3: usize,
    a4: usize,
    xmm0: f64,
    xmm1: f64,
    xmm2: f64,
    xmm3: f64,
    stack_rect: darwin_gui::coregraphics::CGRect,
) -> *mut c_void {
    if self_obj.is_null() || sel.is_null() {
        return core::ptr::null_mut();
    }
    // Guest objects handed to built-in AppKit/Foundation code may be retained by built-in state
    // that does not participate in retain/release; never treat them as deallocated.
    mark_objc_escaped(a1 as usize);
    mark_objc_escaped(a2);
    mark_objc_escaped(a3);
    mark_objc_escaped(a4);
    if let Some((um_ptr, target_ptr)) = UNDO_PROXIES.lock().remove(&(self_obj as usize)) {
        let mut g = UNDO_MANAGERS.lock();
        let st = g.entry(um_ptr).or_default();
        let act = UndoAction {
            target: target_ptr,
            selector: sel as usize,
            arg: a1 as usize,
            name: st.pending_name.clone(),
        };
        if st.undoing {
            st.redo_stack.push(act);
        } else {
            st.undo_stack.push(act);
            if !st.redoing {
                st.redo_stack.clear();
            }
        }
        return core::ptr::null_mut();
    }
    let sname = sel_str(sel);
    if trace_objc() {
        let cname = unsafe {
            CStr::from_ptr(object_get_class_name(self_obj as *const *const ObjcClass))
        }
        .to_str()
        .unwrap_or("?");
        eprintln!(
            "[macrun-objc] [{cname} {sname}] (self=0x{:x} a1=0x{:x})",
            self_obj as usize, a1 as usize
        );
    }
    if let Some(res) = crate::avfoundation::try_dispatch_selector(self_obj, sname, a1, a2, a3) {
        return res;
    }
    if let Some(res) =
        crate::objc::webkit::try_dispatch_selector(self_obj, sname, a1, a2, a3, a4, xmm0, stack_rect)
    {
        return res;
    }
    if let Some(&handler) = SELECTOR_TABLE.get(sname) {
        let args = MsgArgs {
            self_obj,
            sel,
            sname,
            a1,
            a2,
            a3,
            a4,
            xmm0,
            xmm1,
            xmm2,
            xmm3,
            stack_rect,
        };
        let mut handled = true;
        let res = handler(&args, &mut handled);
        if handled {
            return res;
        }
    }
    // Objective-C fast forwarding (`forwardingTargetForSelector:`) and full forwarding (`forwardInvocation:`)
    if !self_obj.is_null()
        && is_valid_ptr(self_obj as usize)
        && !matches!(
            sname,
            "forwardingTargetForSelector:"
                | "methodSignatureForSelector:"
                | "forwardInvocation:"
                | "dealloc"
                | "retain"
                | "release"
                | "autorelease"
                | "respondsToSelector:"
        )
    {
        let fts_sel = sel_register_name(c"forwardingTargetForSelector:".as_ptr());
        let fts_imp = resolve_macho_imp(self_obj, fts_sel);
        if fts_imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, *const c_char) -> *mut c_void =
                unsafe { core::mem::transmute(fts_imp) };
            let target = f(self_obj, fts_sel, sel);
            if !target.is_null() && target != self_obj && is_valid_ptr(target as usize) {
                let timp = resolve_macho_imp(target, sel);
                if timp != 0 {
                    let tf: extern "C" fn(
                        *mut c_void,
                        *const c_char,
                        *mut c_void,
                        usize,
                        usize,
                        usize,
                    ) -> *mut c_void = unsafe { core::mem::transmute(timp) };
                    return tf(target, sel, a1, a2, a3, a4);
                }
            }
        }
        let ms_sel = sel_register_name(c"methodSignatureForSelector:".as_ptr());
        let ms_imp = resolve_macho_imp(self_obj, ms_sel);
        if ms_imp != 0 {
            let mf: extern "C" fn(*mut c_void, *const c_char, *const c_char) -> *mut c_void =
                unsafe { core::mem::transmute(ms_imp) };
            let sig = mf(self_obj, ms_sel, sel);
            if !sig.is_null() {
                let fi_sel = sel_register_name(c"forwardInvocation:".as_ptr());
                let fi_imp = resolve_macho_imp(self_obj, fi_sel);
                if fi_imp != 0 {
                    let inv = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
                    if !inv.is_null() {
                        nsobject_events::NS_INVOCATIONS.lock().insert(
                            inv as usize,
                            nsobject_events::NsInvocationState {
                                selector: sel as usize,
                                args: [a1 as usize, a2, a3, a4],
                                ret: 0,
                            },
                        );
                        let ff: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                            unsafe { core::mem::transmute(fi_imp) };
                        ff(self_obj, fi_sel, inv);
                        let ret = nsobject_events::NS_INVOCATIONS
                            .lock()
                            .remove(&(inv as usize))
                            .map(|st| st.ret)
                            .unwrap_or(0);
                        return ret as *mut c_void;
                    }
                }
            }
        }
    }
    if trace_unknown_sel() {
        eprintln!(
            "[macrun-unknown-sel] -[{} {sname}] (self=0x{:x})",
            obj_class_label(self_obj),
            self_obj as usize
        );
    }
    core::ptr::null_mut()
}

#[cfg(test)]
mod dispatch_audit {
    use super::*;

    const DISPATCH_SOURCES: &[(&str, &[&str], &str)] = &[
        ("bindings_controllers", bindings_controllers::SELECTORS, include_str!("bindings_controllers.rs")),
        ("collections", collections::SELECTORS, include_str!("collections.rs")),
        ("foundation_io", foundation_io::SELECTORS, include_str!("foundation_io.rs")),
        ("kvo_archiver", kvo_archiver::SELECTORS, include_str!("kvo_archiver.rs")),
        ("strings_values", strings_values::SELECTORS, include_str!("strings_values.rs")),
        ("menus_windows", menus_windows::SELECTORS, include_str!("menus_windows.rs")),
        ("controls_tables", controls_tables::SELECTORS, include_str!("controls_tables.rs")),
        ("documents_panels", documents_panels::SELECTORS, include_str!("documents_panels.rs")),
        ("nsobject_events", nsobject_events::SELECTORS, include_str!("nsobject_events.rs")),
        ("graphics_views", graphics_views::SELECTORS, include_str!("graphics_views.rs")),
    ];

    fn strip_strings_and_comments(line: &str) -> String {
        let mut out = String::with_capacity(line.len());
        let bytes = line.as_bytes();
        let mut i = 0;
        let mut in_str = false;
        while i < bytes.len() {
            if !in_str && i + 1 < bytes.len() && bytes[i] == b'/' && bytes[i + 1] == b'/' {
                break;
            }
            if bytes[i] == b'"' {
                in_str = !in_str;
                i += 1;
                continue;
            }
            if in_str && bytes[i] == b'\\' {
                i += 2;
                continue;
            }
            if !in_str {
                out.push(bytes[i] as char);
            }
            i += 1;
        }
        out
    }

    fn parse_arm_selectors(src: &str) -> HashSet<String> {
        let mut out = HashSet::new();
        let mut in_match = false;
        let mut depth: i32 = 0;
        let mut collecting_lhs = true;
        let mut lhs_buf = String::new();

        for line in src.lines() {
            if line.trim() == "match sname {" {
                in_match = true;
                depth = 1;
                continue;
            }
            if !in_match {
                continue;
            }
            let trimmed = line.trim();
            let cleaned = strip_strings_and_comments(line);
            if depth == 1 && collecting_lhs {
                if !trimmed.is_empty() && !trimmed.starts_with("//") {
                    lhs_buf.push(' ');
                    lhs_buf.push_str(trimmed);
                    if let Some((lhs, rhs)) = lhs_buf.split_once("=>") {
                        let mut rest = lhs;
                        while let Some(q1) = rest.find('"') {
                            let after = &rest[q1 + 1..];
                            if let Some(q2) = after.find('"') {
                                out.insert(after[..q2].to_string());
                                rest = &after[q2 + 1..];
                            } else {
                                break;
                            }
                        }
                        let rhs_clean = strip_strings_and_comments(rhs);
                        let delta = rhs_clean.matches('{').count() as i32
                            - rhs_clean.matches('}').count() as i32;
                        collecting_lhs = delta == 0 && rhs_clean.trim_end().ends_with(',');
                        lhs_buf.clear();
                    }
                }
                depth += cleaned.matches('{').count() as i32 - cleaned.matches('}').count() as i32;
            } else {
                let prev = depth;
                depth += cleaned.matches('{').count() as i32 - cleaned.matches('}').count() as i32;
                if depth == 1 && (prev > 1 || cleaned.trim_end().ends_with(',')) {
                    collecting_lhs = true;
                }
            }
            if depth == 0 {
                break;
            }
        }
        out
    }

    /// Force initialization of `SELECTOR_TABLE` (which asserts zero cross-module duplicates)
    /// and verify via brace-aware parsing that every `match sname` arm in every dispatch file
    /// is listed in its module's `SELECTORS` slice (regardless of rustfmt indentation).
    #[test]
    fn no_cross_module_selector_shadowing() {
        assert!(SELECTOR_TABLE.len() >= 890);
        for &(mod_name, declared, src) in DISPATCH_SOURCES {
            let declared_set: HashSet<&str> = declared.iter().copied().collect();
            assert_eq!(
                declared_set.len(),
                declared.len(),
                "duplicate entry inside {mod_name}::SELECTORS"
            );
            let parsed = parse_arm_selectors(src);
            for sel in &parsed {
                assert!(
                    declared_set.contains(sel.as_str()),
                    "{mod_name}.rs handles selector '{sel}' in `match sname`, but it is missing from `{mod_name}::SELECTORS`"
                );
            }
            for &sel in &declared_set {
                assert!(
                    parsed.contains(sel),
                    "`{mod_name}::SELECTORS` lists '{sel}', which is not handled in `{mod_name}::dispatch`"
                );
            }
        }
    }
}
