use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Instant, SystemTime};

use darwin_prefix::{
    DisplayBackendMode, InstallOptions, InstalledApp, PrefixLayout, PrefixSummary,
    create_native_prefix, delete_prefix, install_package, list_prefixes,
};
use darwin_sys::mounts::{
    MacFilesystemSettings, MountEntry, UserDirKind, UserDirOverride, UserDirsMode,
    detect_active_host_home, resolve_active_host_user_dir,
};
use darwin_sys::os_version::MacOsVersionProfile;
use darwin_sys::security::{CodeSigningMode, KeychainMode, MacSecuritySettings, TrustCertsMode};
use rune::{AppHandle, ColorScheme, TextEdit};

use crate::capture::{CaptureInput, SessionMetadata, collect_debug_snapshot, format_system_time_utc};

const MAX_CONSOLE_LINES: usize = 400;
const MAX_SESSION_LOG_LINES: usize = 4000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActiveTab {
    #[default]
    Apps,
    Libraries,
    Settings,
    Console,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConsoleView {
    #[default]
    LiveLog,
    Report,
    DebugSnapshot,
}

#[derive(Debug, Clone)]
pub struct ActiveSession {
    pub session_id: u64,
    pub pid: u32,
    pub app_name: String,
    pub prefix_name: String,
    pub prefix_root: PathBuf,
    pub command: String,
    pub started_at: String,
    pub started_instant: Instant,
}

impl ActiveSession {
    pub fn to_metadata(&self) -> SessionMetadata {
        SessionMetadata {
            session_id: self.session_id,
            pid: self.pid,
            app_name: self.app_name.clone(),
            prefix_name: self.prefix_name.clone(),
            prefix_root: self.prefix_root.clone(),
            command: self.command.clone(),
            started_at: self.started_at.clone(),
            ended_at: None,
            exit_status: None,
            elapsed_secs: Some(self.started_instant.elapsed().as_secs()),
        }
    }
}

#[derive(Debug, Clone)]
pub struct LastSession {
    pub session_id: u64,
    pub pid: u32,
    pub app_name: String,
    pub prefix_name: String,
    pub prefix_root: PathBuf,
    pub command: String,
    pub started_at: String,
    pub ended_at: String,
    pub exit_status: String,
}

impl LastSession {
    pub fn to_metadata(&self) -> SessionMetadata {
        SessionMetadata {
            session_id: self.session_id,
            pid: self.pid,
            app_name: self.app_name.clone(),
            prefix_name: self.prefix_name.clone(),
            prefix_root: self.prefix_root.clone(),
            command: self.command.clone(),
            started_at: self.started_at.clone(),
            ended_at: Some(self.ended_at.clone()),
            exit_status: Some(self.exit_status.clone()),
            elapsed_secs: None,
        }
    }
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
    pub last_report: Option<String>,
    pub next_session_id: u64,
    pub active_session: Option<ActiveSession>,
    pub last_session: Option<LastSession>,
    pub session_logs: VecDeque<String>,
    pub last_debug_snapshot: Option<String>,
    pub capturing_debug: bool,
    pub console_view: ConsoleView,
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
            last_report: None,
            next_session_id: 1,
            active_session: None,
            last_session: None,
            session_logs: VecDeque::new(),
            last_debug_snapshot: None,
            capturing_debug: false,
            console_view: ConsoleView::LiveLog,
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
                    user_dir_overrides: Vec::new(),
                    mounts: vec![MountEntry {
                        name: "Home".to_string(),
                        host_path: "/home/user".to_string(),
                        read_only: true,
                    }],
                },
                custom_cert_count: 1,
                display_backend: DisplayBackendMode::Auto,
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
                display_backend: DisplayBackendMode::Auto,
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
        let line = line.into();
        self.console_lines.push(line.clone());
        if self.console_lines.len() > MAX_CONSOLE_LINES {
            let drain = self.console_lines.len() - MAX_CONSOLE_LINES;
            self.console_lines.drain(0..drain);
        }
        self.session_logs.push_back(line);
        while self.session_logs.len() > MAX_SESSION_LOG_LINES {
            self.session_logs.pop_front();
        }
    }

    pub fn clear_console(&mut self) {
        self.console_lines.clear();
        self.session_logs.clear();
    }

    pub fn default_log_filename(&self) -> String {
        let ts = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        format!("macrun_log_{ts}.txt")
    }

    pub fn save_console_log_auto(&mut self, tx: &mut rune::Tx) {
        if self.console_lines.is_empty() {
            self.set_banner(true, "Console log is empty.");
            return;
        }
        let dir = self
            .current_root()
            .map(|r| r.join("logs"))
            .unwrap_or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("/tmp"))
            });
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join(self.default_log_filename());
        let content = self.console_lines.join("\n") + "\n";
        match std::fs::write(&path, content) {
            Ok(()) => {
                let pstr = path.display().to_string();
                tx.copy(pstr.clone());
                self.set_banner(false, format!("Saved log to {pstr} (path copied)"));
            }
            Err(e) => self.set_banner(true, format!("Failed to save console log: {e}")),
        }
    }

    fn alloc_session_id(&mut self) -> u64 {
        let id = self.next_session_id;
        self.next_session_id = self.next_session_id.saturating_add(1);
        id
    }

    pub fn capture_input(&self) -> CaptureInput {
        let summary = self.current();
        CaptureInput {
            app_name: self
                .active_session
                .as_ref()
                .map(|s| s.app_name.clone())
                .or_else(|| self.last_session.as_ref().map(|s| s.app_name.clone()))
                .or_else(|| summary.and_then(|p| p.apps.first().map(|a| a.name.clone()))),
            prefix_name: summary.map(|p| p.name.clone()),
            prefix_root: summary.map(|p| p.root.clone()),
            active_session: self.active_session.as_ref().map(ActiveSession::to_metadata),
            last_session: self.last_session.as_ref().map(LastSession::to_metadata),
            session_logs: self.session_logs.iter().cloned().collect(),
            last_report: self.last_report.clone(),
        }
    }

    pub fn capture_debug_snapshot(&mut self) {
        if self.capturing_debug {
            return;
        }
        let input = self.capture_input();
        let Some(handle) = self.app_handle.clone() else {
            // Synchronous fallback when running under headless tests without AppHandle.
            let snapshot = collect_debug_snapshot(&input);
            let line_count = snapshot.lines().count();
            self.last_debug_snapshot = Some(snapshot);
            self.capturing_debug = false;
            self.tab = ActiveTab::Console;
            self.console_view = ConsoleView::DebugSnapshot;
            self.set_banner(
                false,
                format!("Captured debug snapshot ({line_count} lines) — ready to copy or save."),
            );
            return;
        };

        self.capturing_debug = true;
        self.status_banner = Some((false, "Capturing debug snapshot...".to_string()));
        std::thread::spawn(move || {
            let snapshot = collect_debug_snapshot(&input);
            let line_count = snapshot.lines().count();
            let _ = handle.update(move |s, tx| {
                s.last_debug_snapshot = Some(snapshot);
                s.capturing_debug = false;
                s.tab = ActiveTab::Console;
                s.console_view = ConsoleView::DebugSnapshot;
                s.set_banner(
                    false,
                    format!("Captured debug snapshot ({line_count} lines) — ready to copy or save."),
                );
                tx.instant();
            });
        });
    }

    pub fn copy_debug_snapshot(&mut self, tx: &mut rune::Tx) {
        let Some(ref snapshot) = self.last_debug_snapshot else {
            self.set_banner(true, "No debug snapshot captured yet.");
            return;
        };
        tx.copy(snapshot.clone());
        self.set_banner(false, "Copied debug snapshot to clipboard.");
    }

    pub fn write_snapshot_to_path(snapshot: &str, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    format!("Failed creating directory {}: {e}", parent.display())
                })?;
            }
        }
        std::fs::write(path, snapshot.as_bytes())
            .map_err(|e| format!("Failed saving debug snapshot to {}: {e}", path.display()))
    }

    pub fn default_snapshot_filename(&self) -> String {
        let raw_name = self
            .active_session
            .as_ref()
            .map(|s| s.app_name.as_str())
            .or_else(|| self.last_session.as_ref().map(|s| s.app_name.as_str()))
            .or_else(|| self.current().map(|p| p.name.as_str()))
            .unwrap_or("macrun");
        let sanitized: String = raw_name
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let trimmed = sanitized.trim_matches('-');
        let base = if trimmed.is_empty() { "macrun" } else { trimmed };
        let ts = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        format!("macrun-debug-{base}-{ts}.txt")
    }

    pub fn save_debug_snapshot_to_path(&mut self, path: PathBuf) {
        let Some(ref snapshot) = self.last_debug_snapshot else {
            self.set_banner(true, "No debug snapshot captured yet.");
            return;
        };
        match Self::write_snapshot_to_path(snapshot, &path) {
            Ok(()) => {
                self.set_banner(false, format!("Saved debug snapshot to {}.", path.display()));
            }
            Err(e) => {
                self.set_banner(true, e);
            }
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

    pub fn use_active_system_home(&mut self) {
        let Some(root) = self.current_root() else {
            return;
        };
        let Some(active) = detect_active_host_home() else {
            self.set_banner(true, "Could not detect an active system home directory.");
            return;
        };
        let layout = PrefixLayout::new(root);
        let mut cfg = layout.read_filesystem_settings();
        cfg.host_home = Some(active.clone());
        match layout.set_filesystem_settings(&cfg) {
            Ok(()) => {
                self.refresh_prefixes();
                self.set_banner(false, format!("Updated active host home to '{active}'."));
            }
            Err(e) => self.set_banner(true, e),
        }
    }

    pub fn set_user_dir_override(&mut self, dir: UserDirKind, mode: Option<UserDirsMode>) {
        let Some(root) = self.current_root() else {
            return;
        };
        let layout = PrefixLayout::new(root);
        let mut cfg = layout.read_filesystem_settings();
        let msg = match mode {
            None => {
                cfg.remove_user_dir_override(dir);
                format!("Reset /Users/user/{} to default.", dir.macos_name())
            }
            Some(m) => {
                let host_path = if m == UserDirsMode::Isolated {
                    None
                } else {
                    cfg.effective_host_home()
                        .or_else(detect_active_host_home)
                        .map(|h| resolve_active_host_user_dir(dir, &h))
                };
                if let Err(e) = cfg.upsert_user_dir_override(UserDirOverride {
                    dir,
                    mode: m,
                    host_path,
                }) {
                    self.set_banner(true, e);
                    return;
                }
                format!("Set /Users/user/{} to '{m}'.", dir.macos_name())
            }
        };
        match layout.set_filesystem_settings(&cfg) {
            Ok(()) => {
                self.refresh_prefixes();
                self.set_banner(false, msg);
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

    pub fn set_display_backend(&mut self, mode: DisplayBackendMode) {
        let Some(root) = self.current_root() else {
            return;
        };
        if self.prefixes_root.is_none() {
            // Demo / in-memory state (no backing prefix directory)
            if let Some(p) = self.prefixes.get_mut(self.selected) {
                p.display_backend = mode;
            }
            self.set_banner(false, format!("Display backend set to '{mode}'."));
            return;
        }
        let layout = PrefixLayout::new(root);
        match layout.set_display_backend(mode) {
            Ok(()) => {
                self.refresh_prefixes();
                self.set_banner(false, format!("Display backend set to '{mode}'."));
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

    pub fn install_catalog_library(&mut self, id: &'static str) {
        let Some(root) = self.current_root() else {
            self.set_banner(true, "Create or select a Mac before installing libraries.");
            return;
        };
        let Some(handle) = self.app_handle.clone() else {
            self.set_banner(false, format!("Library install requested for {id}."));
            return;
        };
        self.busy_label = Some(format!("Installing {id} runtime library..."));
        self.log_line(format!("[libs] Installing {id} into {}...", root.display()));
        let handle_progress = handle.clone();
        let _ = rune::task::spawn("macrun install library", move || {
            let layout = PrefixLayout::new(root);
            let res = darwin_prefix::install_library_into_prefix(
                &layout,
                id,
                None,
                &mut |msg| {
                    let line = format!("[libs] {msg}");
                    let _ = handle_progress.update(move |s, tx| {
                        s.log_line(line);
                        tx.instant();
                    });
                },
            );
            let _ = handle.update(move |s, tx| {
                s.busy_label = None;
                match res {
                    Ok(files) => {
                        s.status_banner = Some((
                            false,
                            format!("Installed {id} ({} Mach-O dylibs).", files.len()),
                        ));
                    }
                    Err(e) => {
                        s.log_line(format!("[error] {id}: {e}"));
                        s.status_banner = Some((true, format!("Library install failed: {e}")));
                    }
                }
                tx.instant();
            });
        });
    }

    pub fn remove_catalog_library(&mut self, id: &'static str) {
        let Some(root) = self.current_root() else {
            return;
        };
        let layout = PrefixLayout::new(root);
        match darwin_prefix::remove_library_from_prefix(&layout, id) {
            Ok(n) => {
                self.log_line(format!("[libs] Removed {n} file(s) for {id}."));
                self.set_banner(false, format!("Removed {id} ({n} file(s)) from prefix."));
            }
            Err(e) => {
                self.set_banner(true, format!("Failed to remove {id}: {e}"));
            }
        }
    }

    pub fn read_lib_overrides(root: &Path) -> Vec<(String, String)> {
        let cfg_path = root.join("macrun_lib_overrides.conf");
        std::fs::read_to_string(&cfg_path)
            .unwrap_or_default()
            .lines()
            .filter_map(|l| {
                let t = l.trim();
                if t.is_empty() || t.starts_with('#') {
                    return None;
                }
                let (k, v) = t.split_once('=')?;
                Some((k.trim().to_string(), v.trim().to_ascii_lowercase()))
            })
            .collect()
    }

    fn write_lib_overrides(root: &Path, entries: &[(String, String)]) -> Result<(), String> {
        let cfg_path = root.join("macrun_lib_overrides.conf");
        let _ = std::fs::create_dir_all(root);
        let mut out = String::from(
            "# macrun per-library swap overrides (native = macrun Rust, macho = user-supplied Apple/prefix Mach-O)\n",
        );
        for (k, v) in entries {
            out.push_str(&format!("{k}={v}\n"));
        }
        std::fs::write(&cfg_path, out).map_err(|e| format!("failed to write {}: {e}", cfg_path.display()))
    }

    /// Toggle a single library between `native` (macrun Rust) and `macho` (Apple/prefix Mach-O).
    pub fn set_lib_override(&mut self, lib_name: String, mode: &str) {
        let Some(root) = self.current_root() else {
            self.set_banner(true, "Create or select a Mac before changing library overrides.");
            return;
        };
        let mut entries = Self::read_lib_overrides(&root);
        entries.retain(|(k, _)| !k.eq_ignore_ascii_case(&lib_name));
        let msg = match mode {
            "native" => {
                entries.push((lib_name.clone(), "native".to_string()));
                format!("Swapped {lib_name} -> macrun Rust (native).")
            }
            "macho" => {
                entries.push((lib_name.clone(), "macho".to_string()));
                format!("Swapped {lib_name} -> Apple / prefix Mach-O (user-supplied binary).")
            }
            _ => format!("Reset {lib_name} override to Auto."),
        };
        match Self::write_lib_overrides(&root, &entries) {
            Ok(()) => {
                self.log_line(format!("[libs] {msg}"));
                self.set_banner(false, msg);
            }
            Err(e) => self.set_banner(true, e),
        }
    }

    pub fn read_font_mode(root: &Path) -> String {
        let cfg = root.join("macrun_font_mode.conf");
        match std::fs::read_to_string(cfg)
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase()
            .as_str()
        {
            "apple" => "apple".to_string(),
            _ => "oss".to_string(),
        }
    }

    pub fn list_installed_apple_fonts(root: &Path) -> Vec<String> {
        let mut out = Vec::new();
        for rel in ["System/Library/Fonts", "Library/Fonts"] {
            if let Ok(rd) = std::fs::read_dir(root.join(rel)) {
                for ent in rd.flatten() {
                    let p = ent.path();
                    let ext = p
                        .extension()
                        .and_then(|s| s.to_str())
                        .map(|s| s.to_ascii_lowercase());
                    if matches!(ext.as_deref(), Some("ttf" | "otf" | "ttc")) {
                        if let Some(n) = p.file_name().and_then(|s| s.to_str()) {
                            out.push(n.to_string());
                        }
                    }
                }
            }
        }
        out.sort();
        out
    }

    pub fn set_font_mode(&mut self, mode: &str) {
        let Some(root) = self.current_root() else {
            self.set_banner(true, "Create or select a Mac before changing font mode.");
            return;
        };
        let norm = if mode.eq_ignore_ascii_case("apple") { "apple" } else { "oss" };
        let _ = std::fs::create_dir_all(&root);
        let cfg = root.join("macrun_font_mode.conf");
        match std::fs::write(&cfg, format!("{norm}\n")) {
            Ok(()) => {
                let msg = if norm == "apple" {
                    "Swapped font engine to Apple System Fonts (uses user-supplied fonts in /System/Library/Fonts, fallback to OSS)."
                } else {
                    "Swapped font engine to Open-Source Fonts (Noto Sans / Liberation Sans)."
                };
                self.log_line(format!("[fonts] {msg}"));
                self.set_banner(false, msg);
            }
            Err(e) => self.set_banner(true, format!("Failed to save font mode: {e}")),
        }
    }

    pub fn install_local_apple_font(&mut self, src: PathBuf) {
        let Some(root) = self.current_root() else {
            self.set_banner(true, "Create or select a Mac before installing fonts.");
            return;
        };
        let Some(fname) = src.file_name().map(|s| s.to_owned()) else {
            self.set_banner(true, "Invalid font file path.");
            return;
        };
        let dst_dir = root.join("System/Library/Fonts");
        if let Err(e) = std::fs::create_dir_all(&dst_dir) {
            self.set_banner(true, format!("Failed to create Fonts directory: {e}"));
            return;
        }
        let dst = dst_dir.join(&fname);
        match std::fs::copy(&src, &dst) {
            Ok(_) => {
                let msg = format!(
                    "Installed font '{}' into /System/Library/Fonts/.",
                    fname.to_string_lossy()
                );
                self.log_line(format!("[fonts] {msg}"));
                self.set_banner(false, msg);
            }
            Err(e) => self.set_banner(true, format!("Failed to copy font: {e}")),
        }
    }

    pub fn swap_all_installed_libs(&mut self, use_rust_native: bool) {
        let Some(root) = self.current_root() else {
            self.set_banner(true, "Create or select a Mac before swapping library variants.");
            return;
        };
        let layout = PrefixLayout::new(root.clone());
        let dylibs = darwin_prefix::list_installed_macho_dylibs(&layout);
        let mut entries = Self::read_lib_overrides(&root);
        if use_rust_native {
            for p in &dylibs {
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    entries.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
                    entries.push((name.to_string(), "native".to_string()));
                }
            }
            // Also ensure common Apple framework names default to native when no prefix dylibs exist yet
            if dylibs.is_empty() {
                entries.retain(|(k, _)| !k.eq_ignore_ascii_case("libswiftCore.dylib"));
                entries.push(("libswiftCore.dylib".to_string(), "native".to_string()));
            }
        } else {
            for p in &dylibs {
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    entries.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
                    entries.push((name.to_string(), "macho".to_string()));
                }
            }
            if dylibs.is_empty() {
                entries.retain(|(k, _)| !k.eq_ignore_ascii_case("libswiftCore.dylib"));
                entries.push(("libswiftCore.dylib".to_string(), "macho".to_string()));
            }
        }
        let msg = if use_rust_native {
            format!(
                "Swapped {} prefix library override(s) to macrun Rust (native).",
                dylibs.len().max(1)
            )
        } else {
            format!(
                "Swapped {} prefix library override(s) to Apple / prefix Mach-O (provide your own Apple binaries).",
                dylibs.len().max(1)
            )
        };
        match Self::write_lib_overrides(&root, &entries) {
            Ok(()) => {
                self.log_line(format!("[libs] {msg}"));
                self.set_banner(false, msg);
            }
            Err(e) => self.set_banner(true, e),
        }
    }

    /// Enable or disable all `.dylib`s belonging to a specific catalog runtime (e.g. `swift-6.1`) as a whole.
    pub fn use_catalog_library(&mut self, id: &'static str, use_libraries: bool) {
        let Some(root) = self.current_root() else {
            self.set_banner(true, "Create or select a Mac before changing library overrides.");
            return;
        };
        let layout = PrefixLayout::new(root.clone());
        let mut names = darwin_prefix::list_catalog_library_files(&layout, id);
        if names.is_empty() {
            names = darwin_prefix::list_installed_macho_dylibs(&layout)
                .into_iter()
                .filter_map(|p| p.file_name().and_then(|n| n.to_str()).map(|s| s.to_string()))
                .filter(|n| n.starts_with("libswift"))
                .collect();
        }
        if names.is_empty() {
            self.set_banner(true, format!("No installed files found for {id}."));
            return;
        }
        let mode = if use_libraries { "macho" } else { "native" };
        let mut entries = Self::read_lib_overrides(&root);
        for name in &names {
            entries.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
            entries.push((name.clone(), mode.to_string()));
        }
        let msg = if use_libraries {
            format!("Enabled {id} Mach-O libraries as a whole ({} dylibs -> Apple/Swift Mach-O).", names.len())
        } else {
            format!("Swapped {id} libraries as a whole to macrun Rust ({} dylibs -> native).", names.len())
        };
        match Self::write_lib_overrides(&root, &entries) {
            Ok(()) => {
                self.log_line(format!("[libs] {msg}"));
                self.set_banner(false, msg);
            }
            Err(e) => self.set_banner(true, e),
        }
    }

    /// Bulk-enable all installed Swift runtime dylibs (`libswift*`) while preserving non-Swift overrides for A/B testing.
    pub fn set_swift_libs_mode(&mut self, use_macho: bool) {
        let Some(root) = self.current_root() else {
            self.set_banner(true, "Create or select a Mac before changing library overrides.");
            return;
        };
        let layout = PrefixLayout::new(root.clone());
        let swift_names: Vec<String> = darwin_prefix::list_installed_macho_dylibs(&layout)
            .into_iter()
            .filter_map(|p| {
                let is_swift_dir = p.parent().and_then(|d| d.file_name()).and_then(|n| n.to_str()) == Some("swift");
                let fname = p.file_name().and_then(|n| n.to_str()).map(|s| s.to_string())?;
                if is_swift_dir || fname.starts_with("libswift") {
                    Some(fname)
                } else {
                    None
                }
            })
            .collect();
        if swift_names.is_empty() {
            self.set_banner(true, "No Swift runtime dylibs installed in this prefix yet.");
            return;
        }
        let mode = if use_macho { "macho" } else { "native" };
        let mut entries = Self::read_lib_overrides(&root);
        for name in &swift_names {
            entries.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
            entries.push((name.clone(), mode.to_string()));
        }
        let msg = if use_macho {
            format!("Enabled all {} Swift Mach-O libraries (non-Swift overrides preserved for A/B testing).", swift_names.len())
        } else {
            format!("Swapped all {} Swift libraries to macrun Rust (native).", swift_names.len())
        };
        match Self::write_lib_overrides(&root, &entries) {
            Ok(()) => {
                self.log_line(format!("[libs] {msg}"));
                self.set_banner(false, msg);
            }
            Err(e) => self.set_banner(true, e),
        }
    }



    pub fn install_local_library(&mut self, path: PathBuf) {
        let Some(root) = self.current_root() else {
            self.set_banner(true, "Create or select a Mac before installing libraries.");
            return;
        };
        let Some(handle) = self.app_handle.clone() else {
            let layout = PrefixLayout::new(root);
            match darwin_prefix::install_runtime_libs(&layout, &path, None) {
                Ok(files) => self.set_banner(
                    false,
                    format!("Installed {} Mach-O library file(s).", files.len()),
                ),
                Err(e) => self.set_banner(true, e),
            }
            return;
        };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        self.busy_label = Some(format!("Installing library {name}..."));
        self.log_line(format!("[libs] Installing local library {name}..."));
        let _ = rune::task::spawn("macrun install local lib", move || {
            let layout = PrefixLayout::new(root);
            let res = darwin_prefix::install_runtime_libs(&layout, &path, None);
            let _ = handle.update(move |s, tx| {
                s.busy_label = None;
                match res {
                    Ok(files) => {
                        s.log_line(format!(
                            "[libs] Installed {name} ({} Mach-O item(s)).",
                            files.len()
                        ));
                        s.status_banner = Some((
                            false,
                            format!("Installed {name} ({} Mach-O item(s)).", files.len()),
                        ));
                    }
                    Err(e) => {
                        s.log_line(format!("[error] {name}: {e}"));
                        s.status_banner = Some((true, format!("Library install failed: {e}")));
                    }
                }
                tx.instant();
            });
        });
    }

    pub fn launch_app(&mut self, app_name: String, bundle_path: PathBuf) {
        self.run_macrun_subcommand("run", app_name, bundle_path, Vec::new());
    }

    pub fn trace_app(&mut self, app_name: String, bundle_path: PathBuf) {
        self.run_macrun_subcommand(
            "run",
            app_name,
            bundle_path,
            vec![
                ("MACRUN_TRACE_OUTLINE", "1"),
                ("MACRUN_TRACE_GUI", "1"),
            ],
        );
    }

    pub fn inspect_app(&mut self, app_name: String, bundle_path: PathBuf) {
        self.run_macrun_subcommand("inspect", app_name, bundle_path, Vec::new());
    }

    pub fn analyze_app(&mut self, app_name: String, bundle_path: PathBuf) {
        let Some(prefix_root) = self.current_root() else {
            self.set_banner(true, "Create or select a Mac before analyzing an app.");
            return;
        };
        let macrun_exe = find_macrun_binary();
        let args = vec![
            "analyze".to_string(),
            "--monitor".to_string(),
            "--timeout".to_string(),
            "15".to_string(),
            "--prefix".to_string(),
            prefix_root.display().to_string(),
            bundle_path.display().to_string(),
        ];
        self.tab = ActiveTab::Console;
        self.log_line(format!("[exec] {} {}", macrun_exe.display(), args.join(" ")));
        let Some(handle) = self.app_handle.clone() else {
            self.set_banner(
                true,
                "No live AppHandle available to spawn `macrun analyze`.",
            );
            return;
        };

        let task_id = self.alloc_session_id();
        if self.active_session.is_none() {
            self.busy_label = Some(format!("Analyzing '{app_name}' (15s crash monitor)..."));
        }
        let task_name = format!("macrun analyze {app_name}");
        let backend_env = match self.current().map(|p| p.display_backend).unwrap_or_default() {
            DisplayBackendMode::Auto => None,
            other => Some(other.as_str()),
        };
        spawn_streaming_macrun(
            handle,
            task_id,
            None,
            task_name,
            macrun_exe,
            args,
            backend_env,
            Vec::new(),
            move |s, exit_code, ok, report| {
                s.last_report = report.clone();
                if ok {
                    let timed_out = report
                        .as_deref()
                        .is_some_and(|r| r.contains("Verdict:          TIMEOUT"));
                    if timed_out {
                        s.status_banner = Some((
                            false,
                            format!("`{app_name}` monitored cleanly with 0 crashes (see Console)."),
                        ));
                    } else {
                        s.status_banner = Some((
                            false,
                            format!("`{app_name}` analysis finished cleanly (exit {exit_code})."),
                        ));
                    }
                } else {
                    s.status_banner = Some((
                        true,
                        format!("`{app_name}` crashed during monitor (exit {exit_code}) — click Copy Report."),
                    ));
                }
            },
        );
    }

    pub fn run_doctor(&mut self) {
        let macrun_exe = find_macrun_binary();
        let mut args = vec!["doctor".to_string(), "--latest".to_string()];
        if let Some(root) = self.current_root() {
            args.push("--prefix".to_string());
            args.push(root.display().to_string());
        }
        self.tab = ActiveTab::Console;
        self.log_line(format!("[exec] {} {}", macrun_exe.display(), args.join(" ")));
        let Some(handle) = self.app_handle.clone() else {
            self.set_banner(
                true,
                "No live AppHandle available to spawn `macrun doctor`.",
            );
            return;
        };

        let task_id = self.alloc_session_id();
        if self.active_session.is_none() {
            self.busy_label = Some("Running macrun doctor --latest...".to_string());
        }
        spawn_streaming_macrun(
            handle,
            task_id,
            None,
            "macrun doctor".to_string(),
            macrun_exe,
            args,
            None,
            Vec::new(),
            move |s, exit_code, ok, report| {
                s.last_report = report;
                if ok {
                    s.status_banner = Some((false, "Doctor check completed — see Console.".to_string()));
                } else {
                    s.status_banner = Some((
                        true,
                        format!("Doctor check exited with status {exit_code} — see Console."),
                    ));
                }
            },
        );
    }

    pub fn is_app_running(&self, prefix_root: &Path, app_name: &str) -> Option<u32> {
        let active = self.active_session.as_ref()?;
        if active.prefix_root == prefix_root && active.app_name == app_name {
            Some(active.pid)
        } else {
            None
        }
    }

    pub fn close_active_session(&mut self) {
        self.stop_active_session(false);
    }

    pub fn kill_active_session(&mut self) {
        self.stop_active_session(true);
    }

    pub fn stop_active_session(&mut self, force: bool) {
        let Some(active) = self.active_session.clone() else {
            self.set_banner(false, "No app is currently running.");
            return;
        };
        let (sig, sig_name, verb) = if force {
            (9, "SIGKILL", "Killed")
        } else {
            (15, "SIGTERM", "Closing")
        };
        let signaled = signal_process_tree(active.pid, sig);
        self.log_line(format!(
            "[ui] sent {sig_name} to '{}' (PID {}, {} process(es) signaled)",
            active.app_name, active.pid, signaled
        ));
        if signaled > 0 {
            self.set_banner(
                false,
                format!("{verb} '{}' (PID {})...", active.app_name, active.pid),
            );
        } else {
            // Process already gone; clear stale active session if needed.
            self.active_session = None;
            self.busy_label = None;
            self.set_banner(
                false,
                format!("'{}' (PID {}) is no longer running.", active.app_name, active.pid),
            );
        }
    }

    fn run_macrun_subcommand(
        &mut self,
        verb: &'static str,
        app_name: String,
        bundle_path: PathBuf,
        extra_env: Vec<(&'static str, &'static str)>,
    ) {
        let Some(summary) = self.current().cloned() else {
            return;
        };
        let prefix_root = summary.root.clone();
        let prefix_name = summary.name.clone();
        let macrun_exe = find_macrun_binary();
        let args = vec![
            verb.to_string(),
            "--prefix".to_string(),
            prefix_root.display().to_string(),
            bundle_path.display().to_string(),
        ];
        let env_prefix = if extra_env.is_empty() {
            String::new()
        } else {
            format!(
                "{} ",
                extra_env
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect::<Vec<_>>()
                    .join(" ")
            )
        };
        let command_line = format!("{env_prefix}{} {}", macrun_exe.display(), args.join(" "));
        if verb == "run" {
            self.session_logs.clear();
        }
        if verb == "inspect" || !extra_env.is_empty() {
            self.tab = ActiveTab::Console;
        }
        self.log_line(format!("[exec] {command_line}"));
        let Some(handle) = self.app_handle.clone() else {
            self.set_banner(
                true,
                format!("No live AppHandle available to spawn `macrun {verb}`."),
            );
            return;
        };

        let task_id = self.alloc_session_id();
        let pending_session = if verb == "run" {
            Some(PendingSessionInfo {
                session_id: task_id,
                app_name: app_name.clone(),
                prefix_name,
                prefix_root,
                command: command_line,
            })
        } else {
            None
        };

        if verb == "run" || self.active_session.is_none() {
            self.busy_label = Some(format!(
                "{} '{}'...",
                if verb == "run" { "Running" } else { "Inspecting" },
                app_name
            ));
        }

        let backend_env = match summary.display_backend {
            DisplayBackendMode::Auto => None,
            other => Some(other.as_str()),
        };
        spawn_streaming_macrun(
            handle,
            task_id,
            pending_session,
            format!("macrun {verb}"),
            macrun_exe,
            args,
            backend_env,
            extra_env,
            move |s, exit_code, ok, report| {
                if let Some(r) = report {
                    if r.contains("--- BEGIN MACRUN CRASH REPORT ---") {
                        s.last_report = Some(r);
                    }
                }
                if ok {
                    s.status_banner = Some((
                        false,
                        format!("`{app_name}` ({verb}) finished with exit code {exit_code}."),
                    ));
                } else {
                    s.status_banner = Some((
                        true,
                        format!("`{app_name}` ({verb}) exited with status {exit_code} — see Console."),
                    ));
                }
            },
        );
    }
}

struct PendingSessionInfo {
    session_id: u64,
    app_name: String,
    prefix_name: String,
    prefix_root: PathBuf,
    command: String,
}

/// Send `sig` (e.g. `SIGTERM` = 15 or `SIGKILL` = 9) to `root_pid` and any child processes
/// discovered in `/proc/<pid>/task/*/children`. Returns the number of processes successfully signaled.
fn signal_process_tree(root_pid: u32, sig: i32) -> usize {
    #[cfg(unix)]
    {
        let mut pids = vec![root_pid];
        let mut idx = 0;
        while idx < pids.len() && pids.len() < 128 {
            let pid = pids[idx];
            idx += 1;
            let task_dir = format!("/proc/{pid}/task");
            if let Ok(entries) = std::fs::read_dir(&task_dir) {
                for entry in entries.flatten() {
                    let children_path = entry.path().join("children");
                    if let Ok(text) = std::fs::read_to_string(&children_path) {
                        for tok in text.split_whitespace() {
                            if let Ok(child) = tok.parse::<u32>() {
                                if !pids.contains(&child) {
                                    pids.push(child);
                                }
                            }
                        }
                    }
                }
            }
        }
        // Signal children first, then root_pid (100% safe Rust; macrun-ui forbids unsafe).
        let sig_arg = format!("-{sig}");
        let mut count = 0usize;
        for pid in pids.into_iter().rev() {
            if pid > 0 {
                if let Ok(st) = Command::new("kill")
                    .arg(&sig_arg)
                    .arg(pid.to_string())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status()
                {
                    if st.success() {
                        count += 1;
                    }
                }
            }
        }
        count
    }
    #[cfg(not(unix))]
    {
        let _ = (root_pid, sig);
        0
    }
}

fn spawn_pipe_streamer<R: Read + Send + 'static>(
    reader: R,
    handle: rune::AppHandle<AppState>,
    captured: Arc<Mutex<Vec<String>>>,
    is_stderr: bool,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut br = BufReader::new(reader);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match br.read_until(b'\n', &mut buf) {
                Ok(0) => break,
                Ok(_) => {
                    let raw = String::from_utf8_lossy(&buf)
                        .trim_end_matches(['\r', '\n'])
                        .to_string();
                    if let Ok(mut g) = captured.lock() {
                        g.push(raw.clone());
                    }
                    let display = if is_stderr {
                        format!("[stderr] {raw}")
                    } else {
                        raw
                    };
                    let _ = handle.update(move |s, tx| {
                        s.log_line(display);
                        tx.instant();
                    });
                }
                Err(_) => break,
            }
        }
    })
}

fn find_marked_report_block(lines: &[String]) -> Option<String> {
    let begin_idx = lines
        .iter()
        .rposition(|l| l.contains("--- BEGIN MACRUN CRASH REPORT ---"))?;
    let end_idx = lines
        .iter()
        .rposition(|l| l.contains("--- END MACRUN CRASH REPORT ---"))?;
    if begin_idx <= end_idx {
        Some(lines[begin_idx..=end_idx].join("\n"))
    } else {
        None
    }
}

fn extract_report_block(stdout_lines: &[String], stderr_lines: &[String]) -> Option<String> {
    if let Some(block) = find_marked_report_block(stdout_lines) {
        return Some(block);
    }
    if let Some(block) = find_marked_report_block(stderr_lines) {
        return Some(block);
    }
    if !stdout_lines.is_empty() {
        return Some(stdout_lines.join("\n"));
    }
    if !stderr_lines.is_empty() {
        return Some(stderr_lines.join("\n"));
    }
    None
}

fn spawn_streaming_macrun<F>(
    handle: rune::AppHandle<AppState>,
    task_id: u64,
    pending_session: Option<PendingSessionInfo>,
    task_name: String,
    macrun_exe: PathBuf,
    args: Vec<String>,
    display_backend_env: Option<&'static str>,
    extra_env: Vec<(&'static str, &'static str)>,
    on_done: F,
) where
    F: FnOnce(&mut AppState, i32, bool, Option<String>) + Send + 'static,
{
    let is_app_run = pending_session.is_some();
    let _ = rune::task::spawn(task_name, move || {
        let mut cmd = Command::new(&macrun_exe);
        cmd.args(&args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        if let Some(backend) = display_backend_env {
            cmd.env("MACRUN_BACKEND", backend);
        }
        for (k, v) in extra_env {
            cmd.env(k, v);
        }
        let spawn_res = cmd.spawn();

        match spawn_res {
            Ok(mut child) => {
                let child_pid = child.id();
                if let Some(info) = pending_session {
                    let started_at = format_system_time_utc(SystemTime::now());
                    let _ = handle.update(move |s, tx| {
                        s.active_session = Some(ActiveSession {
                            session_id: info.session_id,
                            pid: child_pid,
                            app_name: info.app_name,
                            prefix_name: info.prefix_name,
                            prefix_root: info.prefix_root,
                            command: info.command,
                            started_at,
                            started_instant: Instant::now(),
                        });
                        tx.instant();
                    });
                }

                let stdout_lines = Arc::new(Mutex::new(Vec::new()));
                let stderr_lines = Arc::new(Mutex::new(Vec::new()));
                let t_out = child.stdout.take().map(|out| {
                    spawn_pipe_streamer(out, handle.clone(), Arc::clone(&stdout_lines), false)
                });
                let t_err = child.stderr.take().map(|err| {
                    spawn_pipe_streamer(err, handle.clone(), Arc::clone(&stderr_lines), true)
                });

                let status_res = child.wait();
                if let Some(t) = t_out {
                    let _ = t.join();
                }
                if let Some(t) = t_err {
                    let _ = t.join();
                }

                let collected_out: Vec<String> = stdout_lines
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                let collected_err: Vec<String> = stderr_lines
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                let report = extract_report_block(&collected_out, &collected_err);

                let ended_at = format_system_time_utc(SystemTime::now());
                let _ = handle.update(move |s, tx| {
                    if is_app_run
                        && s.active_session
                            .as_ref()
                            .is_some_and(|a| a.session_id == task_id)
                    {
                        if let Some(active) = s.active_session.take() {
                            let exit_status = match &status_res {
                                Ok(st) => match st.code() {
                                    Some(c) => format!("exit code {c}"),
                                    None => "terminated by signal".to_string(),
                                },
                                Err(e) => format!("wait error: {e}"),
                            };
                            s.last_session = Some(LastSession {
                                session_id: active.session_id,
                                pid: active.pid,
                                app_name: active.app_name,
                                prefix_name: active.prefix_name,
                                prefix_root: active.prefix_root,
                                command: active.command,
                                started_at: active.started_at,
                                ended_at,
                                exit_status,
                            });
                        }
                    }

                    if let Some(ref active) = s.active_session {
                        s.busy_label = Some(format!("Running '{}'...", active.app_name));
                    } else {
                        s.busy_label = None;
                    }

                    match status_res {
                        Ok(st) => {
                            let code = st.code().unwrap_or(-1);
                            on_done(s, code, st.success(), report);
                        }
                        Err(e) => {
                            s.log_line(format!("[error] failed waiting for {}: {e}", macrun_exe.display()));
                            s.status_banner = Some((
                                true,
                                format!("Failed waiting for `macrun`: {e}"),
                            ));
                        }
                    }
                    tx.instant();
                });
            }
            Err(e) => {
                let _ = handle.update(move |s, tx| {
                    if let Some(ref active) = s.active_session {
                        s.busy_label = Some(format!("Running '{}'...", active.app_name));
                    } else {
                        s.busy_label = None;
                    }
                    s.log_line(format!("[error] failed to spawn {}: {e}", macrun_exe.display()));
                    s.status_banner = Some((
                        true,
                        format!("Could not run `macrun` ({}): {e}", macrun_exe.display()),
                    ));
                    tx.instant();
                });
            }
        }
    });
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::views::view;
    use rune::{Env, Runtime};

    fn find_all_by_label(rt: &Runtime<AppState>, label: &str) -> Vec<(f32, f32)> {
        let tree = rt.accessibility_tree();
        tree.nodes
            .iter()
            .filter(|(_, n)| n.label() == Some(label))
            .filter_map(|(_, n)| {
                n.bounds()
                    .map(|r| (((r.x0 + r.x1) * 0.5) as f32, ((r.y0 + r.y1) * 0.5) as f32))
            })
            .collect()
    }

    #[test]
    fn capture_debug_button_unambiguous_enabled_and_banner_visible_while_busy() {
        let mut child = Command::new("sleep").arg("3").spawn().expect("spawn sleep");
        let child_pid = child.id();

        let mut state = AppState::demo_state();
        state.busy_label = Some("Running 'Blackmagic Streaming Setup'...".into());
        state.active_session = Some(ActiveSession {
            session_id: 42,
            pid: child_pid,
            app_name: "Blackmagic Streaming Setup".into(),
            prefix_name: "Sonoma-Studio".into(),
            prefix_root: PathBuf::from("/tmp/nonexistent_sonoma_studio"),
            command: "macrun run Blackmagic".into(),
            started_at: "2026-12-11T00:00:00Z".into(),
            started_instant: Instant::now(),
        });
        state.log_line("[stdout] connecting to WebPresenter4K");

        let mut rt = Runtime::new(state, view, (1080.0, 700.0), Env::new(true, 1.0));
        rt.frame(0.0);

        let matches = find_all_by_label(&rt, "Capture / Debug");
        assert_eq!(matches.len(), 1, "expected exactly one Capture / Debug button");
        let (cx, cy) = matches[0];
        rt.pointer_down(cx, cy);
        rt.pointer_up(cx, cy);
        rt.frame(0.0);

        assert_eq!(rt.state.tab, ActiveTab::Console);
        assert_eq!(rt.state.console_view, ConsoleView::DebugSnapshot);
        let snap = rt
            .state
            .last_debug_snapshot
            .as_ref()
            .expect("snapshot populated synchronously");
        assert!(snap.contains(&format!("[PID {child_pid}]")));
        assert!(snap.contains("[stdout] connecting to WebPresenter4K"));

        // Both busy_label and status_banner must remain set and visible in the accessibility tree
        assert!(rt.state.busy_label.is_some());
        assert!(rt.state.status_banner.is_some());
        let banner_msg = rt.state.status_banner.as_ref().unwrap().1.clone();
        let tree_text = format!("{:?}", rt.accessibility_tree());
        assert!(tree_text.contains("Running 'Blackmagic Streaming Setup'..."));
        assert!(tree_text.contains(&banner_msg));

        // Copy Snapshot button must now be visible and work while busy
        let copy_btns = find_all_by_label(&rt, "Copy Snapshot");
        assert_eq!(copy_btns.len(), 1);
        let (bx, by) = copy_btns[0];
        rt.pointer_down(bx, by);
        rt.pointer_up(bx, by);
        rt.frame(0.0);
        assert_eq!(
            rt.state.status_banner.as_ref().map(|(e, m)| (*e, m.as_str())),
            Some((false, "Copied debug snapshot to clipboard."))
        );

        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn subcommands_do_not_clobber_active_session_or_session_logs() {
        let mut state = AppState::demo_state();
        state.busy_label = Some("Running 'Streaming Setup'...".into());
        state.active_session = Some(ActiveSession {
            session_id: 99,
            pid: std::process::id(),
            app_name: "Streaming Setup".into(),
            prefix_name: "Sonoma-Studio".into(),
            prefix_root: PathBuf::from("/tmp/prefix_iso"),
            command: "macrun run Streaming".into(),
            started_at: "2026-12-11T00:00:00Z".into(),
            started_instant: Instant::now(),
        });
        state.log_line("important early app log");

        state.run_doctor();
        state.inspect_app("Dummy".into(), PathBuf::from("/tmp/Dummy.app"));
        state.analyze_app("Dummy".into(), PathBuf::from("/tmp/Dummy.app"));

        assert_eq!(state.active_session.as_ref().map(|a| a.session_id), Some(99));
        assert_eq!(
            state.busy_label.as_deref(),
            Some("Running 'Streaming Setup'...")
        );
        assert!(state.session_logs.iter().any(|l| l == "important early app log"));
    }

    #[test]
    fn write_snapshot_to_path_writes_exact_content_and_reports_errors() {
        let tmp = std::env::temp_dir().join(format!(
            "macrun_ui_save_snap_test_{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&tmp);
        let out_file = tmp.join("nested").join("snap.txt");
        let payload = "line1\nline2\nfull untruncated snapshot\n";

        AppState::write_snapshot_to_path(payload, &out_file).expect("should write snapshot");
        assert_eq!(std::fs::read_to_string(&out_file).unwrap(), payload);

        // Attempting to write to an existing directory path must fail cleanly
        let err = AppState::write_snapshot_to_path(payload, &tmp).unwrap_err();
        assert!(err.contains("Failed saving debug snapshot"));

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn stop_and_kill_active_session_terminates_live_child() {
        let mut child = Command::new("sleep").arg("30").spawn().expect("spawn sleep");
        let pid = child.id();
        let prefix_root = PathBuf::from("/tmp/macrun-stop-test");
        let mut state = AppState::default();
        state.active_session = Some(ActiveSession {
            session_id: 1,
            pid,
            app_name: "QLab".into(),
            prefix_name: "streaming".into(),
            prefix_root: prefix_root.clone(),
            command: "sleep 30".into(),
            started_at: "2026-12-11T00:00:00Z".into(),
            started_instant: Instant::now(),
        });
        assert_eq!(state.is_app_running(&prefix_root, "QLab"), Some(pid));
        assert_eq!(state.is_app_running(&prefix_root, "OtherApp"), None);

        state.kill_active_session();
        let status = child.wait().expect("wait killed child");
        assert!(!status.success());
        assert!(state
            .console_lines
            .iter()
            .any(|l| l.contains("sent SIGKILL to 'QLab'")));
    }
}
