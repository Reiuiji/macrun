use std::path::{Path, PathBuf};
use std::process::Command;

use darwin_prefix::{
    InstallOptions, InstalledApp, PrefixLayout, PrefixSummary, create_native_prefix,
    delete_prefix, install_package, list_prefixes,
};
use darwin_sys::mounts::{MacFilesystemSettings, MountEntry, UserDirsMode};
use darwin_sys::os_version::MacOsVersionProfile;
use darwin_sys::security::{CodeSigningMode, KeychainMode, MacSecuritySettings, TrustCertsMode};
use rune::{AppHandle, ColorScheme, TextEdit};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveTab {
    #[default]
    Apps,
    Settings,
    Console,
}

pub struct AppState {
    pub app_handle: Option<AppHandle<AppState>>,
    pub prefixes_root: Option<PathBuf>,
    pub prefixes: Vec<PrefixSummary>,
    pub selected: usize,
    pub tab: ActiveTab,
    pub appearance: ColorScheme,
    pub creating_mac: bool,
    pub new_mac_name: TextEdit,
    pub new_mac_preset_idx: usize,
    pub confirm_delete: bool,
    pub busy_label: Option<String>,
    pub status_banner: Option<(bool, String)>,
    pub drop_hover: bool,
    pub console_lines: Vec<String>,
}

impl Default for AppState {
    fn default() -> Self {
        let presets = MacOsVersionProfile::presets();
        let default_preset = presets
            .iter()
            .position(|p| p.id == "macos-14.6")
            .unwrap_or(0);
        Self {
            app_handle: None,
            prefixes_root: None,
            prefixes: Vec::new(),
            selected: 0,
            tab: ActiveTab::Apps,
            appearance: ColorScheme::System,
            creating_mac: false,
            new_mac_name: TextEdit::default(),
            new_mac_preset_idx: default_preset,
            confirm_delete: false,
            busy_label: None,
            status_banner: None,
            drop_hover: false,
            console_lines: vec!["macrun native manager ready.".to_string()],
        }
    }
}

impl AppState {
    pub fn load_live(app_handle: Option<AppHandle<AppState>>) -> Self {
        let mut s = Self {
            app_handle,
            ..Self::default()
        };
        s.refresh_prefixes();
        s
    }

    #[cfg_attr(not(test), allow(dead_code))]
    pub fn load_from_dir(root: PathBuf) -> Self {
        let mut s = Self {
            prefixes_root: Some(root),
            ..Self::default()
        };
        s.refresh_prefixes();
        s
    }

    /// Deterministic fixture state for headless `--snap` scenes and tests.
    pub fn demo_state() -> Self {
        let mut s = Self::default();
        s.new_mac_name = TextEdit::new("StudioMac");
        s.prefixes = vec![
            PrefixSummary {
                name: "Sonoma-Studio".to_string(),
                root: PathBuf::from("/home/user/.local/share/macrun/prefixes/Sonoma-Studio"),
                profile: MacOsVersionProfile::sonoma(),
                is_legacy_nested: false,
                has_wine_compat: false,
                apps: vec![
                    InstalledApp {
                        name: "Blackmagic Streaming Setup".to_string(),
                        bundle_id: Some("com.blackmagic-design.streaming.setup".to_string()),
                        bundle_path: PathBuf::from(
                            "/home/user/.local/share/macrun/prefixes/Sonoma-Studio/Applications/Blackmagic Streaming/Blackmagic Streaming Setup.app",
                        ),
                        executable_path: PathBuf::from(
                            "/home/user/.local/share/macrun/prefixes/Sonoma-Studio/Applications/Blackmagic Streaming/Blackmagic Streaming Setup.app/Contents/MacOS/Blackmagic Streaming Setup",
                        ),
                        shortcut_exe: None,
                    },
                    InstalledApp {
                        name: "Notes Utility".to_string(),
                        bundle_id: Some("org.example.NotesUtility".to_string()),
                        bundle_path: PathBuf::from(
                            "/home/user/.local/share/macrun/prefixes/Sonoma-Studio/Applications/Notes Utility.app",
                        ),
                        executable_path: PathBuf::from(
                            "/home/user/.local/share/macrun/prefixes/Sonoma-Studio/Applications/Notes Utility.app/Contents/MacOS/Notes Utility",
                        ),
                        shortcut_exe: None,
                    },
                ],
                security: MacSecuritySettings::default(),
                filesystem: MacFilesystemSettings {
                    user_dirs: UserDirsMode::HostRo,
                    host_home: Some("/home/user".to_string()),
                    mounts: vec![MountEntry {
                        name: "Home".to_string(),
                        host_path: "/home/user".to_string(),
                        read_only: true,
                    }],
                },
                custom_cert_count: 1,
                frameworks: vec!["Sparkle.framework".to_string()],
            },
            PrefixSummary {
                name: "Sequoia-Dev".to_string(),
                root: PathBuf::from("/home/user/.local/share/macrun/prefixes/Sequoia-Dev"),
                profile: MacOsVersionProfile::sequoia(),
                is_legacy_nested: false,
                has_wine_compat: false,
                apps: Vec::new(),
                security: MacSecuritySettings {
                    code_signing: CodeSigningMode::Strict,
                    ..MacSecuritySettings::default()
                },
                filesystem: MacFilesystemSettings::default(),
                custom_cert_count: 0,
                frameworks: Vec::new(),
            },
        ];
        s.console_lines = vec![
            "[macrun] Loaded 2 native macOS environments.".to_string(),
            "[macrun] Active runtime: x86_64/linux SUD + 1655 native thunks".to_string(),
        ];
        s
    }

    pub fn current(&self) -> Option<&PrefixSummary> {
        self.prefixes.get(self.selected)
    }

    pub fn current_root(&self) -> Option<PathBuf> {
        self.current().map(|p| p.root.clone())
    }

    pub fn log_line(&mut self, line: impl Into<String>) {
        self.console_lines.push(line.into());
        const MAX_LINES: usize = 400;
        if self.console_lines.len() > MAX_LINES {
            let drain = self.console_lines.len() - MAX_LINES;
            self.console_lines.drain(0..drain);
        }
    }

    pub fn set_banner(&mut self, is_error: bool, msg: impl Into<String>) {
        let msg = msg.into();
        self.log_line(if is_error {
            format!("[error] {msg}")
        } else {
            format!("[info] {msg}")
        });
        self.status_banner = Some((is_error, msg));
    }

    pub fn refresh_prefixes(&mut self) {
        let prev_root = self.current_root();
        match list_prefixes(self.prefixes_root.as_deref()) {
            Ok(list) => {
                self.prefixes = list;
                if let Some(prev) = prev_root {
                    if let Some(idx) = self.prefixes.iter().position(|p| p.root == prev) {
                        self.selected = idx;
                    } else if self.selected >= self.prefixes.len() {
                        self.selected = self.prefixes.len().saturating_sub(1);
                    }
                } else if self.selected >= self.prefixes.len() {
                    self.selected = self.prefixes.len().saturating_sub(1);
                }
            }
            Err(e) => {
                self.set_banner(true, format!("Failed listing Macs: {e}"));
            }
        }
        self.confirm_delete = false;
    }

    pub fn select_prefix(&mut self, idx: usize) {
        if idx < self.prefixes.len() {
            self.selected = idx;
            self.confirm_delete = false;
        }
    }

    pub fn open_create_modal(&mut self) {
        self.creating_mac = true;
        self.new_mac_name = TextEdit::default();
        self.status_banner = None;
    }

    pub fn create_selected_mac(&mut self) {
        let presets = MacOsVersionProfile::presets();
        let profile = presets
            .get(self.new_mac_preset_idx)
            .cloned()
            .unwrap_or_default();
        let raw_name = self.new_mac_name.text.trim().to_string();
        let name = if raw_name.is_empty() {
            format!("Mac-{}", self.prefixes.len() + 1)
        } else {
            raw_name
        };

        match create_native_prefix(&name, &profile, self.prefixes_root.as_deref()) {
            Ok(layout) => {
                self.creating_mac = false;
                self.new_mac_name = TextEdit::default();
                self.refresh_prefixes();
                if let Some(idx) = self.prefixes.iter().position(|p| p.root == layout.root) {
                    self.selected = idx;
                }
                self.set_banner(
                    false,
                    format!(
                        "Created native Mac '{}' (macOS {} {}).",
                        name,
                        profile.product_version(),
                        profile.marketing_name
                    ),
                );
            }
            Err(e) => {
                self.set_banner(true, e);
            }
        }
    }

    pub fn migrate_selected_to_native(&mut self) {
        let Some(root) = self.current_root() else {
            return;
        };
        let layout = PrefixLayout::new(root);
        match layout.migrate_to_native() {
            Ok(()) => {
                self.refresh_prefixes();
                self.set_banner(false, "Migrated environment to pure native macOS layout.");
            }
            Err(e) => {
                self.set_banner(true, format!("Migration failed: {e}"));
            }
        }
    }

    pub fn delete_selected_mac(&mut self) {
        let Some(summary) = self.current().cloned() else {
            return;
        };
        match delete_prefix(&summary.root) {
            Ok(()) => {
                self.confirm_delete = false;
                self.refresh_prefixes();
                self.set_banner(false, format!("Deleted Mac '{}'.", summary.name));
            }
            Err(e) => {
                self.confirm_delete = false;
                self.set_banner(true, e);
            }
        }
    }

    pub fn set_macos_preset(&mut self, preset_idx: usize) {
        let presets = MacOsVersionProfile::presets();
        let Some(profile) = presets.get(preset_idx) else {
            return;
        };
        let Some(root) = self.current_root() else {
            return;
        };
        let layout = PrefixLayout::new(root);
        match layout.set_version_profile(profile) {
            Ok(()) => {
                self.refresh_prefixes();
                self.set_banner(
                    false,
                    format!(
                        "Updated macOS version to {} ({}).",
                        profile.product_version(),
                        profile.marketing_name
                    ),
                );
            }
            Err(e) => self.set_banner(true, e),
        }
    }

    pub fn set_user_dirs_mode(&mut self, mode: UserDirsMode) {
        let Some(root) = self.current_root() else {
            return;
        };
        let layout = PrefixLayout::new(root);
        let mut cfg = layout.read_filesystem_settings();
        cfg.user_dirs = mode;
        match layout.set_filesystem_settings(&cfg) {
            Ok(()) => {
                self.refresh_prefixes();
                self.set_banner(false, format!("Set User Directories to '{mode}'."));
            }
            Err(e) => self.set_banner(true, e),
        }
    }

    pub fn toggle_volume_mount(&mut self, name: &str, host_path: &str, read_only: bool) {
        let Some(root) = self.current_root() else {
            return;
        };
        let layout = PrefixLayout::new(root);
        let mut cfg = layout.read_filesystem_settings();
        if cfg.mounts.iter().any(|m| m.name.eq_ignore_ascii_case(name)) {
            cfg.remove_mount(name);
            let _ = layout.set_filesystem_settings(&cfg);
            self.refresh_prefixes();
            self.set_banner(false, format!("Removed /Volumes/{name} mount."));
        } else {
            if let Err(e) = cfg.upsert_mount(MountEntry {
                name: name.to_string(),
                host_path: host_path.to_string(),
                read_only,
            }) {
                self.set_banner(true, e);
                return;
            }
            match layout.set_filesystem_settings(&cfg) {
                Ok(()) => {
                    self.refresh_prefixes();
                    self.set_banner(false, format!("Mounted /Volumes/{name} -> {host_path}."));
                }
                Err(e) => self.set_banner(true, e),
            }
        }
    }

    pub fn remove_mount(&mut self, name: &str) {
        let Some(root) = self.current_root() else {
            return;
        };
        let layout = PrefixLayout::new(root);
        let mut cfg = layout.read_filesystem_settings();
        cfg.remove_mount(name);
        match layout.set_filesystem_settings(&cfg) {
            Ok(()) => {
                self.refresh_prefixes();
                self.set_banner(false, format!("Unmounted /Volumes/{name}."));
            }
            Err(e) => self.set_banner(true, e),
        }
    }

    pub fn set_trust_certs(&mut self, mode: TrustCertsMode) {
        self.update_security(|sec| sec.trust_certs = mode, &format!("Trust Certs set to '{mode}'."));
    }

    pub fn set_code_signing(&mut self, mode: CodeSigningMode) {
        self.update_security(
            |sec| sec.code_signing = mode,
            &format!("Code Signing policy set to '{mode}'."),
        );
    }

    pub fn set_keychain(&mut self, mode: KeychainMode) {
        self.update_security(|sec| sec.keychain = mode, &format!("Keychain set to '{mode}'."));
    }

    fn update_security(&mut self, f: impl FnOnce(&mut MacSecuritySettings), ok_msg: &str) {
        let Some(root) = self.current_root() else {
            return;
        };
        let layout = PrefixLayout::new(root);
        let mut sec = layout.read_security_settings();
        f(&mut sec);
        match layout.set_security_settings(&sec) {
            Ok(()) => {
                self.refresh_prefixes();
                self.set_banner(false, ok_msg);
            }
            Err(e) => self.set_banner(true, e),
        }
    }

    pub fn install_paths(&mut self, paths: Vec<PathBuf>) {
        if paths.is_empty() {
            return;
        }
        let Some(root) = self.current_root() else {
            self.set_banner(true, "Create or select a Mac before installing setups.");
            return;
        };
        let Some(handle) = self.app_handle.clone() else {
            // Synchronous fallback when running under headless tests without AppHandle
            let layout = PrefixLayout::new(root);
            for path in paths {
                match install_package(&layout, &path, &InstallOptions::default()) {
                    Ok(report) => {
                        self.set_banner(
                            false,
                            format!(
                                "Installed {} ({} app(s) total).",
                                path.file_name().unwrap_or_default().to_string_lossy(),
                                report.installed_apps.len()
                            ),
                        );
                    }
                    Err(e) => self.set_banner(true, e),
                }
            }
            self.refresh_prefixes();
            return;
        };

        self.busy_label = Some(format!("Installing {} setup(s)...", paths.len()));
        self.log_line(format!(
            "[install] Installing {} item(s) into {}...",
            paths.len(),
            root.display()
        ));
        let _ = rune::task::spawn("macrun install", move || {
            let layout = PrefixLayout::new(root);
            let mut installed_count = 0usize;
            let mut logs = Vec::new();
            let mut last_err: Option<String> = None;

            for path in &paths {
                let name = path
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                match install_package(&layout, path, &InstallOptions::default()) {
                    Ok(report) => {
                        installed_count += 1;
                        logs.push(format!(
                            "[install] Installed {name} ({} package(s), {} app(s)).",
                            report.installed_packages.len(),
                            report.installed_apps.len()
                        ));
                    }
                    Err(e) => {
                        logs.push(format!("[error] {name}: {e}"));
                        last_err = Some(e);
                    }
                }
            }

            let _ = handle.update(move |s, tx| {
                s.busy_label = None;
                for l in logs {
                    s.log_line(l);
                }
                s.refresh_prefixes();
                if let Some(err) = last_err {
                    s.status_banner = Some((true, format!("Install failed: {err}")));
                } else {
                    s.status_banner = Some((
                        false,
                        format!("Installed {installed_count} setup item(s) successfully."),
                    ));
                }
                tx.instant();
            });
        });
    }

    pub fn launch_app(&mut self, app_name: String, bundle_path: PathBuf) {
        self.run_macrun_subcommand("run", app_name, bundle_path);
    }

    pub fn inspect_app(&mut self, app_name: String, bundle_path: PathBuf) {
        self.run_macrun_subcommand("inspect", app_name, bundle_path);
    }

    fn run_macrun_subcommand(&mut self, verb: &'static str, app_name: String, bundle_path: PathBuf) {
        let Some(prefix_root) = self.current_root() else {
            return;
        };
        let macrun_exe = find_macrun_binary();
        let Some(handle) = self.app_handle.clone() else {
            self.set_banner(
                true,
                format!("No live AppHandle available to spawn `macrun {verb}`."),
            );
            return;
        };

        self.busy_label = Some(format!(
            "{} '{}'...",
            if verb == "run" { "Running" } else { "Inspecting" },
            app_name
        ));
        if verb == "inspect" {
            self.tab = ActiveTab::Console;
        }
        self.log_line(format!(
            "[exec] {} {verb} --prefix {} {}",
            macrun_exe.display(),
            prefix_root.display(),
            bundle_path.display()
        ));

        let _ = rune::task::spawn(format!("macrun {verb}"), move || {
            let output = Command::new(&macrun_exe)
                .arg(verb)
                .arg("--prefix")
                .arg(&prefix_root)
                .arg(&bundle_path)
                .output();

            let _ = handle.update(move |s, tx| {
                s.busy_label = None;
                match output {
                    Ok(out) => {
                        let stdout = String::from_utf8_lossy(&out.stdout);
                        let stderr = String::from_utf8_lossy(&out.stderr);
                        for line in stdout.lines() {
                            s.log_line(line);
                        }
                        for line in stderr.lines() {
                            s.log_line(format!("[stderr] {line}"));
                        }
                        let code = out.status.code().unwrap_or(-1);
                        if out.status.success() {
                            s.status_banner = Some((
                                false,
                                format!("`{app_name}` ({verb}) finished with exit code {code}."),
                            ));
                        } else {
                            s.status_banner = Some((
                                true,
                                format!("`{app_name}` ({verb}) exited with status {code} — see Console."),
                            ));
                        }
                    }
                    Err(e) => {
                        s.log_line(format!("[error] failed to spawn {}: {e}", macrun_exe.display()));
                        s.status_banner = Some((
                            true,
                            format!("Could not run `macrun` ({}): {e}", macrun_exe.display()),
                        ));
                    }
                }
                tx.instant();
            });
        });
    }
}

fn find_macrun_binary() -> PathBuf {
    let mut candidates = Vec::new();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("macrun"));
        }
    }
    candidates.push(PathBuf::from("target/release/macrun"));
    candidates.push(PathBuf::from("target/debug/macrun"));
    for c in candidates {
        if c.is_file() {
            return c;
        }
    }
    Path::new("macrun").to_path_buf()
}
