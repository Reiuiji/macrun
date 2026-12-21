use super::*;
use crate::x11_backend::{BackendPreference, parse_backend_preference};

#[test]
fn backend_preference_parsing() {
    assert_eq!(parse_backend_preference(None), BackendPreference::Auto);
    assert_eq!(parse_backend_preference(Some("")), BackendPreference::Auto);
    assert_eq!(parse_backend_preference(Some("auto")), BackendPreference::Auto);
    assert_eq!(parse_backend_preference(Some("wayland")), BackendPreference::Wayland);
    assert_eq!(parse_backend_preference(Some("  WL  ")), BackendPreference::Wayland);
    assert_eq!(parse_backend_preference(Some("x11")), BackendPreference::X11);
    assert_eq!(parse_backend_preference(Some("XWayland")), BackendPreference::X11);
    assert_eq!(parse_backend_preference(Some("headless")), BackendPreference::Headless);
    assert_eq!(parse_backend_preference(Some("none")), BackendPreference::Headless);
}

#[test]
fn blit_fit_into_canvas_pillarboxes_16_9_on_21_9_display() {
    let mut win = WlWindow {
        wl_surface: core::ptr::null_mut(),
        xdg_surface: core::ptr::null_mut(),
        xdg_toplevel: core::ptr::null_mut(),
        xdg_popup: core::ptr::null_mut(),
        decoration: core::ptr::null_mut(),
        override_redirect: false,
        visible: true,
        configured: true,
        dirty: false,
        dirty_rect: None,
        pos: (0, 0),
        content_size: (21, 9),
        pending_config_size: None,
        pending_config_forced: false,
        recent_committed_sizes: Vec::new(),
        top_inset: 0,
        title: String::new(),
        fullscreen_display_id: Some(2),
        popup_parent: None,
        canvas: Vec::new(),
        canvas_w: 0,
        canvas_h: 0,
        buffers: Vec::new(),
    };
    // 16x9 bright red frame (BGRA: B=0, G=0, R=255, A=255)
    let mut src = vec![0u8; 16 * 9 * 4];
    for px in src.chunks_exact_mut(4) {
        px[2] = 0xFF;
        px[3] = 0xFF;
    }
    blit_fit_into_canvas(&mut win, 16, 9, 16 * 4, src.as_ptr());
    assert_eq!((win.canvas_w, win.canvas_h), (21, 9));
    // Leftmost pillarbox column (x=0, y=4) must be opaque black, not grey 0x20
    let left = (4 * 21 + 0) * 4;
    assert_eq!(&win.canvas[left..left + 4], &[0, 0, 0, 0xFF]);
    // Center pixel (x=10, y=4) must be red from the source frame
    let center = (4 * 21 + 10) * 4;
    assert_eq!(&win.canvas[center..center + 4], &[0, 0, 0xFF, 0xFF]);
    // Rightmost pillarbox column (x=20, y=4) must be opaque black
    let right = (4 * 21 + 20) * 4;
    assert_eq!(&win.canvas[right..right + 4], &[0, 0, 0, 0xFF]);
}

#[test]
fn evdev_fallback_keysym_maps_common_keys() {
    assert_eq!(evdev_fallback_keysym(1, false), (0xff1b, "\x1b".to_string()));
    assert_eq!(evdev_fallback_keysym(28, false), (0xff0d, "\r".to_string()));
    assert_eq!(evdev_fallback_keysym(14, false), (0xff08, "\x7f".to_string()));
    assert_eq!(evdev_fallback_keysym(30, false), ('a' as u64, "a".to_string()));
    assert_eq!(evdev_fallback_keysym(30, true), ('A' as u64, "A".to_string()));
    assert_eq!(evdev_fallback_keysym(2, false), ('1' as u64, "1".to_string()));
    assert_eq!(evdev_fallback_keysym(2, true), ('!' as u64, "!".to_string()));
}

#[test]
fn canvas_blit_handles_inset_and_clipping() {
    let mut win = WlWindow {
        wl_surface: core::ptr::null_mut(),
        xdg_surface: core::ptr::null_mut(),
        xdg_toplevel: core::ptr::null_mut(),
        xdg_popup: core::ptr::null_mut(),
        decoration: core::ptr::null_mut(),
        override_redirect: false,
        visible: true,
        configured: true,
        dirty: false,
        dirty_rect: None,
        pos: (0, 0),
        content_size: (4, 4),
        pending_config_size: None,
        pending_config_forced: false,
        recent_committed_sizes: Vec::new(),
        top_inset: 2,
        title: String::new(),
        fullscreen_display_id: None,
        popup_parent: None,
        canvas: Vec::new(),
        canvas_w: 0,
        canvas_h: 0,
        buffers: Vec::new(),
    };
    WaylandState::ensure_canvas(&mut win);
    assert_eq!((win.canvas_w, win.canvas_h), (4, 6));

    // Blit a 2x2 red block (BGRA: 0, 0, 255, 255) at (1, 2)
    let red_2x2: [u8; 16] = [
        0, 0, 255, 255, 0, 0, 255, 255,
        0, 0, 255, 255, 0, 0, 255, 255,
    ];
    blit_into_canvas(&mut win, 1, 2, 2, 2, 8, red_2x2.as_ptr());
    let stride = 4 * 4;
    // Row 2, col 1 should be red
    assert_eq!(&win.canvas[2 * stride + 4..2 * stride + 8], &[0, 0, 255, 255]);
    // Row 0, col 0 (menu bar inset) should still be default background
    assert_eq!(&win.canvas[0..4], &[0x20, 0x20, 0x20, 0xff]);
}

#[test]
fn blit_into_canvas_tracks_and_unions_dirty_rect() {
    let mut win = WlWindow {
        wl_surface: core::ptr::null_mut(),
        xdg_surface: core::ptr::null_mut(),
        xdg_toplevel: core::ptr::null_mut(),
        xdg_popup: core::ptr::null_mut(),
        decoration: core::ptr::null_mut(),
        override_redirect: false,
        visible: true,
        configured: true,
        dirty: false,
        dirty_rect: None,
        pos: (0, 0),
        content_size: (10, 10),
        pending_config_size: None,
        pending_config_forced: false,
        recent_committed_sizes: Vec::new(),
        top_inset: 0,
        title: String::new(),
        fullscreen_display_id: None,
        popup_parent: None,
        canvas: Vec::new(),
        canvas_w: 0,
        canvas_h: 0,
        buffers: Vec::new(),
    };
    let px = [
        0x11u8, 0x22, 0x33, 0xFF, 0x11, 0x22, 0x33, 0xFF,
        0x11, 0x22, 0x33, 0xFF, 0x11, 0x22, 0x33, 0xFF,
    ];
    blit_into_canvas(&mut win, 1, 2, 2, 2, 8, px.as_ptr());
    assert!(win.dirty);
    assert_eq!(win.dirty_rect, Some((1, 2, 2, 2)));

    // Second blit while dirty unions rects
    blit_into_canvas(&mut win, 5, 4, 2, 2, 8, px.as_ptr());
    assert_eq!(win.dirty_rect, Some((1, 2, 6, 4)));

    // Reset dirty state, verify next blit tracks fresh clamped rect
    win.dirty = false;
    win.dirty_rect = None;
    blit_into_canvas(&mut win, 8, 8, 5, 5, 8, px.as_ptr());
    assert_eq!(win.dirty_rect, Some((8, 8, 2, 2)));
}

#[test]
fn shm_slot_damage_accumulates_independently_across_slots() {
    let mut slot0 = SlotDamage::Clean;
    let mut slot1 = SlotDamage::Full;
    slot0.union_rect((1, 2, 3, 4));
    assert_eq!(slot0, SlotDamage::Rect(1, 2, 3, 4));
    slot0.union_rect((2, 0, 5, 3));
    assert_eq!(slot0, SlotDamage::Rect(1, 0, 6, 6));
    slot0.union_rect((0, 0, 0, 5)); // empty ignored
    assert_eq!(slot0, SlotDamage::Rect(1, 0, 6, 6));
    slot1.union_rect((1, 1, 2, 2)); // Full stays Full
    assert_eq!(slot1, SlotDamage::Full);
}

#[test]
fn normalize_displays_shifts_main_to_origin_and_deduplicates_collisions() {
    let mk = |id, name: &str, x, y, w, h| HostDisplayInfo {
        display_id: id,
        name: name.to_string(),
        make: String::new(),
        model: String::new(),
        x,
        y,
        width: w,
        height: h,
        refresh_hz: 60.0,
        phys_w_mm: 500,
        phys_h_mm: 300,
        scale: 1.0,
        is_main: false,
    };

    // Match user's KDE triple-monitor layout: DP-2 (primary) at (0,1440), DP-1 at (0,0), HDMI-A-1 at (3440,1440)
    let norm = super::window::normalize_displays(vec![
        mk(1, "DP-2", 0, 1440, 3440, 1440),
        mk(2, "DP-1", 0, 0, 3440, 1440),
        mk(3, "HDMI-A-1", 3440, 1440, 1920, 1080),
    ]);
    assert_eq!((norm[0].display_id, norm[0].is_main, norm[0].x, norm[0].y), (1, true, 0, 0));
    assert_eq!((norm[1].display_id, norm[1].is_main, norm[1].x, norm[1].y), (2, false, 0, -1440));
    assert_eq!((norm[2].display_id, norm[2].is_main, norm[2].x, norm[2].y), (3, false, 3440, 0));

    // Identical origins get placed side-by-side instead of colliding at (0, 0)
    let dedup = super::window::normalize_displays(vec![
        mk(1, "A", 0, 0, 1920, 1080),
        mk(2, "B", 0, 0, 1920, 1080),
        mk(3, "C", 0, 0, 1280, 720),
    ]);
    assert_eq!((dedup[0].x, dedup[0].y), (0, 0));
    assert_eq!((dedup[1].x, dedup[1].y), (1920, 0));
    assert_eq!((dedup[2].x, dedup[2].y), (3840, 0));
}

#[test]
fn popup_role_heuristic_keeps_large_windowed_output_toplevel() {
    use super::dispatchers::should_use_popup_role;
    assert!(!should_use_popup_role(None, false, true, 1280, 720));
    assert!(should_use_popup_role(None, false, true, 801, 52));
    assert!(should_use_popup_role(None, false, true, 834, 52));
    assert!(should_use_popup_role(None, false, true, 751, 323));
    assert!(should_use_popup_role(None, false, true, 287, 24));
    assert!(!should_use_popup_role(Some(1), true, true, 287, 24));
}

#[test]
fn select_popup_parent_toplevel_prefers_valid_active_and_falls_back_to_highest_visible_toplevel() {
    use super::dispatchers::select_popup_parent_toplevel;

    // Candidate tuple: (win_id, has_xdg_surface, visible, override_redirect)
    let windows = vec![
        (9, true, true, false),   // main window
        (10, true, true, true),   // override-redirect popup (ignored)
        (13, true, true, false),  // Preferences dialog
        (14, false, true, false), // unmapped titled window (ignored)
        (15, true, false, false), // hidden titled window (ignored)
    ];

    assert_eq!(select_popup_parent_toplevel(Some(9), windows.iter().copied()), Some(9));
    assert_eq!(select_popup_parent_toplevel(Some(13), windows.iter().copied()), Some(13));
    assert_eq!(select_popup_parent_toplevel(Some(10), windows.iter().copied()), Some(13));
    assert_eq!(select_popup_parent_toplevel(Some(15), windows.iter().copied()), Some(13));
    assert_eq!(select_popup_parent_toplevel(None, windows.iter().copied()), Some(13));

    // When Preferences hides, fallback drops back to main window.
    let after_hide = vec![(9, true, true, false), (10, true, true, true)];
    assert_eq!(select_popup_parent_toplevel(None, after_hide.iter().copied()), Some(9));
    assert_eq!(select_popup_parent_toplevel(Some(13), after_hide.iter().copied()), Some(9));
}

#[test]
fn stale_configure_filter_preserves_programmatic_resize_but_honors_forced_states() {
    let recent = [(120, 100), (120, 102)];
    assert!(should_ignore_stale_configure((120, 100), (160, 122), false, &recent));
    assert!(!should_ignore_stale_configure((120, 100), (160, 122), true, &recent));
    assert!(!should_ignore_stale_configure((800, 600), (160, 122), false, &recent));
    assert!(!should_ignore_stale_configure((160, 122), (160, 122), false, &recent));
}

#[test]
fn parse_uri_list_paths_decodes_files_and_filters_comments_and_non_file_uris() {
    let raw = "\
# comment line\r\n\
\r\n\
file:///home/user/My%20Videos/clip%201.mov\r\n\
file://localhost/tmp/cafe%C3%A9.mp4\n\
https://example.com/ignored.mp4\n\
   \n\
file:///var/data/a%2Fb%23c.png\r\n";
    let parsed = super::parse_uri_list_paths(raw);
    assert_eq!(
        parsed,
        vec![
            "/home/user/My Videos/clip 1.mov",
            "/tmp/cafeé.mp4",
            "/var/data/a/b#c.png",
        ]
    );
}

#[test]
fn dnd_copy_action_and_finish_follow_wayland_protocol_rules() {
    use super::{
        WL_DATA_DEVICE_MANAGER_DND_ACTION_ASK, WL_DATA_DEVICE_MANAGER_DND_ACTION_COPY,
        WL_DATA_DEVICE_MANAGER_DND_ACTION_NONE, choose_dnd_copy_action, should_send_dnd_finish,
    };

    const MOVE: u32 = 2;

    // Accept copy when uri-list offered, window valid, and copy is allowed (or source_actions unset).
    assert_eq!(
        choose_dnd_copy_action(true, true, 0),
        (true, WL_DATA_DEVICE_MANAGER_DND_ACTION_COPY, WL_DATA_DEVICE_MANAGER_DND_ACTION_COPY)
    );
    assert_eq!(
        choose_dnd_copy_action(true, true, WL_DATA_DEVICE_MANAGER_DND_ACTION_COPY | MOVE),
        (true, WL_DATA_DEVICE_MANAGER_DND_ACTION_COPY, WL_DATA_DEVICE_MANAGER_DND_ACTION_COPY)
    );
    // Reject when uri-list absent, window invalid, or source only offers MOVE.
    assert_eq!(
        choose_dnd_copy_action(false, true, WL_DATA_DEVICE_MANAGER_DND_ACTION_COPY),
        (false, WL_DATA_DEVICE_MANAGER_DND_ACTION_NONE, WL_DATA_DEVICE_MANAGER_DND_ACTION_NONE)
    );
    assert_eq!(
        choose_dnd_copy_action(true, false, WL_DATA_DEVICE_MANAGER_DND_ACTION_COPY),
        (false, WL_DATA_DEVICE_MANAGER_DND_ACTION_NONE, WL_DATA_DEVICE_MANAGER_DND_ACTION_NONE)
    );
    assert_eq!(
        choose_dnd_copy_action(true, true, MOVE),
        (false, WL_DATA_DEVICE_MANAGER_DND_ACTION_NONE, WL_DATA_DEVICE_MANAGER_DND_ACTION_NONE)
    );

    // Finish is only legal on v3+ when accepted and final action is concrete (neither NONE nor ASK).
    assert!(should_send_dnd_finish(3, true, WL_DATA_DEVICE_MANAGER_DND_ACTION_COPY));
    assert!(!should_send_dnd_finish(2, true, WL_DATA_DEVICE_MANAGER_DND_ACTION_COPY));
    assert!(!should_send_dnd_finish(3, false, WL_DATA_DEVICE_MANAGER_DND_ACTION_COPY));
    assert!(!should_send_dnd_finish(3, true, WL_DATA_DEVICE_MANAGER_DND_ACTION_NONE));
    assert!(!should_send_dnd_finish(3, true, WL_DATA_DEVICE_MANAGER_DND_ACTION_ASK));
}
