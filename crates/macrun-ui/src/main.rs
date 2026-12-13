#![forbid(unsafe_code)]

mod capture;
mod state;
mod views;

use rune::{App, AppSpec, ColorScheme};
use state::{ActiveTab, AppState};
use views::view;

fn main() {
    let spec = AppSpec::<AppState> {
        scenes: &[
            ("default", |s| *s = AppState::demo_state()),
            ("settings", |s| {
                *s = AppState::demo_state();
                s.tab = ActiveTab::Settings;
            }),
            ("new-mac", |s| {
                *s = AppState::demo_state();
                s.creating_mac = true;
            }),
            ("light", |s| {
                *s = AppState::demo_state();
                s.appearance = ColorScheme::Light;
            }),
        ],
        ..AppSpec::new("macrun — Native macOS Manager", (1080.0, 700.0), AppState::default, view)
    };

    rune::set_app_id("dev.macrun.manager");
    let app = App::new(spec).color_scheme(ColorScheme::System);
    let handle = app.handle();
    app.init(move || AppState::load_live(Some(handle)))
        .on_open_files(|s, files, _| s.install_paths(files.to_vec()))
        .run();
}

#[cfg(test)]
mod tests {
    use super::*;
    use darwin_sys::security::CodeSigningMode;
    use rune::{Env, Runtime};

    fn find_by_label(rt: &Runtime<AppState>, label: &str) -> (f32, f32) {
        let tree = rt.accessibility_tree();
        let (_, node) = tree
            .nodes
            .iter()
            .find(|(_, n)| n.label() == Some(label))
            .unwrap_or_else(|| panic!("missing accessible node with label '{label}'"));
        let r = node
            .bounds()
            .unwrap_or_else(|| panic!("node '{label}' has no bounds"));
        (((r.x0 + r.x1) * 0.5) as f32, ((r.y0 + r.y1) * 0.5) as f32)
    }

    #[test]
    fn headless_tabs_switch_between_apps_settings_and_console() {
        let mut rt = Runtime::new(
            AppState::demo_state(),
            view,
            (1080.0, 700.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);
        assert_eq!(rt.state.tab, ActiveTab::Apps);
        assert!(rt.find("app-card-0").is_some());

        let (lx, ly) = find_by_label(&rt, "Libraries");
        rt.pointer_down(lx, ly);
        rt.pointer_up(lx, ly);
        rt.frame(0.0);
        assert_eq!(rt.state.tab, ActiveTab::Libraries);
        assert!(rt.find("libraries-tab").is_some());
        assert!(rt.find("library-card-0").is_some());

        let (sx, sy) = find_by_label(&rt, "System Settings");
        rt.pointer_down(sx, sy);
        rt.pointer_up(sx, sy);
        rt.frame(0.0);
        assert_eq!(rt.state.tab, ActiveTab::Settings);
        assert!(rt.find("settings-scroll").is_some());

        let (cx, cy) = find_by_label(&rt, "Console");
        rt.pointer_down(cx, cy);
        rt.pointer_up(cx, cy);
        rt.frame(0.0);
        assert_eq!(rt.state.tab, ActiveTab::Console);
        assert!(rt.find("console-tab").is_some());
    }

    #[test]
    fn headless_library_variant_swap_buttons_and_notice() {
        let tmp = std::env::temp_dir().join(format!(
            "macrun_ui_lib_swap_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join("usr/lib/swift")).unwrap();
        std::fs::write(
            tmp.join("usr/lib/swift/libswiftCore.dylib"),
            b"\xcf\xfa\xed\xfe\x07\x00\x00\x01",
        )
        .unwrap();
        for i in 0..15 {
            std::fs::write(
                tmp.join(format!("usr/lib/swift/libswiftExtra{i}.dylib")),
                b"\xcf\xfa\xed\xfe\x07\x00\x00\x01",
            )
            .unwrap();
        }

        let mut st = AppState::demo_state();
        st.prefixes[0].root = tmp.clone();
        st.tab = ActiveTab::Libraries;
        let mut rt = Runtime::new(st, view, (1080.0, 900.0), Env::new(true, 1.0));
        rt.frame(0.0);

        assert!(rt.find("library-variant-swap-card").is_some());
        assert!(rt.find("override-row-15").is_some(), "full list >12 rows must render");
        let (sx, sy) = find_by_label(&rt, "Enable All Swift");
        rt.pointer_down(sx, sy);
        rt.pointer_up(sx, sy);
        rt.frame(0.0);
        let (rx, ry) = find_by_label(&rt, "Use macrun Rust");
        rt.pointer_down(rx, ry);
        rt.pointer_up(rx, ry);
        rt.frame(0.0);

        let overrides = AppState::read_lib_overrides(&tmp);
        assert!(
            overrides.iter().any(|(k, v)| k == "libswiftCore.dylib" && v == "native"),
            "clicking 'Use macrun Rust' should persist native override"
        );

        let (ax, ay) = find_by_label(&rt, "Use Apple / Prefix Mach-O");
        rt.pointer_down(ax, ay);
        rt.pointer_up(ax, ay);
        rt.frame(0.0);

        let overrides = AppState::read_lib_overrides(&tmp);
        assert!(
            overrides.iter().any(|(k, v)| k == "libswiftCore.dylib" && v == "macho"),
            "clicking 'Use Apple / Prefix Mach-O' should persist macho override"
        );

        assert!(rt.find("font-variant-swap-card").is_some());
        assert_eq!(AppState::read_font_mode(&tmp), "oss");
        let (afx, afy) = find_by_label(&rt, "Use Apple Font");
        rt.pointer_down(afx, afy);
        rt.pointer_up(afx, afy);
        rt.frame(0.0);
        assert_eq!(AppState::read_font_mode(&tmp), "apple");

        let (ofx, ofy) = find_by_label(&rt, "Use OSS Font");
        rt.pointer_down(ofx, ofy);
        rt.pointer_up(ofx, ofy);
        rt.frame(0.0);
        assert_eq!(AppState::read_font_mode(&tmp), "oss");

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn headless_create_native_mac_modal_and_security_toggle() {
        let tmp = std::env::temp_dir().join(format!(
            "macrun_ui_headless_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);

        let mut init_state = AppState::load_from_dir(tmp.clone());
        init_state.new_mac_name = rune::TextEdit::new("NativeTestMac");

        let mut rt = Runtime::new(init_state, view, (1080.0, 1200.0), Env::new(true, 1.0));
        rt.frame(0.0);
        assert!(rt.state.prefixes.is_empty());

        let (nx, ny) = rt.find("new-mac-btn").expect("+ New button");
        rt.pointer_down(nx, ny);
        rt.pointer_up(nx, ny);
        rt.frame(0.0);
        assert!(rt.state.creating_mac);
        assert!(rt.find("new-mac-dialog").is_some());

        rt.update(|s, _| s.new_mac_name = rune::TextEdit::new("NativeTestMac"));
        rt.frame(0.0);

        let (cx, cy) = rt.find("create-mac-submit-btn").expect("Create Mac button");
        rt.pointer_down(cx, cy);
        rt.pointer_up(cx, cy);
        rt.frame(0.0);
        assert!(!rt.state.creating_mac);
        assert_eq!(rt.state.prefixes.len(), 1);

        let mac_root = tmp.join("NativeTestMac");
        assert!(mac_root.join("Applications").is_dir());
        assert!(mac_root.join("Library").is_dir());
        assert!(!mac_root.join("drive_c").exists());
        assert!(!mac_root.join("windows").exists());

        // Switch to System Settings and toggle Code Signing -> Strict
        let (sx, sy) = find_by_label(&rt, "System Settings");
        rt.pointer_down(sx, sy);
        rt.pointer_up(sx, sy);
        rt.frame(0.0);

        let (px, py) = find_by_label(&rt, "Strict");
        rt.pointer_down(px, py);
        rt.pointer_up(px, py);
        rt.frame(0.0);

        assert_eq!(
            rt.state.current().unwrap().security.code_signing,
            CodeSigningMode::Strict
        );
        let reloaded = darwin_prefix::PrefixLayout::new(mac_root.clone()).read_security_settings();
        assert_eq!(reloaded.code_signing, CodeSigningMode::Strict);

        // Toggle Display Backend: Wayland -> X11 -> Auto and verify persistence in macrun.toml
        assert_eq!(
            rt.state.current().unwrap().display_backend,
            darwin_prefix::DisplayBackendMode::Auto
        );
        let (wx, wy) = find_by_label(&rt, "Wayland");
        rt.pointer_down(wx, wy);
        rt.pointer_up(wx, wy);
        rt.frame(0.0);
        assert_eq!(
            rt.state.current().unwrap().display_backend,
            darwin_prefix::DisplayBackendMode::Wayland
        );
        assert_eq!(
            darwin_prefix::PrefixLayout::new(mac_root.clone()).read_display_backend(),
            darwin_prefix::DisplayBackendMode::Wayland
        );

        let (xx, xy) = find_by_label(&rt, "X11");
        rt.pointer_down(xx, xy);
        rt.pointer_up(xx, xy);
        rt.frame(0.0);
        assert_eq!(
            rt.state.current().unwrap().display_backend,
            darwin_prefix::DisplayBackendMode::X11
        );
        assert_eq!(
            darwin_prefix::PrefixLayout::new(mac_root.clone()).read_display_backend(),
            darwin_prefix::DisplayBackendMode::X11
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn headless_analyze_doctor_and_copy_report_buttons_and_state() {
        let mut rt = Runtime::new(
            AppState::demo_state(),
            view,
            (1080.0, 700.0),
            Env::new(true, 1.0),
        );
        rt.frame(0.0);

        // Existing keys must remain intact
        assert!(rt.find("new-mac-btn").is_some());
        assert!(rt.find("app-card-0").is_some());

        // Clicking "Analyze" button on app-card-0 invokes analyze_app -> switches to Console & logs command
        let (ax, ay) = find_by_label(&rt, "Analyze");
        rt.pointer_down(ax, ay);
        rt.pointer_up(ax, ay);
        rt.frame(0.0);

        assert_eq!(rt.state.tab, ActiveTab::Console);
        assert!(rt.find("console-tab").is_some());
        assert!(
            rt.state
                .console_lines
                .iter()
                .any(|l| l.contains("analyze") && l.contains("--monitor") && l.contains("--timeout 15")),
            "expected analyze --monitor command in console_lines: {:?}",
            rt.state.console_lines
        );

        // Clicking "Doctor" button on Console toolbar invokes run_doctor -> logs doctor --latest command
        let (dx, dy) = find_by_label(&rt, "Doctor");
        rt.pointer_down(dx, dy);
        rt.pointer_up(dx, dy);
        rt.frame(0.0);

        assert!(
            rt.state
                .console_lines
                .iter()
                .any(|l| l.contains("doctor") && l.contains("--latest")),
            "expected doctor --latest command in console_lines: {:?}",
            rt.state.console_lines
        );

        // Clicking "Copy Report" when last_report is populated copies cleanly and sets confirmation banner
        rt.update(|s, _| {
            s.last_report = Some(
                "--- BEGIN MACRUN CRASH REPORT ---\nVerdict: CRASHED\n--- END MACRUN CRASH REPORT ---"
                    .to_string(),
            );
        });
        rt.frame(0.0);

        let (cx, cy) = find_by_label(&rt, "Copy Report");
        rt.pointer_down(cx, cy);
        rt.pointer_up(cx, cy);
        rt.frame(0.0);

        assert_eq!(
            rt.state.status_banner.as_ref().map(|(err, msg)| (*err, msg.as_str())),
            Some((false, "Copied diagnostic report to clipboard."))
        );

        // Direct AppState::analyze_app and run_doctor when no prefix is selected
        let mut empty = AppState::default();
        assert!(empty.last_report.is_none());
        empty.analyze_app(
            "Dummy".to_string(),
            std::path::PathBuf::from("/tmp/Dummy.app"),
        );
        assert!(empty.status_banner.as_ref().is_some_and(|(is_err, _)| *is_err));
        empty.run_doctor();
        assert_eq!(empty.tab, ActiveTab::Console);
    }
}
