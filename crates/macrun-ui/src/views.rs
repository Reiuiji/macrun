use std::path::{Path, PathBuf};

use darwin_prefix::{DisplayBackendMode, InstalledApp, PrefixSummary};
use darwin_sys::mounts::UserDirsMode;
use darwin_sys::os_version::MacOsVersionProfile;
use darwin_sys::security::{CodeSigningMode, KeychainMode, TrustCertsMode};
use rune::tok::{self, radius, space, type_};
use rune::{Color, ColorScheme, Cursor, Cx, El, FileDialogOptions, ScrollSpec, TextStyle, Tx, col, el, row, text};
use rune_kit::{Badge, BadgeVariant, Button, ButtonVariant, ControlSize, Divider, Kit, SegmentedControl, TextInput};

use crate::state::{ActiveTab, AppState, ConsoleView};

const SPACE_4: f32 = 16.0;
const SPACE_5: f32 = 20.0;
const CAPTION_FONT: TextStyle = TextStyle::new(11.5, 400.0);
const MONO_FONT: TextStyle = TextStyle::new(12.0, 400.0).mono();

fn shorten_home_path(path: &Path) -> String {
    if let Ok(home) = std::env::var("HOME") {
        if !home.is_empty() {
            if let Ok(rest) = path.strip_prefix(&home) {
                if rest.as_os_str().is_empty() {
                    return "~".to_string();
                }
                return format!("~/{}", rest.display());
            }
        }
    }
    path.display().to_string()
}

fn virtual_app_path(summary: &PrefixSummary, bundle_path: &Path) -> String {
    let macos_root = if summary.is_legacy_nested {
        summary.root.join("macos")
    } else {
        summary.root.clone()
    };
    if let Ok(rel) = bundle_path.strip_prefix(&macos_root) {
        return format!("/{}", rel.display());
    }
    shorten_home_path(bundle_path)
}

#[derive(Clone, Copy)]
struct Palette {
    t: tok::Theme,
    accent: Color,
    hair: f32,
    dark: bool,
}

pub fn view(s: &AppState, cx: &mut Cx<AppState>) -> El {
    let dark = match s.appearance {
        ColorScheme::System => cx.system_dark(),
        ColorScheme::Light => false,
        ColorScheme::Dark => true,
    };
    let t = tok::theme(dark);
    let accent = tok::accent(4, dark); // macOS blue-indigo accent
    let mut kit = Kit::neutral(dark);
    kit.c.bg_accent = accent;
    kit.c.border_focus = accent;

    let pal = Palette {
        t,
        accent,
        hair: 1.0 / cx.env().scale.max(1.0),
        dark,
    };

    let body = row()
        .key("root-split")
        .w_full()
        .h_full()
        .fill(t.bg)
        .child(sidebar(s, &kit, pal))
        .child(detail_pane(s, &kit, pal));

    let mut root = el().key("root-stack").w_full().h_full().child(body);
    if s.creating_mac {
        root = root.child(new_mac_modal(s, &kit, pal));
    }
    root
}

fn sidebar(s: &AppState, kit: &Kit, pal: Palette) -> El {
    let header = col()
        .w_full()
        .gap(space::S2)
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .child(
                    col()
                        .gap(2.0)
                        .child(text("macrun").font(type_::TITLE).color(pal.t.text))
                        .child(
                            text("Native macOS Manager")
                                .font(CAPTION_FONT)
                                .color(pal.t.text_secondary),
                        ),
                )
                .child(
                    Button::new("+ New")
                        .variant(ButtonVariant::Contrast)
                        .control_size(ControlSize::Regular)
                        .on_press(|s: &mut AppState| s.open_create_modal())
                        .build(kit)
                        .key("new-mac-btn"),
                ),
        )
        .child(Divider::horizontal().build(kit));

    let mut list = col().key("prefix-list").w_full().gap(space::S1);
    if s.prefixes.is_empty() {
        list = list.child(
            col()
                .w_full()
                .padding(space::S3)
                .radius(radius::MD)
                .fill(pal.t.card)
                .border(pal.hair, pal.t.card_border)
                .gap(4.0)
                .child(text("No Macs yet").font(type_::LABEL).color(pal.t.text))
                .child(
                    text("Click + New to create a pure native macOS environment.")
                        .w_full()
                        .wrap()
                        .font(CAPTION_FONT)
                        .color(pal.t.text_secondary),
                ),
        );
    } else {
        for (idx, p) in s.prefixes.iter().enumerate() {
            let selected = idx == s.selected;
            let legacy = p.is_legacy_nested || p.has_wine_compat;
            let meta = format!(
                "macOS {} {} · {} app{}",
                p.profile.product_version(),
                p.profile.marketing_name,
                p.apps.len(),
                if p.apps.len() == 1 { "" } else { "s" }
            );
            let mut top_row = row()
                .w_full()
                .justify_between()
                .center_y()
                .gap(space::S1)
                .child(
                    text(p.name.clone())
                        .grow(1.0)
                        .truncate()
                        .font(type_::LABEL)
                        .color(pal.t.text),
                );
            if s.active_session
                .as_ref()
                .is_some_and(|a| a.prefix_root == p.root)
            {
                top_row = top_row.child(
                    Badge::new("Running")
                        .variant(BadgeVariant::Success)
                        .build(kit),
                );
            }
            if legacy {
                top_row = top_row.child(
                    Badge::new("Legacy")
                        .variant(BadgeVariant::Warning)
                        .build(kit),
                );
            }

            let card = col()
                .key(format!("mac-item-{idx}"))
                .role("button")
                .label(format!("Select {}", p.name))
                .focusable(true)
                .cursor(Cursor::Pointer)
                .w_full()
                .px(space::S3)
                .py(space::S2)
                .gap(3.0)
                .radius(radius::MD)
                .fill(if selected {
                    pal.accent.alpha(if pal.dark { 0.22 } else { 0.14 })
                } else {
                    Color::TRANSPARENT
                })
                .border(
                    pal.hair,
                    if selected {
                        pal.accent.alpha(0.65)
                    } else {
                        Color::TRANSPARENT
                    },
                )
                .hover(pal.t.hover)
                .press(pal.t.press)
                .child(top_row)
                .child(
                    text(meta)
                        .w_full()
                        .truncate()
                        .font(CAPTION_FONT)
                        .color(pal.t.text_secondary),
                )
                .on_press(move |s: &mut AppState| s.select_prefix(idx));

            list = list.child(card);
        }
    }

    let scheme_idx = match s.appearance {
        ColorScheme::System => 0,
        ColorScheme::Light => 1,
        ColorScheme::Dark => 2,
    };
    let footer = col()
        .w_full()
        .gap(space::S2)
        .child(Divider::horizontal().build(kit))
        .child(
            row()
                .w_full()
                .justify_between()
                .center_y()
                .gap(space::S2)
                .child(
                    SegmentedControl::new(&["Auto", "Light", "Dark"], Some(scheme_idx))
                        .fit()
                        .on_pick(|s: &mut AppState, idx, tx| {
                            s.appearance = match idx {
                                1 => ColorScheme::Light,
                                2 => ColorScheme::Dark,
                                _ => ColorScheme::System,
                            };
                            tx.set_color_scheme(s.appearance);
                        })
                        .build(kit),
                )
                .child(
                    Button::new("Refresh")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Regular)
                        .on_press(|s: &mut AppState| s.refresh_prefixes())
                        .build(kit),
                ),
        );

    col()
        .key("sidebar")
        .w(276.0)
        .h_full()
        .padding(SPACE_4)
        .gap(space::S3)
        .fill(pal.t.card)
        .border(pal.hair, pal.t.card_border)
        .child(header)
        .child(list.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
        .child(footer)
}

fn detail_pane(s: &AppState, kit: &Kit, pal: Palette) -> El {
    let Some(summary) = s.current().cloned() else {
        return empty_state(s, kit, pal);
    };

    let tab_idx = match s.tab {
        ActiveTab::Apps => 0,
        ActiveTab::Libraries => 1,
        ActiveTab::Settings => 2,
        ActiveTab::Console => 3,
    };

    let tabs = SegmentedControl::new(
        &["Applications", "Libraries", "System Settings", "Console"],
        Some(tab_idx),
    )
    .fit()
    .as_tabs()
    .on_pick(|s: &mut AppState, idx, _| {
        s.tab = match idx {
            1 => ActiveTab::Libraries,
            2 => ActiveTab::Settings,
            3 => ActiveTab::Console,
            _ => ActiveTab::Apps,
        };
    })
    .build(kit)
    .key("main-tabs");

    let mut content = col()
        .key("detail-pane")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .padding(SPACE_5)
        .gap(SPACE_4)
        .child(prefix_header(&summary, kit, pal).key("prefix-header"));

    if let Some(ref active) = s.active_session {
        content = content.child(running_session_bar(active, kit, pal));
    } else if let Some(ref busy) = s.busy_label {
        content = content.child(banner(pal, false, busy).key("busy-banner"));
    }
    if let Some((is_err, ref msg)) = s.status_banner {
        content = content.child(banner(pal, is_err, msg).key("status-banner"));
    }

    let capture_btn = Button::new("Capture / Debug")
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Regular)
        .disabled(s.capturing_debug)
        .on_press(|s: &mut AppState| s.capture_debug_snapshot())
        .build(kit)
        .key("capture-debug-btn");

    content = content.child(
        row()
            .key("tabs-row")
            .w_full()
            .justify_between()
            .center_y()
            .gap(space::S2)
            .child(tabs)
            .child(capture_btn),
    );

    let body = match s.tab {
        ActiveTab::Apps => apps_tab(s, &summary, kit, pal),
        ActiveTab::Libraries => libraries_tab(s, &summary, kit, pal),
        ActiveTab::Settings => settings_tab(s, &summary, kit, pal),
        ActiveTab::Console => console_tab(s, kit, pal),
    };

    content
        .child(body.grow(1.0).min_h(0.0))
        .on_drop_hover(|s: &mut AppState, over, _| s.drop_hover = over)
        .on_drop_files(|s: &mut AppState, paths, _| {
            s.drop_hover = false;
            s.install_paths(paths.to_vec());
        })
}

fn empty_state(s: &AppState, kit: &Kit, pal: Palette) -> El {
    let mut box_col = col()
        .w(440.0)
        .padding(space::S6)
        .gap(space::S3)
        .center()
        .radius(radius::LG)
        .fill(pal.t.card)
        .border(pal.hair, pal.t.card_border)
        .child(text("No macOS Environment Selected").font(type_::TITLE).color(pal.t.text))
        .child(
            text("Create a standalone native Mac folder (Applications, Library, System, Users, Volumes) with zero Wine or drive_c files.")
                .w_full()
                .wrap()
                .font(type_::BODY)
                .color(pal.t.text_secondary),
        )
        .child(
            Button::new("Create Native Mac")
                .variant(ButtonVariant::Contrast)
                .control_size(ControlSize::Large)
                .on_press(|s: &mut AppState| s.open_create_modal())
                .build(kit),
        );
    if let Some((is_err, ref msg)) = s.status_banner {
        box_col = box_col.child(banner(pal, is_err, msg));
    }
    col()
        .key("empty-state")
        .grow(1.0)
        .h_full()
        .center()
        .padding(space::S6)
        .child(box_col)
}

fn prefix_header(summary: &PrefixSummary, kit: &Kit, pal: Palette) -> El {
    let layout_badge = if summary.has_wine_compat || summary.is_legacy_nested {
        Badge::new("Legacy Wine-compat")
            .variant(BadgeVariant::Warning)
            .build(kit)
    } else {
        Badge::new("Native macOS")
            .variant(BadgeVariant::Success)
            .build(kit)
    };

    let os_subtitle = format!(
        "macOS {} {} (Build {}, Darwin {})",
        summary.profile.product_version(),
        summary.profile.marketing_name,
        summary.profile.build_version,
        summary.profile.darwin_release,
    );
    let root_subtitle = shorten_home_path(&summary.root);

    let apps_dir = summary.root.join(if summary.is_legacy_nested {
        "macos/Applications"
    } else {
        "Applications"
    });

    let mut actions = row()
        .gap(space::S2)
        .center_y()
        .child(
            Button::new("Install Setup...")
                .variant(ButtonVariant::Contrast)
                .control_size(ControlSize::Regular)
                .on_press(|_: &mut AppState, tx: &mut Tx| {
                    let options = FileDialogOptions {
                        title: "Select macOS .pkg, .dmg, .zip, or .app".into(),
                        ..Default::default()
                    };
                    tx.open_files(options, |s: &mut AppState, result, _| match result {
                        Ok(Some(files)) => s.install_paths(files),
                        Ok(None) => {}
                        Err(e) => s.set_banner(true, format!("File dialog error: {e}")),
                    });
                })
                .build(kit),
        )
        .child(
            Button::new("Open Folder")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Regular)
                .on_press(move |s: &mut AppState, tx: &mut Tx| {
                    let target = if apps_dir.exists() {
                        apps_dir.clone()
                    } else {
                        s.current_root().unwrap_or_else(|| PathBuf::from("."))
                    };
                    if let Err(e) = tx.reveal_path(target) {
                        s.set_banner(true, format!("Could not open folder: {e}"));
                    }
                })
                .build(kit),
        );

    if summary.has_wine_compat || summary.is_legacy_nested {
        actions = actions.child(
            Button::new("Migrate to Native")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Regular)
                .on_press(|s: &mut AppState| s.migrate_selected_to_native())
                .build(kit),
        );
    }

    let top_row = row()
        .w_full()
        .justify_between()
        .center_y()
        .gap(space::S3)
        .child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .center_y()
                .gap(space::S2)
                .child(
                    text(summary.name.clone())
                        .truncate()
                        .font(type_::TITLE)
                        .color(pal.t.text),
                )
                .child(layout_badge),
        )
        .child(actions);

    col()
        .w_full()
        .gap(4.0)
        .child(top_row)
        .child(
            text(os_subtitle)
                .w_full()
                .truncate()
                .font(CAPTION_FONT)
                .color(pal.t.text_secondary),
        )
        .child(
            text(root_subtitle)
                .w_full()
                .truncate_middle()
                .font(CAPTION_FONT)
                .color(pal.t.text_secondary),
        )
}

fn banner(pal: Palette, is_err: bool, msg: &str) -> El {
    let accent = if is_err {
        Color { r: 0.92, g: 0.34, b: 0.34, a: 1.0 }
    } else {
        pal.accent
    };
    row()
        .w_full()
        .px(space::S3)
        .py(space::S2)
        .radius(radius::MD)
        .fill(accent.alpha(0.14))
        .border(pal.hair, accent.alpha(0.45))
        .child(text(msg.to_string()).w_full().wrap().font(type_::LABEL).color(pal.t.text))
}

fn running_session_bar(active: &crate::state::ActiveSession, kit: &Kit, pal: Palette) -> El {
    let green = Color { r: 0.22, g: 0.78, b: 0.45, a: 1.0 };
    row()
        .key("running-session-bar")
        .w_full()
        .px(SPACE_4)
        .py(space::S2)
        .gap(space::S3)
        .radius(radius::MD)
        .justify_between()
        .center_y()
        .fill(green.alpha(0.14))
        .border(pal.hair, green.alpha(0.55))
        .child(
            row()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .center_y()
                .gap(space::S2)
                .child(
                    Badge::new("Running")
                        .variant(BadgeVariant::Success)
                        .build(kit),
                )
                .child(
                    text(format!(
                        "Running '{}'... (PID {}) in {}",
                        active.app_name, active.pid, active.prefix_name
                    ))
                    .truncate()
                    .font(type_::LABEL)
                    .color(pal.t.text),
                ),
        )
        .child(
            row()
                .gap(space::S2)
                .center_y()
                .child(
                    Button::new("Close")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Regular)
                        .on_press(|s: &mut AppState| s.close_active_session())
                        .build(kit)
                        .key("running-close-btn"),
                )
                .child(
                    Button::new("Kill")
                        .variant(ButtonVariant::Danger)
                        .control_size(ControlSize::Regular)
                        .on_press(|s: &mut AppState| s.kill_active_session())
                        .build(kit)
                        .key("running-kill-btn"),
                ),
        )
}

fn apps_tab(s: &AppState, summary: &PrefixSummary, kit: &Kit, pal: Palette) -> El {
    let drop_zone = row()
        .key("drop-zone")
        .w_full()
        .px(SPACE_4)
        .py(space::S3)
        .radius(radius::MD)
        .justify_between()
        .center_y()
        .fill(if s.drop_hover {
            pal.accent.alpha(0.16)
        } else {
            pal.t.card
        })
        .border(
            if s.drop_hover { 1.5 } else { pal.hair },
            if s.drop_hover {
                pal.accent
            } else {
                pal.t.card_border
            },
        )
        .child(
            col()
                .gap(2.0)
                .child(
                    text(if s.drop_hover {
                        "Drop installer to install into /Applications"
                    } else {
                        "Drop a .pkg, .dmg, .zip, or .app here — or click Install Setup..."
                    })
                    .font(type_::LABEL)
                    .color(pal.t.text),
                )
                .child(
                    text("Extracts directly into native Applications/ and Library/ with no Wine layer.")
                        .font(CAPTION_FONT)
                        .color(pal.t.text_secondary),
                ),
        );

    let mut list = col().key("apps-list").w_full().gap(space::S2);
    if summary.apps.is_empty() {
        list = list.child(
            col()
                .w_full()
                .padding(SPACE_5)
                .gap(4.0)
                .radius(radius::MD)
                .fill(pal.t.card)
                .border(pal.hair, pal.t.card_border)
                .child(
                    text("No applications installed yet")
                        .font(type_::LABEL)
                        .color(pal.t.text),
                )
                .child(
                    text("Use 'Install Setup...' above or drop a macOS .pkg / .dmg / .zip archive onto this window.")
                        .w_full()
                        .wrap()
                        .font(CAPTION_FONT)
                        .color(pal.t.text_secondary),
                ),
        );
    } else {
        for (idx, app) in summary.apps.iter().enumerate() {
            list = list.child(app_card(s, idx, summary, app, kit, pal));
        }
    }

    col()
        .w_full()
        .h_full()
        .gap(space::S3)
        .child(drop_zone)
        .child(list.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
}

fn libraries_tab(s: &AppState, summary: &PrefixSummary, kit: &Kit, pal: Palette) -> El {
    let layout = darwin_prefix::PrefixLayout::new(summary.root.clone());
    let statuses = darwin_prefix::list_prefix_libraries(&layout);
    let active_dylibs = darwin_prefix::list_installed_macho_dylibs(&layout);
    let busy = s.busy_label.is_some();

    let header = row()
        .w_full()
        .px(SPACE_4)
        .py(space::S3)
        .radius(radius::MD)
        .justify_between()
        .center_y()
        .gap(space::S3)
        .fill(pal.t.card)
        .border(pal.hair, pal.t.card_border)
        .child(
            col()
                .grow(1.0)
                .min_w(0.0)
                .gap(2.0)
                .child(
                    text("Open-Source Darwin Runtime Libraries")
                        .font(type_::LABEL)
                        .color(pal.t.text),
                )
                .child(
                    text("Install real Mach-O runtimes (like Swift from swift.org) into this Mac's /usr/lib/swift/ so apps run them natively on top of macrun's system ABI.")
                        .w_full()
                        .wrap()
                        .font(CAPTION_FONT)
                        .color(pal.t.text_secondary),
                ),
        )
        .child(
            Button::new("Install Local .dylib / .pkg...")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Regular)
                .disabled(busy)
                .on_press(|_s: &mut AppState, tx: &mut Tx| {
                    let options = FileDialogOptions {
                        title: "Select Darwin Mach-O .dylib, .pkg, .dmg, or .zip".into(),
                        ..Default::default()
                    };
                    tx.open_files(options, |s: &mut AppState, result, _| match result {
                        Ok(Some(files)) => {
                            if let Some(first) = files.into_iter().next() {
                                s.install_local_library(first);
                            }
                        }
                        Ok(None) => {}
                        Err(e) => s.set_banner(true, format!("File dialog error: {e}")),
                    });
                })
                .build(kit),
        );

    let overrides_map = AppState::read_lib_overrides(&summary.root);
    let override_for = |lib_name: &str| -> Option<&str> {
        let base_no_ext = lib_name.strip_suffix(".dylib").unwrap_or(lib_name);
        overrides_map.iter().find_map(|(k, v)| {
            if k.eq_ignore_ascii_case(lib_name) || k.eq_ignore_ascii_case(base_no_ext) {
                Some(v.as_str())
            } else {
                None
            }
        })
    };

    let mut list = col().key("libraries-list").w_full().gap(space::S2);
    for (idx, st) in statuses.iter().enumerate() {
        let id = st.entry.id;
        let status_badge = if st.installed_in_prefix {
            Badge::new(format!("Installed ({} dylibs)", st.installed_files))
                .variant(BadgeVariant::Success)
                .build(kit)
        } else if st.cached {
            Badge::new("Cached").variant(BadgeVariant::Subtle).build(kit)
        } else {
            Badge::new(format!("~{} MB", st.entry.approx_download_mb))
                .variant(BadgeVariant::Neutral)
                .build(kit)
        };

        let action_btn = if st.installed_in_prefix {
            let pkg_files = darwin_prefix::list_catalog_library_files(&layout, id);
            let pkg_all_macho = !pkg_files.is_empty()
                && pkg_files.iter().all(|f| override_for(f) != Some("native"));
            row()
                .gap(space::S2)
                .center_y()
                .child(
                    Button::new("Use Libraries")
                        .variant(if pkg_all_macho {
                            ButtonVariant::Contrast
                        } else {
                            ButtonVariant::Outline
                        })
                        .control_size(ControlSize::Regular)
                        .disabled(busy)
                        .on_press(move |s: &mut AppState| s.use_catalog_library(id, !pkg_all_macho))
                        .build(kit),
                )
                .child(
                    Button::new("Remove")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Regular)
                        .disabled(busy)
                        .on_press(move |s: &mut AppState| s.remove_catalog_library(id))
                        .build(kit),
                )
        } else {
            row().child(
                Button::new(if st.cached { "Install (Cached)" } else { "Download & Install" })
                    .variant(ButtonVariant::Contrast)
                    .control_size(ControlSize::Regular)
                    .disabled(busy)
                    .on_press(move |s: &mut AppState| s.install_catalog_library(id))
                    .build(kit),
            )
        };

        let card = row()
            .key(format!("library-card-{idx}"))
            .w_full()
            .px(SPACE_4)
            .py(space::S3)
            .radius(radius::MD)
            .justify_between()
            .center_y()
            .gap(space::S3)
            .fill(pal.t.card)
            .border(pal.hair, pal.t.card_border)
            .child(
                col()
                    .grow(1.0)
                    .min_w(0.0)
                    .gap(3.0)
                    .child(
                        row()
                            .center_y()
                            .gap(space::S2)
                            .child(text(st.entry.name).font(type_::LABEL).color(pal.t.text))
                            .child(status_badge),
                    )
                    .child(
                        text(st.entry.description)
                            .w_full()
                            .wrap()
                            .font(CAPTION_FONT)
                            .color(pal.t.text_secondary),
                    )
                    .child(
                        text(format!("Source: {}  ->  /{}", st.entry.homepage, st.entry.dest_rel))
                            .font(MONO_FONT)
                            .color(pal.t.text_secondary),
                    ),
            )
            .child(action_btn);

        list = list.child(card);
    }

    let all_forced_native = !active_dylibs.is_empty()
        && active_dylibs.iter().all(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .and_then(&override_for)
                == Some("native")
        });
    let swift_dylibs: Vec<&PathBuf> = active_dylibs
        .iter()
        .filter(|p| {
            let is_swift_dir = p.parent().and_then(|d| d.file_name()).and_then(|n| n.to_str()) == Some("swift");
            let is_swift_name = p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("libswift"));
            is_swift_dir || is_swift_name
        })
        .collect();
    let all_swift_macho = !swift_dylibs.is_empty()
        && swift_dylibs.iter().all(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .and_then(&override_for)
                != Some("native")
        });
    let native_count = active_dylibs
        .iter()
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .and_then(&override_for)
                == Some("native")
        })
        .count();
    let macho_count = active_dylibs.len().saturating_sub(native_count);

    // --- Font Variant Testing (OSS Font vs. User-Supplied Apple System Font) ---
    let font_mode = AppState::read_font_mode(&summary.root);
    let installed_fonts = AppState::list_installed_apple_fonts(&summary.root);
    let is_apple_font = font_mode == "apple";
    let mut font_card = col()
        .key("font-variant-swap-card")
        .w_full()
        .px(SPACE_4)
        .py(space::S3)
        .radius(radius::MD)
        .gap(space::S2)
        .fill(pal.t.card)
        .border(pal.hair, pal.t.card_border)
        .child(
            col()
                .w_full()
                .gap(space::S2)
                .child(
                    col()
                        .w_full()
                        .gap(2.0)
                        .child(
                            row()
                                .center_y()
                                .gap(space::S2)
                                .child(
                                    text("System Fonts — OSS Font vs. Apple System Font")
                                        .font(type_::LABEL)
                                        .color(pal.t.text),
                                )
                                .child(
                                    Badge::new(if is_apple_font {
                                        "Apple Font"
                                    } else {
                                        "OSS Font (Noto / Liberation)"
                                    })
                                    .variant(if is_apple_font {
                                        BadgeVariant::Success
                                    } else {
                                        BadgeVariant::Subtle
                                    })
                                    .build(kit),
                                ),
                        )
                        .child(
                            text("Swap between crisp open-source Linux fonts (Noto Sans / Liberation Sans) and user-supplied Apple fonts (SF Pro / Helvetica Neue).")
                                .w_full()
                                .wrap()
                                .font(CAPTION_FONT)
                                .color(pal.t.text_secondary),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .gap(space::S2)
                        .center_y()
                        .child(
                            Button::new("Use OSS Font")
                                .variant(if !is_apple_font {
                                    ButtonVariant::Contrast
                                } else {
                                    ButtonVariant::Outline
                                })
                                .control_size(ControlSize::Regular)
                                .disabled(busy)
                                .on_press(|s: &mut AppState| s.set_font_mode("oss"))
                                .build(kit),
                        )
                        .child(
                            Button::new("Use Apple Font")
                                .variant(if is_apple_font {
                                    ButtonVariant::Contrast
                                } else {
                                    ButtonVariant::Outline
                                })
                                .control_size(ControlSize::Regular)
                                .disabled(busy)
                                .on_press(|s: &mut AppState| s.set_font_mode("apple"))
                                .build(kit),
                        )
                        .child(
                            Button::new("Install Apple Font...")
                                .variant(ButtonVariant::Outline)
                                .control_size(ControlSize::Regular)
                                .disabled(busy)
                                .on_press(|_s: &mut AppState, tx: &mut Tx| {
                                    let options = FileDialogOptions {
                                        title: "Select Apple Font (.ttf, .otf, or .ttc)".into(),
                                        ..Default::default()
                                    };
                                    tx.open_files(options, |s: &mut AppState, result, _| match result {
                                        Ok(Some(files)) => {
                                            for f in files {
                                                s.install_local_apple_font(f);
                                            }
                                        }
                                        Ok(None) => {}
                                        Err(e) => s.set_banner(true, format!("File dialog error: {e}")),
                                    });
                                })
                                .build(kit),
                        ),
                ),
        )
        .child(
            col()
                .w_full()
                .px(space::S3)
                .py(space::S2)
                .radius(radius::SM)
                .fill(pal.t.bg)
                .border(pal.hair, pal.t.card_border)
                .child(
                    text("Note (Bring Your Own Apple Fonts): macrun does not bundle proprietary Apple fonts (SF Pro, Helvetica Neue). Anyone testing Apple font mode must provide their own .ttf/.otf/.ttc files into /System/Library/Fonts/ using 'Install Apple Font...'.")
                        .w_full()
                        .wrap()
                        .font(CAPTION_FONT)
                        .color(pal.t.text_secondary),
                ),
        );

    if installed_fonts.is_empty() {
        font_card = font_card.child(
            text("No user-supplied Apple fonts installed in /System/Library/Fonts/ yet (OSS fallback active).")
                .font(CAPTION_FONT)
                .color(pal.t.text_secondary),
        );
    } else {
        font_card = font_card.child(
            text(format!(
                "Installed prefix fonts ({}): {}",
                installed_fonts.len(),
                installed_fonts.iter().take(6).cloned().collect::<Vec<_>>().join(", ")
            ))
            .font(MONO_FONT)
            .color(pal.t.text_secondary),
        );
    }

    let mut overrides_card = col()
        .key("library-variant-swap-card")
        .w_full()
        .px(SPACE_4)
        .py(space::S3)
        .radius(radius::MD)
        .gap(space::S2)
        .fill(pal.t.card)
        .border(pal.hair, pal.t.card_border)
        .child(
            col()
                .w_full()
                .gap(space::S2)
                .child(
                    col()
                        .w_full()
                        .gap(2.0)
                        .child(
                            text(format!(
                                "Library Variant Testing — macrun Rust vs. Apple / Prefix Mach-O ({} total: {} Mach-O, {} Rust)",
                                active_dylibs.len(),
                                macho_count,
                                native_count
                            ))
                            .w_full()
                            .wrap()
                            .font(type_::LABEL)
                            .color(pal.t.text),
                        )
                        .child(
                            text("Swap between macrun's built-in Rust libraries and user-supplied Apple/Mach-O binaries for A/B compatibility testing.")
                                .w_full()
                                .wrap()
                                .font(CAPTION_FONT)
                                .color(pal.t.text_secondary),
                        ),
                )
                .child(
                    row()
                        .w_full()
                        .gap(space::S2)
                        .center_y()
                        .child(
                            Button::new("Enable All Swift")
                                .variant(if all_swift_macho {
                                    ButtonVariant::Contrast
                                } else {
                                    ButtonVariant::Outline
                                })
                                .control_size(ControlSize::Regular)
                                .disabled(busy || swift_dylibs.is_empty())
                                .on_press(|s: &mut AppState| s.set_swift_libs_mode(true))
                                .build(kit),
                        )
                        .child(
                            Button::new("Use macrun Rust")
                                .variant(if all_forced_native {
                                    ButtonVariant::Contrast
                                } else {
                                    ButtonVariant::Outline
                                })
                                .control_size(ControlSize::Regular)
                                .disabled(busy)
                                .on_press(|s: &mut AppState| s.swap_all_installed_libs(true))
                                .build(kit),
                        )
                        .child(
                            Button::new("Use Apple / Prefix Mach-O")
                                .variant(if !all_forced_native && !active_dylibs.is_empty() {
                                    ButtonVariant::Contrast
                                } else {
                                    ButtonVariant::Outline
                                })
                                .control_size(ControlSize::Regular)
                                .disabled(busy)
                                .on_press(|s: &mut AppState| s.swap_all_installed_libs(false))
                                .build(kit),
                        ),
                ),
        )
        .child(
            col()
                .w_full()
                .px(space::S3)
                .py(space::S2)
                .radius(radius::SM)
                .fill(pal.t.bg)
                .border(pal.hair, pal.t.card_border)
                .child(
                    text("Note (Bring Your Own Apple Binaries): Anyone who wants to test with Apple library variants must provide their own macOS binaries (e.g., from their own macOS installation/ISO) using 'Install Local .dylib / .pkg...'. macrun does not bundle or redistribute proprietary Apple binaries — macrun's Rust implementations and open-source runtimes (like Swift) work out of the box.")
                        .w_full()
                        .wrap()
                        .font(CAPTION_FONT)
                        .color(pal.t.text_secondary),
                ),
        );

    if active_dylibs.is_empty() {
        overrides_card = overrides_card.child(
            text("No Mach-O binaries installed in this prefix yet — currently running 100% on macrun Rust native libraries.")
                .font(CAPTION_FONT)
                .color(pal.t.text_secondary),
        );
    } else {
        for (i, p) in active_dylibs.iter().enumerate() {
            let name = p
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| p.display().to_string());
            let is_native = override_for(&name) == Some("native");
            let badge = if is_native {
                Badge::new("macrun Rust").variant(BadgeVariant::Subtle).build(kit)
            } else {
                Badge::new("Apple / Mach-O").variant(BadgeVariant::Success).build(kit)
            };
            let name_for_btn = name.clone();
            let toggle_btn = Button::new(if is_native {
                "Swap -> Apple Mach-O"
            } else {
                "Swap -> macrun Rust"
            })
            .variant(ButtonVariant::Outline)
            .control_size(ControlSize::Regular)
            .disabled(busy)
            .on_press(move |s: &mut AppState| {
                s.set_lib_override(name_for_btn.clone(), if is_native { "macho" } else { "native" });
            })
            .build(kit);

            overrides_card = overrides_card.child(
                row()
                    .key(format!("override-row-{i}"))
                    .w_full()
                    .justify_between()
                    .center_y()
                    .gap(space::S2)
                    .child(
                        row()
                            .center_y()
                            .gap(space::S2)
                            .child(text(format!("• {name}")).font(MONO_FONT).color(pal.t.text))
                            .child(badge),
                    )
                    .child(toggle_btn),
            );
        }
    }

    list = list.child(font_card);
    list = list.child(overrides_card);

    col()
        .key("libraries-tab")
        .w_full()
        .h_full()
        .gap(space::S3)
        .child(header)
        .child(list.scroll(ScrollSpec::default()).grow(1.0).min_h(0.0))
}

fn app_card(
    s: &AppState,
    idx: usize,
    summary: &PrefixSummary,
    app: &InstalledApp,
    kit: &Kit,
    pal: Palette,
) -> El {
    let app_name_run = app.name.clone();
    let app_path_run = app.bundle_path.clone();
    let app_name_trace = app.name.clone();
    let app_path_trace = app.bundle_path.clone();
    let app_name_insp = app.name.clone();
    let app_path_insp = app.bundle_path.clone();
    let app_name_analyze = app.name.clone();
    let app_path_analyze = app.bundle_path.clone();
    let app_path_rev = app.bundle_path.clone();

    let running_pid = s.is_app_running(&summary.root, &app.name);
    let green = Color { r: 0.22, g: 0.78, b: 0.45, a: 1.0 };

    let bid = app
        .bundle_id
        .as_deref()
        .unwrap_or("unknown bundle id")
        .to_string();
    let path_str = virtual_app_path(summary, &app.bundle_path);

    let mut title_row = row()
        .w_full()
        .center_y()
        .gap(space::S2)
        .child(
            text(app.name.clone())
                .truncate()
                .font(type_::LABEL)
                .color(pal.t.text),
        );
    if let Some(pid) = running_pid {
        title_row = title_row.child(
            Badge::new(format!("Running · PID {pid}"))
                .variant(BadgeVariant::Success)
                .build(kit),
        );
    }

    let mut action_row = row().gap(space::S2).center_y();
    if running_pid.is_some() {
        action_row = action_row
            .child(
                Button::new("Stop")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Regular)
                    .on_press(|s: &mut AppState| s.close_active_session())
                    .build(kit)
                    .key(format!("app-stop-{idx}")),
            )
            .child(
                Button::new("Kill")
                    .variant(ButtonVariant::Danger)
                    .control_size(ControlSize::Regular)
                    .on_press(|s: &mut AppState| s.kill_active_session())
                    .build(kit)
                    .key(format!("app-kill-{idx}")),
            );
    } else {
        action_row = action_row.child(
            Button::new("▶ Play")
                .variant(ButtonVariant::Contrast)
                .control_size(ControlSize::Regular)
                .on_press(move |s: &mut AppState| {
                    s.launch_app(app_name_run.clone(), app_path_run.clone());
                })
                .build(kit)
                .key(format!("app-play-{idx}")),
        );
    }

    row()
        .key(format!("app-card-{idx}"))
        .w_full()
        .px(SPACE_4)
        .py(space::S3)
        .gap(space::S3)
        .radius(radius::MD)
        .fill(if running_pid.is_some() {
            green.alpha(0.08)
        } else {
            pal.t.card
        })
        .border(
            pal.hair,
            if running_pid.is_some() {
                green.alpha(0.55)
            } else {
                pal.t.card_border
            },
        )
        .justify_between()
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(3.0)
                .child(title_row)
                .child(
                    text(bid)
                        .w_full()
                        .truncate()
                        .font(CAPTION_FONT)
                        .color(pal.t.text_secondary),
                )
                .child(
                    text(path_str)
                        .w_full()
                        .truncate_middle()
                        .font(CAPTION_FONT)
                        .color(pal.t.text_secondary),
                ),
        )
        .child(
            action_row
                .child(
                    Button::new("Trace")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Regular)
                        .on_press(move |s: &mut AppState| {
                            s.trace_app(app_name_trace.clone(), app_path_trace.clone());
                        })
                        .build(kit)
                        .key(format!("app-trace-{idx}")),
                )
                .child(
                    Button::new("Inspect")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Regular)
                        .on_press(move |s: &mut AppState| {
                            s.inspect_app(app_name_insp.clone(), app_path_insp.clone());
                        })
                        .build(kit),
                )
                .child(
                    Button::new("Analyze")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Regular)
                        .on_press(move |s: &mut AppState| {
                            s.analyze_app(app_name_analyze.clone(), app_path_analyze.clone());
                        })
                        .build(kit),
                )
                .child(
                    Button::new("Reveal")
                        .variant(ButtonVariant::Ghost)
                        .control_size(ControlSize::Regular)
                        .on_press(move |s: &mut AppState, tx: &mut Tx| {
                            if let Err(e) = tx.reveal_path(app_path_rev.clone()) {
                                s.set_banner(true, format!("Could not reveal app: {e}"));
                            }
                        })
                        .build(kit),
                ),
        )
}

fn settings_tab(s: &AppState, summary: &PrefixSummary, kit: &Kit, pal: Palette) -> El {
    let presets = MacOsVersionProfile::presets();
    let preset_labels: Vec<String> = presets
        .iter()
        .map(|p| format!("{} {}", p.marketing_name, p.major))
        .collect();
    let active_preset = presets.iter().position(|p| p.id == summary.profile.id);

    let os_picker = SegmentedControl::new(&preset_labels, active_preset)
        .fit()
        .on_pick(|s: &mut AppState, idx, _| s.set_macos_preset(idx))
        .build(kit);

    let fws_text = if summary.frameworks.is_empty() {
        "None installed in /Library/Frameworks".to_string()
    } else {
        summary.frameworks.join(", ")
    };

    let delete_ctrl = if s.confirm_delete {
        row()
            .gap(space::S2)
            .center_y()
            .child(
                Button::new("Confirm Delete")
                    .variant(ButtonVariant::Danger)
                    .control_size(ControlSize::Regular)
                    .on_press(|s: &mut AppState| s.delete_selected_mac())
                    .build(kit),
            )
            .child(
                Button::new("Cancel")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Regular)
                    .on_press(|s: &mut AppState| s.confirm_delete = false)
                    .build(kit),
            )
    } else {
        row().child(
            Button::new("Delete Mac...")
                .variant(ButtonVariant::Danger)
                .control_size(ControlSize::Regular)
                .on_press(|s: &mut AppState| s.confirm_delete = true)
                .build(kit),
        )
    };

    let backend_idx = match summary.display_backend {
        DisplayBackendMode::Auto => 0,
        DisplayBackendMode::Wayland => 1,
        DisplayBackendMode::X11 => 2,
    };
    let backend_picker = SegmentedControl::new(&["Auto", "Wayland", "X11"], Some(backend_idx))
        .fit()
        .on_pick(|s: &mut AppState, idx, _| {
            let mode = match idx {
                1 => DisplayBackendMode::Wayland,
                2 => DisplayBackendMode::X11,
                _ => DisplayBackendMode::Auto,
            };
            s.set_display_backend(mode);
        })
        .build(kit)
        .key("display-backend-seg");

    let general_card = settings_section(
        pal,
        "General -> About",
        vec![
            setting_row(
                pal,
                "macOS Version",
                "Emulated OS identity in SystemVersion.plist, sysctl & uname",
                os_picker,
            ),
            setting_row(
                pal,
                "Display Backend",
                "Host graphics backend for macOS windows & OpenGL (Wayland native or X11/XWayland)",
                backend_picker,
            ),
            setting_row(
                pal,
                "macOS Root",
                &shorten_home_path(&summary.root),
                Badge::new(if summary.has_wine_compat || summary.is_legacy_nested {
                    "Legacy"
                } else {
                    "Native Root"
                })
                .variant(BadgeVariant::Neutral)
                .build(kit),
            ),
            setting_row(
                pal,
                "3rd-Party Frameworks",
                &fws_text,
                Badge::new(format!("{}", summary.frameworks.len()))
                    .variant(BadgeVariant::Subtle)
                    .build(kit),
            ),
            setting_row(
                pal,
                "Remove Environment",
                "Deletes this Mac prefix directory permanently from disk",
                delete_ctrl,
            ),
        ],
    );

    let user_dir_idx = match summary.filesystem.user_dirs {
        UserDirsMode::Isolated => 0,
        UserDirsMode::Host => 1,
        UserDirsMode::HostRo => 2,
    };
    let user_dirs_ctrl = SegmentedControl::new(&["Isolated", "Host RW", "Host RO"], Some(user_dir_idx))
        .fit()
        .on_pick(|s: &mut AppState, idx, _| {
            let mode = match idx {
                1 => UserDirsMode::Host,
                2 => UserDirsMode::HostRo,
                _ => UserDirsMode::Isolated,
            };
            s.set_user_dirs_mode(mode);
        })
        .build(kit);

    let home_mounted = summary
        .filesystem
        .mounts
        .iter()
        .any(|m| m.name.eq_ignore_ascii_case("Home"));
    let host_mounted = summary
        .filesystem
        .mounts
        .iter()
        .any(|m| m.name.eq_ignore_ascii_case("Host"));

    let mount_toggles = row()
        .gap(space::S2)
        .center_y()
        .child(
            Button::new(if home_mounted {
                "Unmount /Volumes/Home"
            } else {
                "Mount /Volumes/Home"
            })
            .variant(ButtonVariant::Outline)
            .control_size(ControlSize::Regular)
            .on_press(|s: &mut AppState| {
                let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
                s.toggle_volume_mount("Home", &home, false);
            })
            .build(kit),
        )
        .child(
            Button::new(if host_mounted {
                "Unmount /Volumes/Host"
            } else {
                "Mount /Volumes/Host (RO)"
            })
            .variant(ButtonVariant::Outline)
            .control_size(ControlSize::Regular)
            .on_press(|s: &mut AppState| {
                s.toggle_volume_mount("Host", "/", true);
            })
            .build(kit),
        );

    let active_home_desc = summary
        .filesystem
        .effective_host_home()
        .unwrap_or_else(|| "unset".to_string());
    let use_active_btn = Button::new("Use Active System")
        .variant(ButtonVariant::Outline)
        .control_size(ControlSize::Regular)
        .on_press(|s: &mut AppState| s.use_active_system_home())
        .build(kit);

    let mut storage_rows = vec![
        setting_row(
            pal,
            "Active Host Home",
            &active_home_desc,
            use_active_btn,
        ),
        setting_row(
            pal,
            "User Directories (All)",
            "Default mapping for /Users/user/{Desktop,Documents,Downloads,...}",
            user_dirs_ctrl,
        ),
    ];

    for (dir_kind, eff_mode, eff_path) in summary.filesystem.resolved_user_dirs() {
        let ov_idx = match summary
            .filesystem
            .user_dir_overrides
            .iter()
            .find(|o| o.dir == dir_kind)
            .map(|o| o.mode)
        {
            None => 0,
            Some(UserDirsMode::Isolated) => 1,
            Some(UserDirsMode::Host) => 2,
            Some(UserDirsMode::HostRo) => 3,
        };
        let sub_desc = match eff_path {
            Some(p) => format!("{} -> {} ({})", dir_kind.virtual_path(), p, eff_mode),
            None => format!("{} -> prefix ({})", dir_kind.virtual_path(), eff_mode),
        };
        let ov_ctrl = SegmentedControl::new(&["Default", "Isolated", "Host RW", "Host RO"], Some(ov_idx))
            .fit()
            .on_pick(move |s: &mut AppState, idx, _| {
                let mode = match idx {
                    1 => Some(UserDirsMode::Isolated),
                    2 => Some(UserDirsMode::Host),
                    3 => Some(UserDirsMode::HostRo),
                    _ => None,
                };
                s.set_user_dir_override(dir_kind, mode);
            })
            .build(kit);
        storage_rows.push(setting_row(pal, dir_kind.macos_name(), &sub_desc, ov_ctrl));
    }

    storage_rows.push(setting_row(
        pal,
        "Quick Volume Mounts",
        "Toggle Linux host folders exposed under /Volumes/",
        mount_toggles,
    ));

    for m in &summary.filesystem.mounts {
        let m_name = m.name.clone();
        let mode = if m.read_only { "read-only" } else { "read-write" };
        storage_rows.push(setting_row(
            pal,
            &format!("/Volumes/{}", m.name),
            &format!("{} ({mode})", m.host_path),
            Button::new("Unmount")
                .variant(ButtonVariant::Ghost)
                .control_size(ControlSize::Regular)
                .on_press(move |s: &mut AppState| s.remove_mount(&m_name))
                .build(kit),
        ));
    }

    let storage_card = settings_section(pal, "Storage & Volumes", storage_rows);

    let trust_idx = match summary.security.trust_certs {
        TrustCertsMode::System => 0,
        TrustCertsMode::Prefix => 1,
        TrustCertsMode::None => 2,
    };
    let sign_idx = match summary.security.code_signing {
        CodeSigningMode::Allow => 0,
        CodeSigningMode::Strict => 1,
    };
    let kc_idx = match summary.security.keychain {
        KeychainMode::Prefix => 0,
        KeychainMode::Memory => 1,
        KeychainMode::Disabled => 2,
    };

    let certs_dir = summary
        .root
        .join(if summary.is_legacy_nested {
            "macos/Library/Keychains/certs"
        } else {
            "Library/Keychains/certs"
        });

    let security_card = settings_section(
        pal,
        "Privacy & Security",
        vec![
            setting_row(
                pal,
                "TLS Trust Roots",
                "Source of trusted CA certificates for Security.framework",
                SegmentedControl::new(&["System", "Prefix", "None"], Some(trust_idx))
                    .fit()
                    .on_pick(|s: &mut AppState, idx, _| {
                        let mode = match idx {
                            1 => TrustCertsMode::Prefix,
                            2 => TrustCertsMode::None,
                            _ => TrustCertsMode::System,
                        };
                        s.set_trust_certs(mode);
                    })
                    .build(kit),
            ),
            setting_row(
                pal,
                "Code Signing Policy",
                "Allow unsigned/ad-hoc Mach-O binaries or require valid signatures",
                SegmentedControl::new(&["Allow", "Strict"], Some(sign_idx))
                    .fit()
                    .on_pick(|s: &mut AppState, idx, _| {
                        let mode = if idx == 1 {
                            CodeSigningMode::Strict
                        } else {
                            CodeSigningMode::Allow
                        };
                        s.set_code_signing(mode);
                    })
                    .build(kit)
                    .key("signing-seg"),
            ),
            setting_row(
                pal,
                "Keychain Storage",
                "Where macOS keychain items are stored for apps in this Mac",
                SegmentedControl::new(&["Prefix", "Memory", "Disabled"], Some(kc_idx))
                    .fit()
                    .on_pick(|s: &mut AppState, idx, _| {
                        let mode = match idx {
                            1 => KeychainMode::Memory,
                            2 => KeychainMode::Disabled,
                            _ => KeychainMode::Prefix,
                        };
                        s.set_keychain(mode);
                    })
                    .build(kit),
            ),
            setting_row(
                pal,
                "Custom Certificates",
                &format!("{} custom cert file(s) in Keychains/certs", summary.custom_cert_count),
                Button::new("Open Certs")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Regular)
                    .on_press(move |s: &mut AppState, tx: &mut Tx| {
                        let _ = std::fs::create_dir_all(&certs_dir);
                        if let Err(e) = tx.reveal_path(certs_dir.clone()) {
                            s.set_banner(true, format!("Could not open certs folder: {e}"));
                        }
                    })
                    .build(kit),
            ),
        ],
    );

    col()
        .key("settings-scroll")
        .w_full()
        .gap(SPACE_4)
        .scroll(ScrollSpec::default())
        .child(general_card)
        .child(storage_card)
        .child(security_card)
}

fn settings_section(pal: Palette, title: &str, rows: Vec<El>) -> El {
    let mut inner = col()
        .w_full()
        .radius(radius::MD)
        .fill(pal.t.card)
        .border(pal.hair, pal.t.card_border);

    let len = rows.len();
    for (i, r) in rows.into_iter().enumerate() {
        inner = inner.child(r);
        if i + 1 < len {
            inner = inner.child(
                el().w_full()
                    .h(pal.hair)
                    .fill(pal.t.card_border),
            );
        }
    }

    col()
        .w_full()
        .gap(space::S2)
        .child(text(title.to_string()).font(type_::LABEL).color(pal.t.text_secondary))
        .child(inner)
}

fn setting_row(pal: Palette, title: &str, subtitle: &str, control: El) -> El {
    row()
        .w_full()
        .px(SPACE_4)
        .py(space::S3)
        .gap(space::S3)
        .justify_between()
        .center_y()
        .child(
            col()
                .grow(1.0)
                .shrink()
                .min_w(0.0)
                .gap(2.0)
                .child(text(title.to_string()).font(type_::LABEL).color(pal.t.text))
                .child(
                    text(subtitle.to_string())
                        .w_full()
                        .wrap_anywhere()
                        .font(CAPTION_FONT)
                        .color(pal.t.text_secondary),
                ),
        )
        .child(control)
}

fn render_chunked_monospace(
    key: &'static str,
    content: &str,
    max_lines: usize,
    max_bytes: usize,
    pal: Palette,
) -> El {
    const CHUNK_LINES: usize = 25;
    let mut col_el = col().key(key).w_full().padding(space::S3).gap(4.0);
    let mut chunk = Vec::with_capacity(CHUNK_LINES);
    let mut total_lines = 0usize;
    let mut shown_lines = 0usize;
    let mut shown_bytes = 0usize;
    let mut truncated = false;

    for line in content.lines() {
        total_lines += 1;
        if !truncated {
            let next_bytes = shown_bytes + line.len() + 1;
            if shown_lines < max_lines && next_bytes <= max_bytes {
                chunk.push(line);
                shown_lines += 1;
                shown_bytes = next_bytes;
                if chunk.len() >= CHUNK_LINES {
                    col_el = col_el.child(
                        text(chunk.join("\n"))
                            .w_full()
                            .wrap()
                            .font(MONO_FONT)
                            .color(pal.t.text),
                    );
                    chunk.clear();
                }
            } else {
                truncated = true;
            }
        }
    }

    if !chunk.is_empty() {
        col_el = col_el.child(
            text(chunk.join("\n"))
                .w_full()
                .wrap()
                .font(MONO_FONT)
                .color(pal.t.text),
        );
    }

    if truncated {
        col_el = col_el.child(
            text(format!(
                "... [Preview capped at {shown_lines} of {total_lines} lines ({shown_bytes} bytes) — use 'Copy Snapshot' or 'Save Snapshot...' for the full untruncated output.]"
            ))
            .w_full()
            .wrap()
            .font(CAPTION_FONT)
            .color(pal.t.text_secondary),
        );
    }

    col_el
}

fn console_tab(s: &AppState, kit: &Kit, pal: Palette) -> El {
    let view_idx = match s.console_view {
        ConsoleView::LiveLog => 0,
        ConsoleView::Report => 1,
        ConsoleView::DebugSnapshot => 2,
    };
    let view_switcher = SegmentedControl::new(
        &["Console Log", "Report", "Debug Snapshot"],
        Some(view_idx),
    )
    .fit()
    .on_pick(|s: &mut AppState, idx, _| {
        s.console_view = match idx {
            1 => ConsoleView::Report,
            2 => ConsoleView::DebugSnapshot,
            _ => ConsoleView::LiveLog,
        };
    })
    .build(kit)
    .key("console-view-switcher");

    let view_caption = match s.console_view {
        ConsoleView::LiveLog => format!(
            "{} console line(s) ({} session log line(s))",
            s.console_lines.len(),
            s.session_logs.len()
        ),
        ConsoleView::Report => {
            if s.last_report.is_some() {
                "Diagnostic report".to_string()
            } else {
                "No report yet".to_string()
            }
        }
        ConsoleView::DebugSnapshot => match &s.last_debug_snapshot {
            Some(snap) => format!("Snapshot: {} lines", snap.lines().count()),
            None => "No snapshot captured yet".to_string(),
        },
    };

    let switcher_row = row()
        .w_full()
        .justify_between()
        .center_y()
        .gap(space::S2)
        .child(view_switcher)
        .child(
            text(view_caption)
                .shrink()
                .min_w(0.0)
                .truncate()
                .font(CAPTION_FONT)
                .color(pal.t.text_secondary),
        );

    let mut left_actions = row()
        .gap(space::S2)
        .center_y()
        .child(
            Button::new("Doctor")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Regular)
                .on_press(|s: &mut AppState| s.run_doctor())
                .build(kit),
        )
        .child(
            Button::new("Copy Report")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Regular)
                .on_press(|s: &mut AppState, tx: &mut Tx| {
                    let payload = s
                        .last_report
                        .clone()
                        .filter(|r| !r.trim().is_empty())
                        .unwrap_or_else(|| s.console_lines.join("\n"));
                    tx.copy(payload);
                    s.status_banner = Some((
                        false,
                        "Copied diagnostic report to clipboard.".to_string(),
                    ));
                })
                .build(kit),
        );

    if s.last_debug_snapshot.is_some() {
        left_actions = left_actions
            .child(
                Button::new("Copy Snapshot")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Regular)
                    .on_press(|s: &mut AppState, tx: &mut Tx| {
                        s.copy_debug_snapshot(tx);
                    })
                    .build(kit)
                    .key("copy-snapshot-btn"),
            )
            .child(
                Button::new("Save Snapshot...")
                    .variant(ButtonVariant::Outline)
                    .control_size(ControlSize::Regular)
                    .on_press(|s: &mut AppState, tx: &mut Tx| {
                        if s.last_debug_snapshot.is_none() {
                            s.set_banner(true, "No debug snapshot captured yet.");
                            return;
                        }
                        let options = FileDialogOptions {
                            title: "Save Debug Snapshot".into(),
                            directory: s.current_root(),
                            file_name: Some(s.default_snapshot_filename()),
                            filters: vec![("Text / Log".into(), vec!["txt".into(), "log".into()])],
                            ..Default::default()
                        };
                        tx.save_file(options, |s: &mut AppState, result, _| match result {
                            Ok(Some(path)) => s.save_debug_snapshot_to_path(path),
                            Ok(None) => {}
                            Err(e) => s.set_banner(true, format!("Save dialog error: {e}")),
                        });
                    })
                    .build(kit)
                    .key("save-snapshot-btn"),
            );
    }

    let toolbar = row()
        .w_full()
        .justify_between()
        .center_y()
        .gap(space::S2)
        .child(left_actions)
        .child(
            row()
                .gap(space::S2)
                .center_y()
                .child(
                    Button::new("Save Log")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Regular)
                        .on_press(|s: &mut AppState, tx: &mut Tx| {
                            s.save_console_log_auto(tx);
                        })
                        .build(kit)
                        .key("save-console-log-btn"),
                )
                .child(
                    Button::new("Clear")
                        .variant(ButtonVariant::Outline)
                        .control_size(ControlSize::Regular)
                        .on_press(|s: &mut AppState| s.clear_console())
                        .build(kit),
                ),
        );

    let content_inner = match s.console_view {
        ConsoleView::LiveLog => {
            let mut lines_col = col()
                .key("console-lines")
                .w_full()
                .padding(space::S3)
                .gap(4.0);
            for line in &s.console_lines {
                lines_col = lines_col.child(
                    text(line.clone())
                        .w_full()
                        .wrap()
                        .font(MONO_FONT)
                        .color(pal.t.text),
                );
            }
            lines_col
                .scroll(ScrollSpec::stick_bottom())
                .grow(1.0)
                .min_h(0.0)
        }
        ConsoleView::Report => {
            let body = s.last_report.as_deref().filter(|r| !r.trim().is_empty()).unwrap_or(
                "No diagnostic report captured yet.\nClick Analyze on an app or Doctor above to generate one.",
            );
            render_chunked_monospace("console-report", body, 400, 64 * 1024, pal)
                .scroll(ScrollSpec::default())
                .grow(1.0)
                .min_h(0.0)
        }
        ConsoleView::DebugSnapshot => {
            let body = s.last_debug_snapshot.as_deref().unwrap_or(
                "No debug snapshot captured yet.\nClick 'Capture / Debug' in the top tab bar to inspect the running or last app.",
            );
            render_chunked_monospace("console-debug-snapshot", body, 350, 32 * 1024, pal)
                .scroll(ScrollSpec::default())
                .grow(1.0)
                .min_h(0.0)
        }
    };

    let log_box = col()
        .w_full()
        .grow(1.0)
        .min_h(0.0)
        .radius(radius::MD)
        .fill(pal.t.card)
        .border(pal.hair, pal.t.card_border)
        .child(content_inner);

    col()
        .key("console-tab")
        .w_full()
        .h_full()
        .gap(space::S2)
        .child(switcher_row)
        .child(toolbar)
        .child(log_box)
}

fn new_mac_modal(s: &AppState, kit: &Kit, pal: Palette) -> El {
    let presets = MacOsVersionProfile::presets();
    let labels: Vec<String> = presets
        .iter()
        .map(|p| format!("{} {}", p.marketing_name, p.major))
        .collect();

    let name_input = TextInput::new(&s.new_mac_name)
        .placeholder("e.g. Sonoma-Studio")
        .label("Environment Name")
        .width(None)
        .on_edit(|s: &mut AppState| &mut s.new_mac_name)
        .build(kit);

    let preset_picker = SegmentedControl::new(&labels, Some(s.new_mac_preset_idx))
        .fit()
        .on_pick(|s: &mut AppState, idx, _| s.new_mac_preset_idx = idx)
        .build(kit);

    let actions = row()
        .w_full()
        .justify_end()
        .gap(space::S2)
        .child(
            Button::new("Cancel")
                .variant(ButtonVariant::Outline)
                .control_size(ControlSize::Regular)
                .on_press(|s: &mut AppState| s.creating_mac = false)
                .build(kit),
        )
        .child(
            Button::new("Create Mac")
                .variant(ButtonVariant::Contrast)
                .control_size(ControlSize::Regular)
                .on_press(|s: &mut AppState| s.create_selected_mac())
                .build(kit)
                .key("create-mac-submit-btn"),
        );

    el().key("new-mac-backdrop")
        .absolute(0.0, 0.0)
        .w_full()
        .h_full()
        .center()
        .fill(Color::BLACK.alpha(0.45))
        .child(
            col()
                .key("new-mac-dialog")
                .role("dialog")
                .label("Create Native macOS Environment")
                .modal(true, |s: &mut AppState| s.creating_mac = false)
                .w(560.0)
                .padding(space::S6)
                .gap(SPACE_4)
                .fill(pal.t.card)
                .radius(radius::LG)
                .border(pal.hair, pal.t.card_border)
                .shadow(8.0, 28.0, pal.t.shadow)
                .child(
                    col()
                        .gap(4.0)
                        .child(
                            text("New Native Mac Environment")
                                .font(type_::TITLE)
                                .color(pal.t.text),
                        )
                        .child(
                            text("Creates Applications/, Library/, System/, Users/, Volumes/ directly — no Wine or drive_c.")
                                .w_full()
                                .wrap()
                                .font(CAPTION_FONT)
                                .color(pal.t.text_secondary),
                        ),
                )
                .child(
                    col()
                        .w_full()
                        .gap(space::S1)
                        .child(text("Name").font(type_::LABEL).color(pal.t.text))
                        .child(name_input),
                )
                .child(
                    col()
                        .w_full()
                        .gap(space::S1)
                        .child(text("macOS Version").font(type_::LABEL).color(pal.t.text))
                        .child(preset_picker),
                )
                .child(actions),
        )
}
