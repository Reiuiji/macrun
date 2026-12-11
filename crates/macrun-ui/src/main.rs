#![forbid(unsafe_code)]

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
        let reloaded = darwin_prefix::PrefixLayout::new(mac_root).read_security_settings();
        assert_eq!(reloaded.code_signing, CodeSigningMode::Strict);

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
