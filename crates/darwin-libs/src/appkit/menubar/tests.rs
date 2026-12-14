use super::*;

#[test]
fn nsmenu_hierarchy_and_top_bar_slots() {
    let root_menu = 0x9000_0001usize;
    let app_item = 0x9000_0010usize;
    let app_sub = 0x9000_0011usize;
    let file_item = 0x9000_0020usize;
    let file_sub = 0x9000_0021usize;
    let save_item = 0x9000_0022usize;
    let sep_item = 0x9000_0023usize;

    register_menu(root_menu, "MainMenu");
    register_menu(app_sub, "");
    register_menu(file_sub, "File");

    init_menu_item(app_item, "", 0, "");
    set_item_submenu(app_item, app_sub);

    init_menu_item(file_item, "File", 0, "");
    set_item_tag(file_item, 77);
    set_item_submenu(file_item, file_sub);

    init_menu_item(save_item, "Save", 0x1234, "s");
    set_item_key_modifier_mask(save_item, 1 << 20);

    register_menu_item(sep_item, true);

    menu_insert_item(root_menu, app_item, None);
    menu_insert_item(root_menu, file_item, None);
    menu_insert_item(file_sub, save_item, None);
    menu_insert_item(file_sub, sep_item, None);

    assert_eq!(menu_item_with_tag(root_menu, 77), file_item);
    assert_eq!(menu_index_of_item_with_submenu(root_menu, file_sub), 1);
    assert_eq!(menu_supermenu(file_sub), root_menu);
    assert!(item_is_separator(sep_item));

    set_main_menu(root_menu);
    let slots = compute_top_bar_items();
    assert_eq!(slots.len(), 2);
    assert_eq!(slots[1].title, "File");
    assert!(slots[1].x0 > slots[0].x0);

    let (rows, pw, ph) = build_dropdown_rows(file_sub);
    // Trailing separator should be collapsed cleanly
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].title, "Save");
    assert_eq!(rows[0].shortcut, "Cmd+S");
    assert!(pw >= 180 && ph >= 28);

    set_main_menu(0);
}

#[test]
fn empty_placeholders_collapse_separators_and_submenu_precedence() {
    let menu = 0x9200_0001usize;
    let lead_sep = 0x9200_0010usize;
    let empty_item = 0x9200_0011usize;
    let first_item = 0x9200_0012usize;
    let mid_sep1 = 0x9200_0013usize;
    let mid_sep2 = 0x9200_0014usize;
    let sub_item = 0x9200_0015usize;
    let sub_menu = 0x9200_0020usize;
    let sub_child = 0x9200_0021usize;

    register_menu(menu, "File");
    register_menu(sub_menu, "Services");
    register_menu_item(lead_sep, true);
    init_menu_item(empty_item, "", 0, "");
    init_menu_item(first_item, "Restore", 0x1001, "r");
    register_menu_item(mid_sep1, true);
    register_menu_item(mid_sep2, true);
    init_menu_item(sub_item, "Services", 0x2002, "");
    set_item_submenu(sub_item, sub_menu);
    init_menu_item(sub_child, "Item", 0x3003, "");

    menu_insert_item(menu, lead_sep, None);
    menu_insert_item(menu, empty_item, None);
    menu_insert_item(menu, first_item, None);
    menu_insert_item(menu, mid_sep1, None);
    menu_insert_item(menu, mid_sep2, None);
    menu_insert_item(menu, sub_item, None);
    menu_insert_item(sub_menu, sub_child, None);

    let (rows, pw, ph) = build_dropdown_rows(menu);
    assert_eq!(rows.len(), 3);
    assert!(!rows[0].is_separator);
    assert_eq!(rows[0].title, "Restore");
    assert!(rows[1].is_separator);
    assert!(!rows[2].is_separator);
    assert_eq!(rows[2].title, "Services");
    assert_eq!(rows[2].submenu, sub_menu);
    assert_eq!(rows[2].action, 0x2002);
    assert!(pw >= 180 && ph >= 40);

    // Simulate clicking row[2] which has both submenu != 0 and action != 0:
    // must attempt opening submenu (Consumed) rather than returning InvokeItem.
    fn noop_hook(_: usize) {}
    fn no_nswin(_: u64) -> Option<usize> {
        None
    }
    static DROPDOWN_TEST_GUARD: Mutex<()> = Mutex::new(());
    let _guard = DROPDOWN_TEST_GUARD.lock().unwrap();

    let popup_win_id = 0x9999_0001u64;
    *ACTIVE_DROPDOWNS.lock().unwrap() = vec![OpenMenuDropdown {
        owner_nswin: 0,
        owner_win_id: 0,
        top_index: 0,
        menu_ptr: menu,
        popup_win_id,
        popup_x: 100,
        popup_y: 100,
        popup_w: pw,
        popup_h: ph,
        hovered_row: None,
        rows: rows.clone(),
    }];
    let ev = x11_backend::X11Event::MouseDown {
        win_id: popup_win_id,
        button: 1,
        x: 20,
        y: rows[2].y_top + 4,
        state: 0,
    };
    let res = handle_x11_event(&ev, no_nswin, noop_hook, noop_hook);
    assert_eq!(res, MenuEventAction::Consumed);
    close_dropdown(noop_hook);

    // Also verify hovering a submenu row opens child cascading submenu, and hovering a
    // non-submenu row closes the child while keeping the parent open.
    static LAST_WILL_OPEN: AtomicUsize = AtomicUsize::new(0);
    static LAST_DID_CLOSE: AtomicUsize = AtomicUsize::new(0);
    fn track_open(ptr: usize) {
        LAST_WILL_OPEN.store(ptr, Ordering::SeqCst);
    }
    fn track_close(ptr: usize) {
        LAST_DID_CLOSE.store(ptr, Ordering::SeqCst);
    }

    LAST_WILL_OPEN.store(0, Ordering::SeqCst);
    LAST_DID_CLOSE.store(0, Ordering::SeqCst);
    *ACTIVE_DROPDOWNS.lock().unwrap() = vec![OpenMenuDropdown {
        owner_nswin: 0,
        owner_win_id: 0,
        top_index: 0,
        menu_ptr: menu,
        popup_win_id,
        popup_x: 100,
        popup_y: 100,
        popup_w: pw,
        popup_h: ph,
        hovered_row: None,
        rows: rows.clone(),
    }];

    let hover_sub = x11_backend::X11Event::MouseMove {
        win_id: popup_win_id,
        x: 20,
        y: rows[2].y_top + 4,
        state: 0,
    };
    assert_eq!(
        handle_x11_event(&hover_sub, no_nswin, track_open, track_close),
        MenuEventAction::Consumed
    );
    assert_eq!(LAST_WILL_OPEN.load(Ordering::SeqCst), sub_menu);
    {
        let stack = ACTIVE_DROPDOWNS.lock().unwrap();
        assert_eq!(stack[0].hovered_row, Some(2));
    }

    let hover_regular = x11_backend::X11Event::MouseMove {
        win_id: popup_win_id,
        x: 20,
        y: rows[0].y_top + 4,
        state: 0,
    };
    assert_eq!(
        handle_x11_event(&hover_regular, no_nswin, track_open, track_close),
        MenuEventAction::Consumed
    );
    assert_eq!(LAST_DID_CLOSE.load(Ordering::SeqCst), sub_menu);
    {
        let stack = ACTIVE_DROPDOWNS.lock().unwrap();
        assert_eq!(stack.len(), 1);
        assert_eq!(stack[0].hovered_row, Some(0));
    }

    // Only remove fake popup entry (popup_win_id wasn't created via X11 backend).
    close_dropdowns_from(1, noop_hook);
    ACTIVE_DROPDOWNS.lock().unwrap().clear();
}
