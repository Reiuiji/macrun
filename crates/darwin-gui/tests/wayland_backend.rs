use darwin_gui::opengl::{
    cgl_choose_pixel_format, cgl_create_context, cgl_destroy_context, cgl_flush_drawable,
    cgl_release_pixel_format, cgl_set_current_context, cgl_set_view_window, cgl_update_view_rect,
};
use darwin_gui::x11_backend::{
    DisplayBackend, NativeDisplay, active_backend, capture_window_bgra, create_window_ex,
    destroy_window, hide_window, native_display, present_bgra, present_bgra_region, pump_events,
    resize_window, screen_dimensions, set_window_title, set_window_top_inset, show_window,
    window_content_size, window_top_inset,
};

#[test]
fn wayland_window_present_capture_and_egl_lifecycle() {
    // Force Wayland if WAYLAND_DISPLAY is present; otherwise allow graceful Headless check.
    let has_wl = std::env::var_os("WAYLAND_DISPLAY").is_some_and(|v| !v.is_empty());
    if !has_wl {
        assert_eq!(active_backend(), DisplayBackend::Headless);
        return;
    }

    assert_eq!(active_backend(), DisplayBackend::Wayland);
    match native_display() {
        Some(NativeDisplay::Wayland(ptr)) => assert!(!ptr.is_null()),
        other => panic!("expected NativeDisplay::Wayland, got {other:?}"),
    }

    let (sw, sh) = screen_dimensions();
    assert!(sw >= 640.0 && sh >= 480.0, "unexpected screen size {sw}x{sh}");

    let win_id = create_window_ex(40, 40, 120, 80, "Wayland Test", false, 20);
    assert!(win_id > 0);
    assert_eq!(window_content_size(win_id), Some((120, 80)));
    assert_eq!(window_top_inset(win_id), 20);

    set_window_title(win_id, "Wayland Test Updated");
    show_window(win_id);

    // Present top menu bar region (blue BGRA) and content region (green BGRA)
    let mut bar = vec![0u8; 120 * 20 * 4];
    for px in bar.chunks_exact_mut(4) {
        px.copy_from_slice(&[255, 0, 0, 255]);
    }
    present_bgra_region(win_id, 0, 0, 120, 20, 120 * 4, bar.as_mut_ptr());

    let mut content = vec![0u8; 120 * 80 * 4];
    for px in content.chunks_exact_mut(4) {
        px.copy_from_slice(&[0, 255, 0, 255]);
    }
    present_bgra(win_id, 120, 80, 120 * 4, content.as_mut_ptr());

    let (cw, ch, captured) = capture_window_bgra(win_id).expect("capture should return content");
    assert_eq!((cw, ch), (120, 80));
    assert_eq!(&captured[0..4], &[0, 255, 0, 255]);

    // Resize & update inset
    set_window_top_inset(win_id, 22);
    assert_eq!(window_top_inset(win_id), 22);
    resize_window(win_id, 160, 100);
    assert_eq!(window_content_size(win_id), Some((160, 100)));

    // Exercise EGL_PLATFORM_WAYLAND_KHR + wl_subsurface + wl_egl_window via CGL
    let attrs: [i32; 1] = [0];
    let mut pix = core::ptr::null_mut();
    let mut npix = 0;
    assert_eq!(cgl_choose_pixel_format(attrs.as_ptr(), &raw mut pix, &raw mut npix), 0);
    assert!(!pix.is_null());
    let mut ctx = core::ptr::null_mut();
    assert_eq!(cgl_create_context(pix, core::ptr::null_mut(), &raw mut ctx), 0);
    assert!(!ctx.is_null());
    assert_eq!(cgl_set_current_context(ctx), 0);
    assert_eq!(cgl_set_view_window(ctx, win_id, 10, 10, 64, 64), 0);
    assert_eq!(cgl_update_view_rect(ctx, 12, 12, 80, 60), 0);
    assert_eq!(cgl_flush_drawable(ctx), 0);
    assert_eq!(cgl_set_current_context(core::ptr::null_mut()), 0);
    assert_eq!(cgl_destroy_context(ctx), 0);
    cgl_release_pixel_format(pix);

    // Non-blocking event pump should return cleanly
    let _events = pump_events();

    hide_window(win_id);
    destroy_window(win_id);
}
