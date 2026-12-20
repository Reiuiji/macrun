use super::*;

// ============================================================================
// NSApplication bootstrap (`+sharedApplication`, `NSApplicationMain`, main nib, launch sequence)
// ============================================================================

pub(super) fn msg_send0(obj: *mut c_void, sel: &CStr) -> *mut c_void {
    let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    f(obj, sel_register_name(sel.as_ptr()))
}

pub(super) fn msg_send1(obj: *mut c_void, sel: *const c_char, arg: *mut c_void) -> *mut c_void {
    let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    f(obj, sel, arg)
}

pub(super) fn msg_send2(
    obj: *mut c_void,
    sel: *const c_char,
    arg1: *mut c_void,
    arg2: *mut c_void,
) -> *mut c_void {
    let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void, *mut c_void) -> *mut c_void =
        unsafe { core::mem::transmute(objc_msg_send as *const ()) };
    f(obj, sel, arg1, arg2)
}

pub(super) fn appkit_trace() -> bool {
    std::env::var_os("MACRUN_TRACE_APPKIT").is_some() || std::env::var_os("MACRUN_TRACE_OBJC").is_some()
}

/// `+[NSApplication sharedApplication]`: returns the existing `NSApp`, or creates it. When sent to a
/// guest subclass (`NSPrincipalClass`), a real instance of that subclass becomes `NSApp` so its
/// overrides (`-sendEvent:`, `-terminate:`, custom IBOutlets/ivars...) are honored.
pub(super) fn shared_application(cls: *mut c_void) -> *mut c_void {
    let existing = unsafe { *(&raw const DARWIN_NSAPP) };
    if !existing.is_null() {
        return existing;
    }
    let builtin = (&raw const OBJC_CLASS_NSAPPLICATION) as *const c_void;
    if is_objc_class(cls) && cls as *const c_void != builtin && class_inherits_from(cls, builtin) {
        let inst = objc_alloc(cls);
        if !inst.is_null() {
            // AppKit publishes NSApp from -[NSApplication init], before subclass init code runs.
            unsafe { DARWIN_NSAPP = inst };
            let init_sel = sel_register_name(c"init".as_ptr());
            let imp = resolve_macho_imp(inst, init_sel);
            if imp != 0 {
                let f: extern "C" fn(*mut c_void, *const c_char) -> *mut c_void =
                    unsafe { core::mem::transmute(imp) };
                let r = f(inst, init_sel);
                if !r.is_null() && r != inst {
                    unsafe { DARWIN_NSAPP = r };
                }
            }
            if appkit_trace() {
                eprintln!(
                    "[macrun-appkit] NSApp = <{} 0x{:x}>",
                    macho_class_name(cls as usize).unwrap_or("?"),
                    nsapp_ptr() as usize
                );
            }
            return nsapp_ptr();
        }
    }
    let app = (&raw const NSAPP_SINGLETON) as *mut c_void;
    unsafe { DARWIN_NSAPP = app };
    app
}

/// Deliver an `NSApplication` lifecycle callback to the app delegate and notification observers.
pub(super) fn notify_app_lifecycle(delegate_sel: &CStr, notification: &str) {
    let app = nsapp_ptr();
    let del = app_delegate();
    if del != 0 {
        let sel = sel_register_name(delegate_sel.as_ptr());
        let imp = resolve_macho_imp(del as *mut c_void, sel);
        if imp != 0 {
            let notif = NsNotificationObj {
                isa: &raw const OBJC_CLASS_NSNOTIFICATION,
                name: cf::create_cf_string_from_str(notification),
                object: app,
                user_info: core::ptr::null_mut(),
            };
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) =
                unsafe { core::mem::transmute(imp) };
            f(del as *mut c_void, sel, (&raw const notif) as *mut c_void);
        }
    }
    post_ns_notification(notification, app);
}

/// `-[NSApplication finishLaunching]` launch sequence (runs once).
pub(super) fn app_finish_launching() {
    if APP_LAUNCHED.swap(true, Ordering::AcqRel) {
        return;
    }
    if appkit_trace() {
        eprintln!("[macrun-appkit] finishLaunching (delegate=0x{:x})", app_delegate());
    }
    notify_app_lifecycle(
        c"applicationWillFinishLaunching:",
        "NSApplicationWillFinishLaunchingNotification",
    );
    notify_app_lifecycle(
        c"applicationDidFinishLaunching:",
        "NSApplicationDidFinishLaunchingNotification",
    );
    activate_app_if_needed();
    // Standard AppKit untitled document open if no visible window was opened during launch.
    let any_visible = Some(WINDOW_VISIBLE.with(|m| m.values().any(|&v| v)))
        .unwrap_or(false);
    if !any_visible {
        let app = nsapp_ptr();
        let del = app_delegate();
        let mut should_open = default_document_type_and_class().1.is_some();
        if del != 0 {
            let sel = sel_register_name(c"applicationShouldOpenUntitledFile:".as_ptr());
            let imp = resolve_macho_imp(del as *mut c_void, sel);
            if imp != 0 {
                let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> u8 =
                    unsafe { core::mem::transmute(imp) };
                should_open = f(del as *mut c_void, sel, app) != 0;
            }
        }
        if appkit_trace() {
            eprintln!("[macrun-appkit] finishLaunching: any_visible=false should_open={should_open}");
        }
        if should_open {
            let mut handled = false;
            if del != 0 {
                let sel = sel_register_name(c"applicationOpenUntitledFile:".as_ptr());
                let imp = resolve_macho_imp(del as *mut c_void, sel);
                if imp != 0 {
                    let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> u8 =
                        unsafe { core::mem::transmute(imp) };
                    handled = f(del as *mut c_void, sel, app) != 0;
                }
            }
            if appkit_trace() {
                eprintln!("[macrun-appkit] finishLaunching: applicationOpenUntitledFile handled={handled}");
            }
            if !handled {
                let dc = SHARED_DOC_CONTROLLER.load(Ordering::Acquire) as *mut c_void;
                if !dc.is_null() {
                    if appkit_trace() {
                        eprintln!("[macrun-appkit] opening untitled document via NSDocumentController 0x{:x}", dc as usize);
                    }
                    msg_send2(
                        dc,
                        sel_register_name(c"openUntitledDocumentAndDisplay:error:".as_ptr()),
                        1usize as *mut c_void,
                        core::ptr::null_mut(),
                    );
                }
            }
        }
    }
    // Drain immediate (afterDelay:0) coalesced UI updates before main loop starts.
    for _ in 0..4 {
        if pump_delayed_performs() == 0 {
            break;
        }
    }
    if std::env::var_os("MACRUN_TRACE_MENUS").is_some() {
        let mm = menubar::main_menu();
        for item in menubar::menu_items(mm) {
            let sub = menubar::item_submenu(item);
            let title = menubar::menu_title(sub);
            if title == "Cues" {
                notify_menu_will_open(sub);
            }
            let sub_items: Vec<String> = menubar::menu_items(sub)
                .into_iter()
                .map(|it| menubar::item_title(it))
                .collect();
            eprintln!("[macrun-menus] {title:?} ({} items): {:?}", sub_items.len(), &sub_items[..sub_items.len().min(10)]);
        }
    }
}

/// `applicationShouldTerminate:` / `applicationWillTerminate:` for `-terminate:` in NSApplicationMain mode.
/// Returns false when the delegate replied `NSTerminateCancel`.
pub(super) fn app_should_terminate() -> bool {
    let app = nsapp_ptr();
    let del = app_delegate();
    if del != 0 {
        let sel = sel_register_name(c"applicationShouldTerminate:".as_ptr());
        let imp = resolve_macho_imp(del as *mut c_void, sel);
        if imp != 0 {
            let f: extern "C" fn(*mut c_void, *const c_char, *mut c_void) -> usize =
                unsafe { core::mem::transmute(imp) };
            // NSTerminateCancel = 0, NSTerminateNow = 1, NSTerminateLater = 2 (treated as now).
            if f(del as *mut c_void, sel, app) == 0 {
                return false;
            }
        }
    }
    notify_app_lifecycle(c"applicationWillTerminate:", "NSApplicationWillTerminateNotification");
    true
}

/// Blocking `-[NSApplication run]` loop until `-stop:` or `-terminate:`.
pub(super) fn run_app_main_loop(app: *mut c_void) {
    APP_STOPPED.store(false, Ordering::Release);
    if !APP_LAUNCHED.load(Ordering::Acquire) {
        // Dispatch through objc_msgSend so guest `-finishLaunching` overrides run (they call super).
        msg_send0(app, c"finishLaunching");
        app_finish_launching();
    }
    APP_IS_RUNNING.store(true, Ordering::Release);
    while !APP_STOPPED.load(Ordering::Acquire) {
        let xcnt = pump_x11_events();
        let fired = cf::pump_main_runloop() + pump_delayed_performs();
        flush_dirty_layers();
        if xcnt == 0 && fired == 0 {
            cf::wait_main_runloop(0.016);
        }
    }
    APP_IS_RUNNING.store(false, Ordering::Release);
}

/// Wire one nib outlet: guest setter (`-setFoo:`), then ivar (`foo` / `_foo`), then built-in setters.
pub(super) fn connect_nib_outlet(src: *mut c_void, label: &str, dst: *mut c_void) -> bool {
    if label.is_empty() || src.is_null() {
        return false;
    }
    let mut chars = label.chars();
    let first = chars.next().map(|c| c.to_ascii_uppercase()).unwrap_or('_');
    let Ok(setter) = CString::new(format!("set{first}{}:", chars.as_str())) else {
        return false;
    };
    let sel = sel_register_name(setter.as_ptr());
    if resolve_macho_imp(src, sel) != 0 {
        msg_send1(src, sel, dst);
        return true;
    }
    let cls = unsafe { *(src as *const *const c_void) };
    let underscored = format!("_{label}");
    if let Some(off) = find_ivar_offset(cls, &[label, underscored.as_str()]) {
        if off >= core::mem::size_of::<usize>() && off < macho_instance_size(cls) {
            unsafe { *((src as usize + off) as *mut *mut c_void) = dst };
            if label == "dataSource" {
                TABLE_DATASOURCES.lock()
                    .insert(src as usize, dst as usize);
            } else if label == "delegate" {
                WINDOW_DELEGATES.lock()
                    .insert(src as usize, dst as usize);
            }
            return true;
        }
    }
    if matches!(
        label,
        "delegate"
            | "dataSource"
            | "menu"
            | "mainMenu"
            | "windowsMenu"
            | "servicesMenu"
            | "window"
            | "view"
            | "textField"
            | "imageView"
            | "content"
            | "initialFirstResponder"
    ) {
        msg_send1(src, sel, dst);
        return true;
    }
    false
}

pub(super) fn load_main_nib(
    resources: &std::path::Path,
    nib_name: &str,
    owner: *mut c_void,
) -> *mut c_void {
    load_main_nib_with_top_level(resources, nib_name, owner).0
}

pub(super) fn load_main_nib_with_top_level(
    resources: &std::path::Path,
    nib_name: &str,
    owner: *mut c_void,
) -> (*mut c_void, Vec<*mut c_void>) {
    let lang = std::env::var("LANG")
        .ok()
        .and_then(|l| l.split(['_', '.', '-']).next().map(str::to_string))
        .filter(|l| !l.is_empty() && l != "C" && l != "POSIX")
        .unwrap_or_else(|| "en".to_string());
    let path = crate::nib::locate_nib(resources, nib_name, &lang).or_else(|| {
        let fw_dir = main_bundle_root().join("Contents/Frameworks");
        let rd = std::fs::read_dir(&fw_dir).ok()?;
        for entry in rd.flatten() {
            let p = entry.path();
            if p.is_dir() && p.extension().and_then(|e| e.to_str()) == Some("framework") {
                let fw_res = bundle_resources_dir_for(&p);
                if let Some(found) = crate::nib::locate_nib(&fw_res, nib_name, &lang) {
                    return Some(found);
                }
            }
        }
        None
    });
    let Some(path) = path else {
        eprintln!(
            "[macrun] NSApplicationMain: main nib '{nib_name}' not found under {}",
            resources.display()
        );
        return (core::ptr::null_mut(), Vec::new());
    };
    let Ok(data) = std::fs::read(&path) else {
        eprintln!("[macrun] NSApplicationMain: cannot read {}", path.display());
        return (core::ptr::null_mut(), Vec::new());
    };
    if !crate::nib::NibArchive::is_nib_archive(&data) {
        eprintln!(
            "[macrun] NSApplicationMain: {} is a legacy NSKeyedArchiver nib (unsupported); continuing without it",
            path.display()
        );
        return (core::ptr::null_mut(), Vec::new());
    }
    instantiate_nib_archive_bytes_named(&data, owner, true, Some(&path.display().to_string()))
}

pub(in crate::objc) fn instantiate_nib_archive_bytes(
    data: &[u8],
    owner: *mut c_void,
    open_visible_windows: bool,
) -> (*mut c_void, Vec<*mut c_void>) {
    instantiate_nib_archive_bytes_named(data, owner, open_visible_windows, None)
}

fn instantiate_nib_archive_bytes_named(
    data: &[u8],
    owner: *mut c_void,
    open_visible_windows: bool,
    source_label: Option<&str>,
) -> (*mut c_void, Vec<*mut c_void>) {
    if !crate::nib::NibArchive::is_nib_archive(data) {
        return (core::ptr::null_mut(), Vec::new());
    }
    let nib = match crate::nib::NibArchive::parse(data) {
        Ok(n) => n,
        Err(e) => {
            if let Some(lbl) = source_label {
                eprintln!("[macrun] NSApplicationMain: failed to parse {lbl}: {e}");
            }
            return (core::ptr::null_mut(), Vec::new());
        }
    };
    let plan = nib.main_plan();
    let app = nsapp_ptr();
    let mut live: HashMap<usize, *mut c_void> = HashMap::new();
    let mut created: Vec<*mut c_void> = Vec::new();
    let mut visible_wins: Vec<*mut c_void> = Vec::new();
    let mut win_count = 0usize;
    let mut menu_count = 0usize;
    for (idx, role) in &plan.roles {
        match role {
            crate::nib::NibRole::Owner => {
                live.insert(*idx, owner);
            }
            crate::nib::NibRole::Application => {
                live.insert(*idx, app);
            }
            crate::nib::NibRole::FirstResponder => {}
            crate::nib::NibRole::Custom(cls_name) => {
                let Ok(c) = CString::new(cls_name.as_str()) else {
                    continue;
                };
                let cls = objc_look_up_class(c.as_ptr()) as *mut c_void;
                // Built-in placeholders (NSFontManager, ...) are served by their singletons.
                if !is_valid_ptr(cls as usize)
                    || unsafe { (*(cls as *const MachOObjcClass)).vtable } as usize == OBJC_CLASS_MAGIC
                {
                    if appkit_trace() {
                        eprintln!("[macrun-appkit] nib: skipping custom object of class {cls_name}");
                    }
                    continue;
                }
                let obj = msg_send0(msg_send0(cls, c"alloc"), c"init");
                if !obj.is_null() {
                    if cls_name.contains("DocumentController")
                        && SHARED_DOC_CONTROLLER.load(Ordering::Acquire) == 0
                    {
                        SHARED_DOC_CONTROLLER.store(obj as usize, Ordering::Release);
                    }
                    live.insert(*idx, obj);
                    created.push(obj);
                }
            }
            crate::nib::NibRole::Window(spec) => {
                let cls = CString::new(spec.class_name.as_str())
                    .ok()
                    .map(|c| objc_look_up_class(c.as_ptr()) as *mut c_void)
                    .filter(|p| !p.is_null())
                    .unwrap_or_else(|| (&raw const OBJC_CLASS_NSWINDOW) as *mut c_void);
                let raw_win = objc_alloc(cls);
                if !raw_win.is_null() {
                    let rect = darwin_gui::coregraphics::CGRect {
                        origin: darwin_gui::coregraphics::CGPoint {
                            x: spec.x,
                            y: spec.y,
                        },
                        size: darwin_gui::coregraphics::CGSize {
                            width: spec.width,
                            height: spec.height,
                        },
                    };
                    let init_fn: extern "C" fn(
                        *mut c_void,
                        *const c_char,
                        darwin_gui::coregraphics::CGRect,
                        usize,
                        usize,
                        u8,
                    ) -> *mut c_void = unsafe { core::mem::transmute(objc_msg_send as *const ()) };
                    let win = init_fn(
                        raw_win,
                        sel_register_name(c"initWithContentRect:styleMask:backing:defer:".as_ptr()),
                        rect,
                        spec.style_mask,
                        2,
                        1,
                    );
                    if !win.is_null() {
                        let cf_title = cf::create_cf_string_from_str(&spec.title);
                        msg_send1(win, sel_register_name(c"setTitle:".as_ptr()), cf_title);
                        live.insert(*idx, win);
                        created.push(win);
                        win_count += 1;
                        if spec.visible_at_launch {
                            visible_wins.push(win);
                        }
                    }
                }
            }
            crate::nib::NibRole::Menu(spec) => {
                let menu = objc_alloc((&raw const OBJC_CLASS_NSMENU) as *mut c_void);
                if !menu.is_null() {
                    menubar::register_menu(menu as usize, &spec.title);
                    live.insert(*idx, menu);
                    menu_count += 1;
                }
            }
            crate::nib::NibRole::MenuItem(spec) => {
                let item = objc_alloc((&raw const OBJC_CLASS_NSMENUITEM) as *mut c_void);
                if !item.is_null() {
                    if spec.is_separator {
                        menubar::register_menu_item(item as usize, true);
                    } else {
                        menubar::init_menu_item(item as usize, &spec.title, 0, &spec.key_equiv);
                    }
                    live.insert(*idx, item);
                }
            }
            crate::nib::NibRole::View(spec) => {
                let cls = CString::new(spec.class_name.as_str())
                    .ok()
                    .map(|c| objc_look_up_class(c.as_ptr()) as *mut c_void)
                    .filter(|p| !p.is_null())
                    .unwrap_or_else(|| match spec.kind {
                        crate::nib::NibViewKind::Button => (&raw const OBJC_CLASS_NSBUTTON) as *mut c_void,
                        crate::nib::NibViewKind::Label | crate::nib::NibViewKind::TextField => {
                            (&raw const OBJC_CLASS_NSTEXTFIELD) as *mut c_void
                        }
                        _ => (&raw const OBJC_CLASS_NSVIEW) as *mut c_void,
                    });
                let view = objc_alloc(cls);
                if !view.is_null() {
                    if !spec.identifier.is_empty() {
                        VIEW_IDENTIFIERS
                            .lock()
                            .insert(view as usize, spec.identifier.clone());
                    }
                    for (cell_id, nib_bytes) in &spec.reusable_view_nibs {
                        TABLE_REGISTERED_NIBS
                            .lock()
                            .insert((view as usize, cell_id.clone()), nib_bytes.clone());
                    }
                    live.insert(*idx, view);
                }
            }
            crate::nib::NibRole::Controller(cspec) => {
                if cspec.shared_defaults || cspec.class_name == "NSUserDefaultsController" {
                    let udc = shared_user_defaults_controller();
                    if !udc.is_null() {
                        live.insert(*idx, udc);
                    }
                } else {
                    let cls = CString::new(cspec.class_name.as_str())
                        .ok()
                        .map(|c| objc_look_up_class(c.as_ptr()) as *mut c_void)
                        .filter(|p| !p.is_null())
                        .unwrap_or_else(|| {
                            (&raw const crate::objc_extra::OBJC_CLASS_NSOBJECTCONTROLLER)
                                as *mut c_void
                        });
                    let ctrl = objc_alloc_init(cls);
                    if !ctrl.is_null() {
                        let kind = match cspec.class_name.as_str() {
                            s if s.contains("ArrayController") => ControllerKind::Array,
                            s if s.contains("TreeController") => ControllerKind::Tree,
                            _ => ControllerKind::Object,
                        };
                        let _ = init_controller_instance(
                            ctrl as usize,
                            kind,
                            cspec.editable,
                            cspec.avoids_empty_selection,
                        );
                        live.insert(*idx, ctrl);
                        created.push(ctrl);
                    }
                }
            }
        }
    }

    // Wire NSMenu -> NSMenuItem hierarchy and NSMenuItem -> submenu links.
    for (idx, role) in &plan.roles {
        match role {
            crate::nib::NibRole::Menu(spec) => {
                if let Some(&menu_ptr) = live.get(idx) {
                    for item_idx in &spec.item_indices {
                        if let Some(&item_ptr) = live.get(item_idx) {
                            menubar::menu_insert_item(menu_ptr as usize, item_ptr as usize, None);
                        }
                    }
                }
            }
            crate::nib::NibRole::MenuItem(spec) => {
                if let (Some(&item_ptr), Some(sub_idx)) = (live.get(idx), spec.submenu_idx) {
                    if let Some(&sub_ptr) = live.get(&sub_idx) {
                        menubar::set_item_submenu(item_ptr as usize, sub_ptr as usize);
                    }
                }
            }
            _ => {}
        }
    }

    // Wire NSNibControlConnector actions onto menu items and buttons.
    let mut actions_wired = 0usize;
    let mut view_actions: HashMap<usize, (usize, usize)> = HashMap::new();
    for act in &plan.actions {
        if let Some(&src) = live.get(&act.source) {
            if let Ok(cs) = CString::new(act.selector.as_str()) {
                let sel = sel_register_name(cs.as_ptr()) as usize;
                let tgt = act
                    .target
                    .and_then(|t_idx| live.get(&t_idx).copied())
                    .map(|p| p as usize)
                    .unwrap_or(0);
                if is_ns_menu_item(src) {
                    menubar::set_item_action(src as usize, sel);
                    if tgt != 0 {
                        menubar::set_item_target(src as usize, tgt);
                    }
                    actions_wired += 1;
                } else {
                    view_actions.insert(act.source, (sel, tgt));
                    actions_wired += 1;
                }
            }
        }
    }

    // Flatten each nib window's view hierarchy into NIB_WINDOW_CONTROLS for rendering & button clicks.
    fn collect_nib_controls(
        plan: &crate::nib::NibMainPlan,
        live: &HashMap<usize, *mut c_void>,
        view_actions: &HashMap<usize, (usize, usize)>,
        idx: usize,
        ox: f64,
        oy: f64,
        out: &mut Vec<NibControlEntry>,
        depth: usize,
    ) {
        if depth > 24 {
            return;
        }
        let Some(crate::nib::NibRole::View(spec)) = plan.role_of(idx) else {
            return;
        };
        let ax = ox + spec.x;
        let ay = oy + spec.y;
        if spec.kind != crate::nib::NibViewKind::Container {
            let view = live.get(&idx).copied().unwrap_or(core::ptr::null_mut()) as usize;
            let (action, target) = view_actions.get(&idx).copied().unwrap_or((0, 0));
            out.push(NibControlEntry {
                view,
                kind: spec.kind,
                class_name: spec.class_name.clone(),
                title: spec.title.clone(),
                image_name: spec.image_name.clone(),
                bordered: spec.bordered,
                is_default: spec.is_default,
                segments: spec.segments.clone(),
                columns: spec.columns.clone(),
                x: ax,
                y: ay,
                w: spec.width,
                h: spec.height,
                font_size: spec.font_size,
                alignment: spec.alignment,
                action,
                target,
            });
        }
        for &ch in &spec.children {
            collect_nib_controls(plan, live, view_actions, ch, ax, ay, out, depth + 1);
        }
    }

    // Register every nib view's live frame, metadata, and subview hierarchy so runtime
    // `addSubview:`, `setHidden:`, `setStringValue:`, and `setTitle:` update the rendered UI.
    for (idx, role) in &plan.roles {
        if let crate::nib::NibRole::View(spec) = role {
            if let Some(&view_ptr) = live.get(idx) {
                let v = view_ptr as usize;
                let (action, target) = view_actions.get(idx).copied().unwrap_or((0, 0));
                NIB_VIEW_META.lock()
                    .insert(
                        v,
                        NibViewMeta {
                            kind: spec.kind,
                            class_name: spec.class_name.clone(),
                            title: spec.title.clone(),
                            image_name: spec.image_name.clone(),
                            bordered: spec.bordered,
                            is_default: spec.is_default,
                            is_vertical: spec.is_vertical,
                            segments: spec.segments.clone(),
                            columns: spec.columns.clone(),
                            font_size: spec.font_size,
                            alignment: spec.alignment,
                            action,
                            target,
                        },
                    );
                if !spec.placeholder.is_empty() {
                    TEXT_PLACEHOLDERS.lock()
                        .insert(v, spec.placeholder.clone());
                }
                if spec.hidden {
                    VIEW_HIDDEN.lock()
                        .insert(v, true);
                }
                if spec.tag != 0 {
                    VIEW_TAGS.lock().insert(v, spec.tag);
                }
                if spec.class_name == "NSStackView" {
                    STACK_VIEW_PROPS.lock().insert(
                        v,
                        StackViewProps {
                            is_vertical: spec.is_vertical,
                            spacing: spec.stack_spacing,
                            detaches_hidden: spec.detaches_hidden,
                        },
                    );
                }
                crate::layout::set_view_layout_props(
                    v,
                    crate::layout::ViewLayoutProps {
                        autoresizing_mask: spec.autoresizing_mask,
                        autoresizes_subviews: spec.autoresizes_subviews,
                        translates_autoresizing_mask: spec.translates_autoresizing_mask,
                    },
                );
                WINDOW_FRAMES.lock()
                    .insert(
                        v,
                        darwin_gui::coregraphics::CGRect {
                            origin: darwin_gui::coregraphics::CGPoint {
                                x: spec.x,
                                y: spec.y,
                            },
                            size: darwin_gui::coregraphics::CGSize {
                                width: spec.width,
                                height: spec.height,
                            },
                        },
                    );
            }
        }
    }
    for (idx, role) in &plan.roles {
        if let crate::nib::NibRole::View(spec) = role {
            if let Some(&parent_ptr) = live.get(idx) {
                let pv = parent_ptr as usize;
                for &ch in &spec.children {
                    if let Some(&child_ptr) = live.get(&ch) {
                        add_subview_impl(pv, child_ptr as usize, None);
                    }
                }
                if let Some(menu_idx) = spec.popup_menu {
                    if let Some(&menu_ptr) = live.get(&menu_idx) {
                        VIEW_MENUS.lock()
                            .insert(pv, menu_ptr as usize);
                        let item_ptrs = menubar::menu_items(menu_ptr as usize);
                        let mut pitems: Vec<(String, isize)> = Vec::new();
                        for ip in item_ptrs {
                            if !menubar::item_is_separator(ip) {
                                let t = menubar::item_title(ip);
                                let tg = menubar::item_tag(ip);
                                pitems.push((t, tg));
                            }
                        }
                        if !pitems.is_empty() {
                            POPUP_ITEMS.lock()
                                .insert(pv, pitems);
                        }
                    }
                }
                if !spec.columns.is_empty() {
                    let mut col_objs: Vec<(usize, String, String, f64)> = Vec::new();
                    for (ci, (col_title, col_w)) in spec.columns.iter().enumerate() {
                        let col_id = spec
                            .column_ids
                            .get(ci)
                            .cloned()
                            .unwrap_or_else(|| col_title.clone());
                        let col_obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
                        if !col_obj.is_null() {
                            VIEW_IDENTIFIERS.lock()
                                .insert(col_obj as usize, col_id.clone());
                            col_objs.push((col_obj as usize, col_id, col_title.clone(), *col_w));
                        }
                    }
                    if !col_objs.is_empty() {
                        TABLE_COLUMN_OBJS.lock()
                            .insert(pv, col_objs);
                    }
                }
            }
        }
    }
    // Invoke guest custom NSView subclass initializer BEFORE wiring outlets, and queue guest views
    // with `awakeFromNib` so they awaken AFTER outlets are connected.
    // On macOS, IB `NSCustomView` subclasses are instantiated via `initWithFrame:` — calling
    // `initWithCoder:` skips a guest superclass's `initWithFrame:` when that superclass doesn't
    // override `initWithCoder:` (e.g. `CueListOutlineView` -> `F53AltOutlineView::initWithFrame:`,
    // which allocates `_selectedEntries`).
    let init_coder_sel = sel_register_name(c"initWithCoder:".as_ptr());
    let init_frame_sel = sel_register_name(c"initWithFrame:".as_ptr());
    let awake_chk_sel = sel_register_name(c"awakeFromNib".as_ptr());
    let dummy_coder = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    for (idx, role) in &plan.roles {
        if let crate::nib::NibRole::View(spec) = role {
            if let Some(&view_ptr) = live.get(idx) {
                if !view_ptr.is_null() {
                    let coder_imp = resolve_macho_imp(view_ptr, init_coder_sel);
                    let frame_imp = resolve_macho_imp(view_ptr, init_frame_sel);
                    let super_needs_frame = if frame_imp != 0 {
                        let cls_ptr = unsafe { *(view_ptr as *const *const c_void) };
                        let sup_ptr = if is_valid_ptr(cls_ptr as usize) {
                            unsafe { *(cls_ptr as *const *const c_void).add(1) }
                        } else {
                            core::ptr::null()
                        };
                        if !sup_ptr.is_null() && is_valid_ptr(sup_ptr as usize) {
                            let sup_frame = lookup_imp_from_class(sup_ptr as *const MachOObjcClass, "initWithFrame:");
                            let sup_coder = lookup_imp_from_class(sup_ptr as *const MachOObjcClass, "initWithCoder:");
                            sup_frame != 0 && sup_coder == 0
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if frame_imp != 0 && (coder_imp == 0 || super_needs_frame) {
                        let rect = darwin_gui::coregraphics::CGRect {
                            origin: darwin_gui::coregraphics::CGPoint {
                                x: spec.x,
                                y: spec.y,
                            },
                            size: darwin_gui::coregraphics::CGSize {
                                width: spec.width,
                                height: spec.height,
                            },
                        };
                        let f: extern "C" fn(
                            *mut c_void,
                            *const c_char,
                            darwin_gui::coregraphics::CGRect,
                        ) -> *mut c_void = unsafe { core::mem::transmute(frame_imp) };
                        let _ = f(view_ptr, init_frame_sel, rect);
                    } else if coder_imp != 0 {
                        let _ = msg_send1(view_ptr, init_coder_sel, dummy_coder);
                    }
                    if resolve_macho_imp(view_ptr, awake_chk_sel) != 0 {
                        created.push(view_ptr);
                    }
                }
            }
        }
    }
    if !plan.constraints.is_empty() {
        let mut holders = Vec::new();
        for cspec in &plan.constraints {
            let Some(&first_ptr) = live.get(&cspec.first_item) else {
                continue;
            };
            let holder_ptr = live.get(&cspec.holder).copied().map(|p| p as usize).unwrap_or(0);
            let second_ptr = cspec
                .second_item
                .and_then(|si| live.get(&si).copied())
                .map(|p| p as usize)
                .unwrap_or(0);
            let c_obj = objc_alloc((&raw const crate::objc_extra::OBJC_CLASS_NSLAYOUTCONSTRAINT) as *mut c_void);
            if !c_obj.is_null() {
                crate::layout::insert_constraint(
                    c_obj as usize,
                    crate::layout::ConstraintSpec {
                        holder: holder_ptr,
                        first_item: first_ptr as usize,
                        first_attr: cspec.first_attr,
                        relation: cspec.relation,
                        second_item: second_ptr,
                        second_attr: cspec.second_attr,
                        multiplier: cspec.multiplier,
                        constant: cspec.constant,
                        priority: cspec.priority,
                        active: true,
                    },
                );
                if holder_ptr != 0 {
                    crate::layout::attach_constraint_to_view(holder_ptr, c_obj as usize);
                    if !holders.contains(&holder_ptr) {
                        holders.push(holder_ptr);
                    }
                }
            }
        }
        for holder in holders {
            solve_container_layout(holder);
        }
    }

    for (idx, role) in &plan.roles {
        if let crate::nib::NibRole::Window(spec) = role {
            if let (Some(&win_ptr), Some(cv)) = (live.get(idx), spec.content_view) {
                if let Some(&cv_ptr) = live.get(&cv) {
                    WINDOW_VIEWS.lock()
                        .insert(win_ptr as usize, cv_ptr as usize);
                    attach_subtree_to_window(cv_ptr as usize, win_ptr as usize);
                }
                for (v_idx, v_role) in &plan.roles {
                    if let crate::nib::NibRole::View(vspec) = v_role {
                        if vspec.class_name == "NSStackView" {
                            if let Some(&sv_ptr) = live.get(v_idx) {
                                layout_stack_view(sv_ptr as usize);
                            }
                        }
                    }
                }
                let mut ctrls = Vec::new();
                collect_nib_controls(&plan, &live, &view_actions, cv, 0.0, 0.0, &mut ctrls, 0);
                if !ctrls.is_empty() {
                    NIB_WINDOW_CONTROLS.lock()
                        .insert(win_ptr as usize, ctrls);
                    NIB_WINDOWS_DIRTY.lock()
                        .insert(win_ptr as usize);
                }
            }
        }
    }

    // Install `_NSMainMenu` onto `NSApp` so windows display the app's menu bar.
    if let Some(mm_idx) = plan.main_menu {
        if let Some(&mm_ptr) = live.get(&mm_idx) {
            msg_send1(app, sel_register_name(c"setMainMenu:".as_ptr()), mm_ptr);
        }
    }

    let mut wired = 0usize;
    for out in &plan.outlets {
        let (Some(&src), Some(&dst)) = (live.get(&out.source), live.get(&out.destination)) else {
            if std::env::var_os("MACRUN_TRACE_MENUS").is_some()
                && (out.label == "toolboxController" || out.label == "cueBarController" || out.label == "cuesMenu")
            {
                eprintln!("[macrun-menus] nib outlet MISSING live obj: label={} src={}({}) dst={}({})",
                    out.label, out.source, live.contains_key(&out.source), out.destination, live.contains_key(&out.destination));
            }
            continue;
        };
        if std::env::var_os("MACRUN_TRACE_MENUS").is_some()
            && (out.label == "toolboxController" || out.label == "cueBarController" || out.label == "cuesMenu")
        {
            eprintln!("[macrun-menus] nib outlet CONNECT: label={} src={:#x} dst={:#x}", out.label, src as usize, dst as usize);
        }
        if connect_nib_outlet(src, &out.label, dst) {
            wired += 1;
        } else if appkit_trace() {
            eprintln!("[macrun-appkit] nib: unresolved outlet '{}'", out.label);
        }
    }
    let mut bindings_wired = 0usize;
    for b in &plan.bindings {
        if let (Some(&src), Some(&dst)) = (live.get(&b.source), live.get(&b.destination)) {
            establish_binding(src, &b.binding, dst, &b.key_path, core::ptr::null_mut());
            bindings_wired += 1;
        }
    }
    let awake = sel_register_name(c"awakeFromNib".as_ptr());
    // Nib-instantiated objects are owned by the nib/owner graph (outlets are wired without retains).
    for &obj in &created {
        mark_objc_escaped(obj as usize);
    }
    let mut awakened: Vec<*mut c_void> = Vec::new();
    for obj in created.iter().copied().chain(core::iter::once(owner)) {
        if obj.is_null() || awakened.contains(&obj) {
            continue;
        }
        awakened.push(obj);
        if resolve_macho_imp(obj, awake) != 0 {
            let cname = macho_class_name(object_get_class(obj as *const *const ObjcClass) as usize)
                .unwrap_or("");
            if std::env::var_os("MACRUN_TRACE_MENUS").is_some()
                && (cname.contains("Toolbox") || cname.contains("CueBar"))
            {
                eprintln!("[macrun-menus] awakeFromNib START on {} ({:#x})", cname, obj as usize);
            }
            msg_send0(obj, c"awakeFromNib");
            if (std::env::var_os("MACRUN_TRACE_MENUS").is_some()
                || std::env::var_os("MACRUN_TRACE_OUTLINE").is_some())
                && cname == "ToolboxController"
            {
                let kc = msg_send0(obj, c"keyCommands");
                let cnt = if kc.is_null() { -1 } else { cf::cf_array_get_count(kc) };
                let first_type = if cnt > 0 {
                    let it0 = cf::cf_array_get_value_at_index(kc, 0) as *mut c_void;
                    let t = msg_send0(it0, c"type");
                    cf::read_cf_string(t).unwrap_or_else(|| format!("nil({:#x})", t as usize))
                } else {
                    String::new()
                };
                eprintln!("[macrun-menus] ToolboxController after awakeFromNib: keyCommands={:#x} count={} first_type={:?}", kc as usize, cnt, first_type);
            }
        }
    }
    if open_visible_windows {
        for win in visible_wins {
            msg_send1(
                win,
                sel_register_name(c"makeKeyAndOrderFront:".as_ptr()),
                app,
            );
        }
    }
    if appkit_trace() {
        if let Some(lbl) = source_label {
            eprintln!(
                "[macrun-appkit] loaded nib {lbl} (owner={:?}, {} objects, {} windows, {} menus, {}/{} outlets, {} actions, {} bindings wired, {} skipped)",
                plan.owner_class,
                created.len(),
                win_count,
                menu_count,
                wired,
                plan.outlets.len(),
                actions_wired,
                bindings_wired,
                plan.skipped_connections
            );
        }
    }
    let first_win = plan
        .roles
        .iter()
        .find_map(|(idx, role)| {
            matches!(role, crate::nib::NibRole::Window(_))
                .then(|| live.get(idx).copied())
                .flatten()
        })
        .unwrap_or(core::ptr::null_mut());
    let mut top_level: Vec<*mut c_void> = plan
        .top_level_objects
        .iter()
        .filter_map(|idx| live.get(idx).copied())
        .filter(|p| !p.is_null())
        .collect();
    if top_level.is_empty() {
        for (idx, role) in &plan.roles {
            if !matches!(
                role,
                crate::nib::NibRole::Owner
                    | crate::nib::NibRole::Application
                    | crate::nib::NibRole::FirstResponder
            ) {
                if let Some(&ptr) = live.get(idx) {
                    if !ptr.is_null() && VIEW_TO_SUPER.lock().get(&(ptr as usize)).is_none() {
                        top_level.push(ptr);
                    }
                }
            }
        }
    }
    (first_win, top_level)
}

/// Strict `<key>K</key><string>V</string>` lookup in an XML property list.
pub(super) fn info_plist_string(xml: &str, key: &str) -> Option<String> {
    let needle = format!("<key>{key}</key>");
    let rest = &xml[xml.find(&needle)? + needle.len()..];
    let rest = rest.trim_start().strip_prefix("<string>")?;
    let val = &rest[..rest.find("</string>")?];
    Some(
        val.trim()
            .replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&quot;", "\"")
            .replace("&apos;", "'")
            .replace("&amp;", "&"),
    )
}

pub(super) fn main_bundle_root() -> std::path::PathBuf {
    let exe = crate::get_executable_path();
    let mut root = exe
        .rfind("/Contents/MacOS/")
        .map(|i| exe[..i].to_string())
        .unwrap_or_else(|| {
            std::path::Path::new(&exe)
                .parent()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default()
        });
    if !std::path::Path::new(&root).exists() {
        root = darwin_sys::vfs::translate_path_str(&root);
    }
    std::path::PathBuf::from(root)
}

/// `int NSApplicationMain(int argc, const char *argv[])` (AppKit).
///
/// Creates `NSApp` from `NSPrincipalClass`, loads `NSMainNibFile` with `NSApp` as File's Owner, then
/// runs the app until `-stop:`/`-terminate:`. Like AppKit, it never returns to `main`.
pub extern "C" fn ns_application_main(_argc: c_int, _argv: *const *const c_char) -> c_int {
    APP_MAIN_MODE.store(true, Ordering::Release);
    let bundle = main_bundle_root();
    let info = std::fs::read_to_string(bundle.join("Contents/Info.plist")).unwrap_or_default();
    if !info.is_empty() && !info.trim_start().starts_with("<?xml") && !info.trim_start().starts_with("<plist") {
        eprintln!("[macrun] NSApplicationMain: non-XML Info.plist is not supported; using defaults");
    }
    let principal = info_plist_string(&info, "NSPrincipalClass")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "NSApplication".to_string());
    let mut cls = CString::new(principal.as_str())
        .map(|c| objc_look_up_class(c.as_ptr()))
        .unwrap_or(core::ptr::null()) as *mut c_void;
    if cls.is_null() {
        eprintln!("[macrun] NSApplicationMain: NSPrincipalClass '{principal}' not found; using NSApplication");
        cls = (&raw const OBJC_CLASS_NSAPPLICATION) as *mut c_void;
    }
    if appkit_trace() {
        eprintln!(
            "[macrun-appkit] NSApplicationMain: bundle={} principal={principal}",
            bundle.display()
        );
    }
    let mut app = msg_send0(cls, c"sharedApplication");
    if app.is_null() {
        app = nsapp_ptr();
    }
    if let Some(nib) = info_plist_string(&info, "NSMainNibFile").filter(|s| !s.is_empty()) {
        load_main_nib(&bundle.join("Contents/Resources"), &nib, app);
    } else if let Some(sb) = info_plist_string(&info, "NSMainStoryboardFile") {
        eprintln!("[macrun] NSApplicationMain: storyboards are not supported yet (NSMainStoryboardFile='{sb}')");
    }
    msg_send0(app, c"run");
    std::process::exit(0);
}
