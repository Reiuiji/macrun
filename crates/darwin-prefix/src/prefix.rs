//! macOS Prefix ("Bottle") layout compatible with both native `macrun` and Wine/Bottles/Lutris prefixes.

use std::env;
use std::fmt;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use darwin_dyld::resolve_app_bundle;
use darwin_sys::mounts::MacFilesystemSettings;
use darwin_sys::os_version::MacOsVersionProfile;
use darwin_sys::security::MacSecuritySettings;

use crate::versions::{ABSTRACT_FRAMEWORKS, ABSTRACT_USR_LIBS, MacOsVersionEnv};

#[derive(Debug, Clone)]
pub struct InstalledApp {
    pub name: String,
    pub bundle_id: Option<String>,
    pub bundle_path: PathBuf,
    pub executable_path: PathBuf,
    pub shortcut_exe: Option<PathBuf>,
}

/// Host display server backend preference for GUI apps in a prefix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DisplayBackendMode {
    #[default]
    Auto,
    Wayland,
    X11,
}

impl DisplayBackendMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Wayland => "wayland",
            Self::X11 => "x11",
        }
    }

    pub fn from_str_lossy(s: &str) -> Self {
        match s.trim().to_ascii_lowercase().as_str() {
            "wayland" | "wl" => Self::Wayland,
            "x11" | "xwayland" => Self::X11,
            _ => Self::Auto,
        }
    }

    pub fn from_toml(text: &str) -> Self {
        let mut in_graphics = false;
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                in_graphics = line == "[graphics]";
                continue;
            }
            if in_graphics {
                if let Some((k, v)) = line.split_once('=') {
                    if k.trim() == "backend" {
                        return Self::from_str_lossy(v.trim().trim_matches('"'));
                    }
                }
            }
        }
        Self::Auto
    }

    pub fn to_toml_section(self) -> String {
        format!("[graphics]\nbackend = \"{}\"\n", self.as_str())
    }
}

impl fmt::Display for DisplayBackendMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Auto => f.write_str("Auto"),
            Self::Wayland => f.write_str("Wayland"),
            Self::X11 => f.write_str("X11"),
        }
    }
}

#[derive(Debug, Clone)]
pub struct PrefixSummary {
    pub name: String,
    pub root: PathBuf,
    pub profile: MacOsVersionProfile,
    pub is_legacy_nested: bool,
    pub has_wine_compat: bool,
    pub apps: Vec<InstalledApp>,
    pub security: MacSecuritySettings,
    pub filesystem: MacFilesystemSettings,
    pub display_backend: DisplayBackendMode,
    pub custom_cert_count: usize,
    pub frameworks: Vec<String>,
}

/// Default directory containing standalone native macOS prefixes (`$MACRUN_PREFIXES_DIR` or
/// `$HOME/.local/share/macrun/prefixes`).
pub fn default_prefixes_dir() -> PathBuf {
    if let Ok(p) = env::var("MACRUN_PREFIXES_DIR") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    let home = env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    PathBuf::from(home)
        .join(".local")
        .join("share")
        .join("macrun")
        .join("prefixes")
}

#[derive(Debug, Clone)]
pub struct PrefixLayout {
    pub root: PathBuf,
}

impl PrefixLayout {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Resolve active prefix from explicit arg -> `$MACRUN_PREFIX` -> `$WINEPREFIX` -> default path.
    pub fn resolve(explicit: Option<&Path>) -> Self {
        if let Some(p) = explicit {
            return Self::new(p.to_path_buf());
        }
        if let Ok(p) = env::var("MACRUN_PREFIX") {
            if !p.is_empty() {
                return Self::new(PathBuf::from(p));
            }
        }
        if let Ok(p) = env::var("WINEPREFIX") {
            if !p.is_empty() {
                return Self::new(PathBuf::from(p));
            }
        }
        let home = env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
        let _ = home;
        Self::new(default_prefixes_dir().join("default"))
    }

    pub fn is_legacy_nested(&self) -> bool {
        self.root.join("macos").is_dir() && !self.root.join("Applications").is_dir()
    }

    pub fn has_wine_compat(&self) -> bool {
        self.drive_c().is_dir() || self.root.join("system.reg").is_file()
    }

    pub fn macos_root(&self) -> PathBuf {
        let legacy = self.root.join("macos");
        if legacy.is_dir() && !self.root.join("Applications").is_dir() {
            legacy
        } else {
            self.root.clone()
        }
    }

    pub fn applications_dir(&self) -> PathBuf {
        self.macos_root().join("Applications")
    }

    pub fn library_dir(&self) -> PathBuf {
        self.macos_root().join("Library")
    }

    pub fn drive_c(&self) -> PathBuf {
        self.root.join("drive_c")
    }

    pub fn launchers_dir(&self) -> PathBuf {
        self.drive_c().join("macrun-apps")
    }

    /// Initialize the native macOS prefix directory layout directly under `self.root`
    /// (`Applications`, `Library`, `System`, `Users`, `Volumes`, `private`, `usr`).
    pub fn init(&self) -> Result<(), String> {
        self.init_with_options(None, None, false).map(|_| ())
    }

    /// Initialize this prefix, optionally linking against an independent macOS version environment
    /// (`version_dir` or `$MACRUN_VERSION_DIR`) or applying a specific OS `profile_override`.
    pub fn init_with_version(
        &self,
        version_dir: Option<&Path>,
        profile_override: Option<&MacOsVersionProfile>,
    ) -> Result<MacOsVersionProfile, String> {
        self.init_with_options(version_dir, profile_override, false)
    }

    /// Initialize this prefix with explicit `wine_compat` control (`drive_c`, `dosdevices`, `*.reg`).
    pub fn init_with_options(
        &self,
        version_dir: Option<&Path>,
        profile_override: Option<&MacOsVersionProfile>,
        wine_compat: bool,
    ) -> Result<MacOsVersionProfile, String> {
        let macos = self.macos_root();
        let dirs = [
            macos.join("Applications"),
            macos.join("Library").join("Application Support"),
            macos.join("Library").join("Caches"),
            macos.join("Library").join("Fonts"),
            macos.join("Library").join("Frameworks"),
            macos.join("Library").join("Keychains").join("certs"),
            macos.join("Library").join("Preferences"),
            macos.join("System").join("Applications"),
            macos.join("System").join("Library").join("Frameworks"),
            macos.join("System").join("Library").join("CoreServices"),
            macos.join("System").join("Library").join("Fonts"),
            macos.join("usr").join("lib").join("system"),
            macos.join("Users").join("user").join("Desktop"),
            macos.join("Users").join("user").join("Documents"),
            macos.join("Users").join("user").join("Downloads"),
            macos.join("Users").join("user").join("Pictures"),
            macos.join("Users").join("user").join("Movies"),
            macos.join("Users").join("user").join("Music"),
            macos
                .join("Users")
                .join("user")
                .join("Library")
                .join("Application Support"),
            macos
                .join("Users")
                .join("user")
                .join("Library")
                .join("Caches"),
            macos
                .join("Users")
                .join("user")
                .join("Library")
                .join("Keychains"),
            macos
                .join("Users")
                .join("user")
                .join("Library")
                .join("Preferences"),
            macos.join("private").join("tmp"),
            macos.join("private").join("var").join("folders"),
            macos.join("private").join("var").join("tmp"),
            macos.join("private").join("etc"),
            macos.join("Volumes"),
        ];

        for d in &dirs {
            fs::create_dir_all(d)
                .map_err(|e| format!("failed to create {}: {e}", d.display()))?;
        }

        ensure_symlink(
            Path::new(".."),
            &macos.join("Volumes").join("Macintosh HD"),
        );
        ensure_compat_fonts(&macos);

        let want_wine = wine_compat || self.has_wine_compat();
        if want_wine {
            let wine_dirs = [
                self.drive_c().join("windows").join("system32"),
                self.drive_c().join("windows").join("syswow64"),
                self.drive_c().join("users").join("user"),
                self.launchers_dir(),
                self.root.join("dosdevices"),
            ];
            for d in &wine_dirs {
                fs::create_dir_all(d)
                    .map_err(|e| format!("failed to create {}: {e}", d.display()))?;
            }
            let (apps_rel, lib_rel) = if self.is_legacy_nested() {
                ("../macos/Applications", "../macos/Library")
            } else {
                ("../Applications", "../Library")
            };
            ensure_symlink(Path::new(apps_rel), &self.drive_c().join("Applications"));
            ensure_symlink(Path::new(apps_rel), &self.drive_c().join("Program Files"));
            ensure_symlink(Path::new(lib_rel), &self.drive_c().join("Library"));
            ensure_symlink(
                Path::new("../drive_c"),
                &self.root.join("dosdevices").join("c:"),
            );
            ensure_symlink(Path::new("/"), &self.root.join("dosdevices").join("z:"));

            let user_reg = self.root.join("user.reg");
            if !user_reg.exists() {
                let _ = fs::write(
                    &user_reg,
                    "WINE REGISTRY Version 2\n;; macrun user registry\n#arch=win64\n",
                );
            }
            let userdef_reg = self.root.join("userdef.reg");
            if !userdef_reg.exists() {
                let _ = fs::write(
                    &userdef_reg,
                    "WINE REGISTRY Version 2\n;; macrun default user registry\n#arch=win64\n",
                );
            }
            let marker = self.root.join(".update-timestamp");
            if !marker.exists() {
                let _ = fs::write(&marker, "disable\n");
            }
            let kernel32_stub = self
                .drive_c()
                .join("windows")
                .join("system32")
                .join("kernel32.dll");
            if !kernel32_stub.exists() {
                let _ = fs::write(&kernel32_stub, b"macrun wine-compat marker\n");
            }
        }

        let env_vdir = env::var("MACRUN_VERSION_DIR")
            .ok()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .filter(|p| p.join("version.toml").is_file());
        let effective_vdir = version_dir.map(PathBuf::from).or(env_vdir);
        if let Some(vdir) = effective_vdir {
            return self.link_version(&vdir);
        }

        let profile = profile_override
            .cloned()
            .unwrap_or_else(|| self.read_version_profile());
        if want_wine {
            self.write_system_reg(&profile, profile_override.is_some());
        }

        let plist_path = macos
            .join("System")
            .join("Library")
            .join("CoreServices")
            .join("SystemVersion.plist");
        if profile_override.is_some() || plist_path.symlink_metadata().is_err() {
            let _ = fs::write(&plist_path, profile.system_version_plist());
        }

        let meta = self.root.join("macrun.toml");
        if profile_override.is_some() || !meta.exists() {
            let security = self.read_security_settings();
            let fs_cfg = self.read_filesystem_settings();
            let display_backend = self.read_display_backend();
            let _ = self.write_macrun_toml(&profile, None, &security, &fs_cfg, display_backend);
        }

        let _ = self.sync_volume_mounts(&self.read_filesystem_settings());

        Ok(profile)
    }

    /// Link this prefix's `/System/Library/Frameworks`, `SystemVersion.plist`, and `/usr/lib/*.dylib`
    /// to an independent macOS version environment directory (without touching user apps in
    /// `/Applications` or third-party frameworks in `/Library/Frameworks`).
    pub fn link_version(&self, version_dir: &Path) -> Result<MacOsVersionProfile, String> {
        let env_ver = MacOsVersionEnv::load(version_dir)?;
        let rootfs = env_ver.rootfs_dir();
        if !rootfs.is_dir() {
            return Err(format!(
                "version environment '{}' has no rootfs at {}",
                env_ver.id,
                rootfs.display()
            ));
        }

        let macos = self.macos_root();
        let coresvc = macos.join("System").join("Library").join("CoreServices");
        let fw_dir = macos.join("System").join("Library").join("Frameworks");
        let usr_lib_sys = macos.join("usr").join("lib").join("system");
        for d in [&coresvc, &fw_dir, &usr_lib_sys] {
            fs::create_dir_all(d)
                .map_err(|e| format!("failed to create {}: {e}", d.display()))?;
        }

        let src_plist = rootfs
            .join("System")
            .join("Library")
            .join("CoreServices")
            .join("SystemVersion.plist");
        if src_plist.is_file() {
            replace_symlink(&src_plist, &coresvc.join("SystemVersion.plist"))?;
        }

        for fw in ABSTRACT_FRAMEWORKS {
            let name = format!("{fw}.framework");
            let src = rootfs
                .join("System")
                .join("Library")
                .join("Frameworks")
                .join(&name);
            if src.exists() {
                replace_symlink(&src, &fw_dir.join(&name))?;
            }
        }

        let usr_lib = macos.join("usr").join("lib");
        for rel in ABSTRACT_USR_LIBS {
            let src = rootfs.join("usr").join("lib").join(rel);
            if src.exists() {
                replace_symlink(&src, &usr_lib.join(rel))?;
            }
        }

        replace_symlink(&env_ver.root, &self.root.join("runtime"))?;

        let security = self.read_security_settings();
        let fs_cfg = self.read_filesystem_settings();
        let display_backend = self.read_display_backend();
        self.write_macrun_toml(&env_ver.profile, Some(&env_ver.root), &security, &fs_cfg, display_backend)?;
        if self.has_wine_compat() {
            self.write_system_reg(&env_ver.profile, true);
        }

        Ok(env_ver.profile)
    }

    /// Update this prefix's emulated macOS profile without linking an external version dir.
    pub fn set_version_profile(&self, profile: &MacOsVersionProfile) -> Result<(), String> {
        let rt_link = self.root.join("runtime");
        if rt_link.symlink_metadata().is_ok() {
            let _ = remove_any(&rt_link);
        }
        let coresvc = self
            .macos_root()
            .join("System")
            .join("Library")
            .join("CoreServices");
        fs::create_dir_all(&coresvc)
            .map_err(|e| format!("failed to create {}: {e}", coresvc.display()))?;
        let plist = coresvc.join("SystemVersion.plist");
        if plist.symlink_metadata().is_ok() {
            remove_any(&plist)?;
        }
        fs::write(&plist, profile.system_version_plist())
            .map_err(|e| format!("failed to write {}: {e}", plist.display()))?;
        let security = self.read_security_settings();
        let fs_cfg = self.read_filesystem_settings();
        let display_backend = self.read_display_backend();
        self.write_macrun_toml(profile, None, &security, &fs_cfg, display_backend)?;
        if self.has_wine_compat() {
            self.write_system_reg(profile, true);
        }
        Ok(())
    }

    pub fn custom_certs_dir(&self) -> PathBuf {
        self.macos_root()
            .join("Library")
            .join("Keychains")
            .join("certs")
    }

    pub fn read_security_settings(&self) -> MacSecuritySettings {
        let meta = self.root.join("macrun.toml");
        if let Ok(text) = fs::read_to_string(&meta) {
            return MacSecuritySettings::from_toml(&text);
        }
        MacSecuritySettings::default()
    }

    pub fn set_security_settings(&self, settings: &MacSecuritySettings) -> Result<(), String> {
        fs::create_dir_all(&self.root)
            .map_err(|e| format!("failed to create {}: {e}", self.root.display()))?;
        fs::create_dir_all(self.custom_certs_dir())
            .map_err(|e| format!("failed to create {}: {e}", self.custom_certs_dir().display()))?;
        let profile = self.read_version_profile();
        let linked = self.read_linked_version_dir();
        let fs_cfg = self.read_filesystem_settings();
        let display_backend = self.read_display_backend();
        self.write_macrun_toml(&profile, linked.as_deref(), settings, &fs_cfg, display_backend)
    }

    pub fn read_filesystem_settings(&self) -> MacFilesystemSettings {
        let meta = self.root.join("macrun.toml");
        if let Ok(text) = fs::read_to_string(&meta) {
            return MacFilesystemSettings::from_toml(&text);
        }
        MacFilesystemSettings::default()
    }

    pub fn set_filesystem_settings(&self, fs_cfg: &MacFilesystemSettings) -> Result<(), String> {
        fs::create_dir_all(&self.root)
            .map_err(|e| format!("failed to create {}: {e}", self.root.display()))?;
        let profile = self.read_version_profile();
        let linked = self.read_linked_version_dir();
        let security = self.read_security_settings();
        let display_backend = self.read_display_backend();
        self.write_macrun_toml(&profile, linked.as_deref(), &security, fs_cfg, display_backend)?;
        self.sync_volume_mounts(fs_cfg)
    }

    pub fn read_display_backend(&self) -> DisplayBackendMode {
        let meta = self.root.join("macrun.toml");
        if let Ok(text) = fs::read_to_string(&meta) {
            return DisplayBackendMode::from_toml(&text);
        }
        DisplayBackendMode::Auto
    }

    pub fn set_display_backend(&self, backend: DisplayBackendMode) -> Result<(), String> {
        fs::create_dir_all(&self.root)
            .map_err(|e| format!("failed to create {}: {e}", self.root.display()))?;
        let profile = self.read_version_profile();
        let linked = self.read_linked_version_dir();
        let security = self.read_security_settings();
        let fs_cfg = self.read_filesystem_settings();
        self.write_macrun_toml(&profile, linked.as_deref(), &security, &fs_cfg, backend)
    }

    pub fn sync_volume_mounts(&self, fs_cfg: &MacFilesystemSettings) -> Result<(), String> {
        let volumes_dir = self.macos_root().join("Volumes");
        fs::create_dir_all(&volumes_dir)
            .map_err(|e| format!("failed to create {}: {e}", volumes_dir.display()))?;
        ensure_symlink(Path::new(".."), &volumes_dir.join("Macintosh HD"));

        for m in &fs_cfg.mounts {
            let link_path = volumes_dir.join(&m.name);
            let target = Path::new(&m.host_path);
            let needs_replace = match fs::symlink_metadata(&link_path) {
                Ok(meta) => {
                    if meta.file_type().is_symlink() {
                        fs::read_link(&link_path).ok().as_deref() != Some(target)
                    } else {
                        false
                    }
                }
                Err(_) => true,
            };
            if needs_replace {
                replace_symlink(target, &link_path)?;
            }
        }

        if let Ok(rd) = fs::read_dir(&volumes_dir) {
            for entry in rd.flatten() {
                let p = entry.path();
                let Ok(meta) = fs::symlink_metadata(&p) else {
                    continue;
                };
                if !meta.file_type().is_symlink() {
                    continue;
                }
                let Some(name) = p.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if name.eq_ignore_ascii_case("Macintosh HD") {
                    continue;
                }
                if !fs_cfg
                    .mounts
                    .iter()
                    .any(|m| m.name.eq_ignore_ascii_case(name))
                {
                    let _ = fs::remove_file(&p);
                }
            }
        }

        Ok(())
    }

    fn write_macrun_toml(
        &self,
        profile: &MacOsVersionProfile,
        version_dir: Option<&Path>,
        security: &MacSecuritySettings,
        fs_cfg: &MacFilesystemSettings,
        display_backend: DisplayBackendMode,
    ) -> Result<(), String> {
        let mut toml = profile.to_toml();
        if let Some(vdir) = version_dir {
            toml.push_str(&format!("version_dir = \"{}\"\n", vdir.display()));
        }
        toml.push('\n');
        toml.push_str(&security.to_toml_section());
        toml.push('\n');
        toml.push_str(&fs_cfg.to_toml_section());
        toml.push('\n');
        toml.push_str(&display_backend.to_toml_section());
        fs::write(self.root.join("macrun.toml"), toml)
            .map_err(|e| format!("failed to write macrun.toml: {e}"))
    }

    /// Read the active macOS OS profile configured for this prefix.
    pub fn read_version_profile(&self) -> MacOsVersionProfile {
        let meta = self.root.join("macrun.toml");
        if let Ok(text) = fs::read_to_string(&meta) {
            if let Some(p) = MacOsVersionProfile::from_toml(&text) {
                return p;
            }
        }
        MacOsVersionProfile::default()
    }

    /// Return the linked version environment directory recorded in `macrun.toml` or `runtime` symlink.
    pub fn read_linked_version_dir(&self) -> Option<PathBuf> {
        if let Ok(text) = fs::read_to_string(self.root.join("macrun.toml")) {
            for line in text.lines() {
                if let Some((k, v)) = line.split_once('=') {
                    if k.trim() == "version_dir" {
                        let p = PathBuf::from(v.trim().trim_matches('"'));
                        if p.exists() {
                            return Some(p);
                        }
                    }
                }
            }
        }
        fs::read_link(self.root.join("runtime")).ok()
    }

    fn write_system_reg(&self, profile: &MacOsVersionProfile, overwrite: bool) {
        let system_reg = self.root.join("system.reg");
        if overwrite || !system_reg.exists() {
            let _ = fs::write(
                &system_reg,
                format!(
                    "WINE REGISTRY Version 2\n;; macrun compatibility prefix\n#arch=win64\n\n\
                     [Software\\\\Microsoft\\\\Windows NT\\\\CurrentVersion]\n\
                     \"ProductName\"=\"macOS {} {} (macrun ABI layer)\"\n\
                     \"CurrentBuild\"=\"{}\"\n",
                    profile.product_version(),
                    profile.marketing_name,
                    profile.build_version
                ),
            );
        }
    }

    /// Migrate a legacy `<prefix>/macos/` + Wine `drive_c`/`*.reg` prefix into the clean
    /// native macOS root layout (`Applications`, `Library`, `System`, `Users`, `Volumes`, `private`, `usr`).
    pub fn migrate_to_native(&self) -> Result<(), String> {
        let legacy_macos = self.root.join("macos");
        if legacy_macos.is_dir() {
            let entries = fs::read_dir(&legacy_macos)
                .map_err(|e| format!("read_dir {} failed: {e}", legacy_macos.display()))?;
            for entry in entries.flatten() {
                let src = entry.path();
                let Some(name) = src.file_name() else {
                    continue;
                };
                let dst = self.root.join(name);
                if !dst.exists() && dst.symlink_metadata().is_err() {
                    fs::rename(&src, &dst).map_err(|e| {
                        format!(
                            "failed moving {} -> {}: {e}",
                            src.display(),
                            dst.display()
                        )
                    })?;
                }
            }
            let _ = fs::remove_dir(&legacy_macos);
        }

        let volumes_dir = self.macos_root().join("Volumes");
        let _ = fs::create_dir_all(&volumes_dir);
        let _ = replace_symlink(Path::new(".."), &volumes_dir.join("Macintosh HD"));

        for wine_artifact in [
            "drive_c",
            "dosdevices",
            "system.reg",
            "user.reg",
            "userdef.reg",
            ".update-timestamp",
        ] {
            let p = self.root.join(wine_artifact);
            if p.symlink_metadata().is_ok() {
                remove_any(&p)?;
            }
        }

        Ok(())
    }

    /// Translate a Wine path (`C:\...`, `Z:\...`), virtual macOS path (`/Applications/...`),
    /// app name (`Blackmagic Streaming Setup`), or `#!macrun-shortcut` launcher file
    /// into the underlying host path to a `.app` bundle or Mach-O binary.
    pub fn resolve_launch_target(&self, raw: &str) -> Result<PathBuf, String> {
        let mut path = self.translate_wine_path(raw);

        if raw.starts_with('/') && !path.exists() {
            let candidate = self.macos_root().join(raw.trim_start_matches('/'));
            if candidate.exists() {
                path = candidate;
            }
        }

        if !path.exists()
            && !raw.contains('\\')
            && !raw.starts_with("C:")
            && !raw.starts_with("c:")
            && !raw.starts_with("Z:")
            && !raw.starts_with("z:")
        {
            if let Ok(apps) = self.sync_and_list_apps() {
                if let Some(found) = apps.into_iter().find(|app| {
                    app.name.eq_ignore_ascii_case(raw)
                        || app
                            .bundle_path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .is_some_and(|n| n.eq_ignore_ascii_case(raw))
                }) {
                    path = found.bundle_path;
                }
            }
        }

        // If Bottles/Lutris invoked a `.macrun.exe` shortcut stub, read the real `.app` path inside.
        if path.is_file() {
            if let Ok(content) = fs::read_to_string(&path) {
                if let Some(rest) = content.strip_prefix("#!macrun-shortcut\n") {
                    if let Some(line) = rest.lines().next() {
                        let target_rel = line.trim();
                        if let Some(stripped) = target_rel.strip_prefix('/') {
                            let candidate = self.macos_root().join(stripped);
                            if candidate.exists() {
                                path = candidate;
                            }
                        } else {
                            path = PathBuf::from(target_rel);
                        }
                    }
                }
            }
        }

        Ok(path)
    }

    pub fn translate_wine_path(&self, raw: &str) -> PathBuf {
        let normalized = raw.replace('\\', "/");
        if let Some(rest) = normalized
            .strip_prefix("C:/")
            .or_else(|| normalized.strip_prefix("c:/"))
        {
            return self.drive_c().join(rest);
        }
        if let Some(rest) = normalized
            .strip_prefix("Z:/")
            .or_else(|| normalized.strip_prefix("z:/"))
        {
            return PathBuf::from("/").join(rest);
        }
        PathBuf::from(raw)
    }

    /// Discover all `.app` bundles installed inside `<macos_root>/Applications` and, when
    /// Wine compatibility is enabled, ensure Bottles/Lutris `.macrun.exe` shortcuts exist in
    /// `<prefix>/drive_c/macrun-apps/`.
    pub fn sync_and_list_apps(&self) -> Result<Vec<InstalledApp>, String> {
        let apps_dir = self.applications_dir();
        let mut apps = Vec::new();
        if !apps_dir.is_dir() {
            return Ok(apps);
        }

        let wine_compat = self.has_wine_compat();
        if wine_compat {
            let _ = fs::create_dir_all(self.launchers_dir());
        }
        scan_apps_recursive(&apps_dir, 0, 4, self, wine_compat, &mut apps);
        apps.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(apps)
    }
}

/// Inspect an existing macOS prefix directory and return its structured summary.
pub fn inspect_prefix(root: &Path) -> PrefixSummary {
    let layout = PrefixLayout::new(root.to_path_buf());
    let name = root
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("Mac")
        .to_string();
    let profile = layout.read_version_profile();
    let is_legacy_nested = layout.is_legacy_nested();
    let has_wine_compat = layout.has_wine_compat();
    let apps = layout.sync_and_list_apps().unwrap_or_default();
    let security = layout.read_security_settings();
    let filesystem = layout.read_filesystem_settings();
    let display_backend = layout.read_display_backend();

    let custom_cert_count = fs::read_dir(layout.custom_certs_dir())
        .map(|rd| {
            rd.flatten()
                .map(|e| e.path())
                .filter(|p| {
                    p.is_file()
                        && p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                            matches!(
                                e.to_ascii_lowercase().as_str(),
                                "pem" | "crt" | "cer" | "der"
                            )
                        })
                })
                .count()
        })
        .unwrap_or(0);

    let mut frameworks = Vec::new();
    if let Ok(rd) = fs::read_dir(layout.library_dir().join("Frameworks")) {
        for entry in rd.flatten() {
            let fname = entry.file_name().to_string_lossy().into_owned();
            if fname.ends_with(".framework") {
                frameworks.push(fname);
            }
        }
        frameworks.sort();
    }

    PrefixSummary {
        name,
        root: root.to_path_buf(),
        profile,
        is_legacy_nested,
        has_wine_compat,
        apps,
        security,
        filesystem,
        display_backend,
        custom_cert_count,
        frameworks,
    }
}

/// List all standalone macOS prefixes under `prefixes_root` (default [`default_prefixes_dir`]).
pub fn list_prefixes(prefixes_root: Option<&Path>) -> Result<Vec<PrefixSummary>, String> {
    let base = prefixes_root
        .map(PathBuf::from)
        .unwrap_or_else(default_prefixes_dir);
    if !base.is_dir() {
        return Ok(Vec::new());
    }
    let rd = fs::read_dir(&base)
        .map_err(|e| format!("failed to read {}: {e}", base.display()))?;
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let p = entry.path();
        if !p.is_dir() {
            continue;
        }
        let is_prefix = p.join("macrun.toml").is_file()
            || p.join("Applications").is_dir()
            || p.join("macos").join("Applications").is_dir();
        if is_prefix {
            out.push(inspect_prefix(&p));
        }
    }
    out.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()));
    Ok(out)
}

/// Create a clean, Wine-free native macOS prefix under `prefixes_root/<name>`.
pub fn create_native_prefix(
    name: &str,
    profile: &MacOsVersionProfile,
    prefixes_root: Option<&Path>,
) -> Result<PrefixLayout, String> {
    let clean = name.trim();
    if clean.is_empty()
        || clean == "."
        || clean == ".."
        || clean.contains('/')
        || clean.contains('\\')
        || clean.contains("..")
        || clean.contains('\0')
    {
        return Err(format!("invalid Mac name '{name}'"));
    }
    let base = prefixes_root
        .map(PathBuf::from)
        .unwrap_or_else(default_prefixes_dir);
    fs::create_dir_all(&base)
        .map_err(|e| format!("failed to create {}: {e}", base.display()))?;
    let root = base.join(clean);
    if root.exists() || root.symlink_metadata().is_ok() {
        return Err(format!("Mac environment '{clean}' already exists"));
    }
    let layout = PrefixLayout::new(root);
    layout.init_with_options(None, Some(profile), false)?;
    Ok(layout)
}

/// Safely delete an existing macOS prefix directory.
pub fn delete_prefix(root: &Path) -> Result<(), String> {
    if !root.is_dir() {
        return Err(format!("prefix directory not found: {}", root.display()));
    }
    let looks_like_prefix = root.join("macrun.toml").is_file()
        || root.join("Applications").is_dir()
        || root.join("macos").is_dir();
    if !looks_like_prefix {
        return Err(format!(
            "refusing to delete directory that does not look like a macrun prefix: {}",
            root.display()
        ));
    }
    fs::remove_dir_all(root).map_err(|e| format!("failed removing {}: {e}", root.display()))
}

fn scan_apps_recursive(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    prefix: &PrefixLayout,
    wine_compat: bool,
    out: &mut Vec<InstalledApp>,
) {
    if depth > max_depth {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() {
            continue;
        }
        let is_app = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("app"));
        if is_app {
            if let Ok(Some(info)) = resolve_app_bundle(&path) {
                let display_name = info
                    .bundle_name
                    .clone()
                    .or_else(|| {
                        path.file_stem()
                            .and_then(|s| s.to_str())
                            .map(|s| s.to_string())
                    })
                    .unwrap_or_else(|| "MacApp".to_string());

                let shortcut_exe = if wine_compat {
                    let rel_macos = path
                        .strip_prefix(prefix.macos_root())
                        .map(|p| format!("/{}", p.to_string_lossy()))
                        .unwrap_or_else(|_| path.to_string_lossy().into_owned());
                    let safe_name = display_name.replace('/', "_");
                    let exe = prefix.launchers_dir().join(format!("{safe_name}.macrun.exe"));
                    let _ = fs::write(&exe, format!("#!macrun-shortcut\n{rel_macos}\n"));
                    let start_menu_dir = prefix
                        .drive_c()
                        .join("users")
                        .join("user")
                        .join("Start Menu")
                        .join("Programs")
                        .join("macrun");
                    let _ = fs::create_dir_all(&start_menu_dir);
                    let lnk_path = start_menu_dir.join(format!("{safe_name}.lnk"));
                    let win_target = format!("C:\\macrun-apps\\{safe_name}.macrun.exe");
                    let _ = write_windows_lnk(&lnk_path, &win_target);
                    Some(exe)
                } else {
                    None
                };

                out.push(InstalledApp {
                    name: display_name,
                    bundle_id: info.bundle_identifier,
                    bundle_path: path,
                    executable_path: info.executable_path,
                    shortcut_exe,
                });
            }
            // Don't recurse inside an .app bundle unless needed
            continue;
        }
        scan_apps_recursive(&path, depth + 1, max_depth, prefix, wine_compat, out);
    }
}

fn write_windows_lnk(lnk_path: &Path, win_target_path: &str) -> std::io::Result<()> {
    let path_bytes = win_target_path.as_bytes();
    let local_base_offset: u32 = 0x2d; // 28-byte LinkInfo header + 17-byte VolumeID
    let common_suffix_offset: u32 = local_base_offset + path_bytes.len() as u32 + 1;
    let link_info_size: u32 = common_suffix_offset + 1; // +1 for CommonPathSuffix NUL

    let mut out = Vec::with_capacity(0x50 + link_info_size as usize + 4);

    // 1. ShellLinkHeader (76 bytes = 0x4c)
    out.extend_from_slice(&0x0000_004cu32.to_le_bytes()); // HeaderSize
    out.extend_from_slice(&[
        0x01, 0x14, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, // LinkCLSID
        0xc0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46,
    ]);
    out.extend_from_slice(&0x0000_0003u32.to_le_bytes()); // HasLinkTargetIDList | HasLinkInfo
    out.extend_from_slice(&[0u8; 36]); // FileAttributes .. HotKey offset
    out.resize(0x3c, 0);
    out.extend_from_slice(&1u32.to_le_bytes()); // ShowCommand = SW_SHOWNORMAL
    out.resize(0x4c, 0);

    // 2. Minimal LinkTargetIDList (IDListSize = 2, TerminalID = 0)
    out.extend_from_slice(&2u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());

    // 3. LinkInfo (starts at offset 0x50)
    out.extend_from_slice(&link_info_size.to_le_bytes());
    out.extend_from_slice(&0x0000_001cu32.to_le_bytes()); // LinkInfoHeaderSize
    out.extend_from_slice(&0x0000_0001u32.to_le_bytes()); // VolumeIDAndLocalBasePath
    out.extend_from_slice(&0x0000_001cu32.to_le_bytes()); // VolumeIDOffset
    out.extend_from_slice(&local_base_offset.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // CommonNetworkRelativeLinkOffset
    out.extend_from_slice(&common_suffix_offset.to_le_bytes());

    // VolumeID (17 bytes)
    out.extend_from_slice(&17u32.to_le_bytes()); // VolumeIDSize
    out.extend_from_slice(&3u32.to_le_bytes()); // DRIVE_FIXED
    out.extend_from_slice(&0u32.to_le_bytes()); // DriveSerialNumber
    out.extend_from_slice(&16u32.to_le_bytes()); // VolumeLabelOffset
    out.push(0); // empty NUL-terminated label

    // LocalBasePath + CommonPathSuffix
    out.extend_from_slice(path_bytes);
    out.push(0);
    out.push(0);

    // ExtraData TerminalBlock
    out.extend_from_slice(&0u32.to_le_bytes());

    fs::write(lnk_path, out)
}

fn ensure_symlink(target: &Path, link_path: &Path) {
    if link_path.symlink_metadata().is_err() {
        let _ = symlink(target, link_path);
    }
}

fn remove_any(path: &Path) -> Result<(), String> {
    let meta = fs::symlink_metadata(path)
        .map_err(|e| format!("stat failed on {}: {e}", path.display()))?;
    if meta.file_type().is_dir() && !meta.file_type().is_symlink() {
        fs::remove_dir_all(path)
            .map_err(|e| format!("remove_dir_all {} failed: {e}", path.display()))
    } else {
        fs::remove_file(path)
            .map_err(|e| format!("remove_file {} failed: {e}", path.display()))
    }
}

fn replace_symlink(target: &Path, link_path: &Path) -> Result<(), String> {
    if link_path.symlink_metadata().is_ok() {
        remove_any(link_path)?;
    }
    symlink(target, link_path).map_err(|e| {
        format!(
            "symlink {} -> {} failed: {e}",
            link_path.display(),
            target.display()
        )
    })
}

fn sfnt_checksum(data: &[u8]) -> u32 {
    let mut sum = 0u32;
    let mut chunks = data.chunks_exact(4);
    for c in &mut chunks {
        sum = sum.wrapping_add(u32::from_be_bytes([c[0], c[1], c[2], c[3]]));
    }
    let rem = chunks.remainder();
    if !rem.is_empty() {
        let mut last = [0u8; 4];
        last[..rem.len()].copy_from_slice(rem);
        sum = sum.wrapping_add(u32::from_be_bytes(last));
    }
    sum
}

/// Rewrite a TrueType/OpenType SFNT font's `name` table so its family/subfamily match
/// `(family, subfamily)` across both Mac Roman and Windows Unicode BMP entries, updating
/// table directory offsets and `head.checkSumAdjustment`.
pub fn rewrite_ttf_family_name(src: &[u8], family: &str, subfamily: &str) -> Option<Vec<u8>> {
    if src.len() < 12 {
        return None;
    }
    let sfnt_ver = u32::from_be_bytes(src[0..4].try_into().ok()?);
    if sfnt_ver != 0x0001_0000 && &src[0..4] != b"OTTO" {
        return None;
    }
    let num_tables = u16::from_be_bytes(src[4..6].try_into().ok()?) as usize;
    if num_tables == 0 || src.len() < 12 + num_tables * 16 {
        return None;
    }

    let ps_name = family.replace(' ', "");
    let entries: [(u16, &str); 7] = [
        (1, family),
        (2, subfamily),
        (3, family),
        (4, family),
        (6, ps_name.as_str()),
        (16, family),
        (17, subfamily),
    ];

    let mut name_records: Vec<(u16, u16, u16, u16, Vec<u8>)> = Vec::with_capacity(entries.len() * 2);
    for &(name_id, val) in &entries {
        let mac_bytes: Vec<u8> = val
            .bytes()
            .map(|b| if b.is_ascii() { b } else { b'?' })
            .collect();
        name_records.push((1, 0, 0, name_id, mac_bytes));

        let mut win_bytes = Vec::with_capacity(val.len() * 2);
        for u in val.encode_utf16() {
            win_bytes.extend_from_slice(&u.to_be_bytes());
        }
        name_records.push((3, 1, 0x0409, name_id, win_bytes));
    }
    name_records.sort_by_key(|&(plat, enc, lang, nid, _)| (plat, enc, lang, nid));

    let count = name_records.len();
    let storage_offset = 6 + count * 12;
    let mut name_table = Vec::with_capacity(storage_offset + 256);
    name_table.extend_from_slice(&0u16.to_be_bytes()); // format 0
    name_table.extend_from_slice(&(count as u16).to_be_bytes());
    name_table.extend_from_slice(&(storage_offset as u16).to_be_bytes());

    let mut str_storage = Vec::new();
    for (plat, enc, lang, nid, bytes) in name_records {
        let off = str_storage.len();
        let len = bytes.len();
        str_storage.extend_from_slice(&bytes);
        name_table.extend_from_slice(&plat.to_be_bytes());
        name_table.extend_from_slice(&enc.to_be_bytes());
        name_table.extend_from_slice(&lang.to_be_bytes());
        name_table.extend_from_slice(&nid.to_be_bytes());
        name_table.extend_from_slice(&(len as u16).to_be_bytes());
        name_table.extend_from_slice(&(off as u16).to_be_bytes());
    }
    name_table.extend_from_slice(&str_storage);

    let mut tables: Vec<([u8; 4], Vec<u8>)> = Vec::with_capacity(num_tables);
    let mut saw_name = false;
    for i in 0..num_tables {
        let base = 12 + i * 16;
        let tag: [u8; 4] = src[base..base + 4].try_into().ok()?;
        let off = u32::from_be_bytes(src[base + 8..base + 12].try_into().ok()?) as usize;
        let len = u32::from_be_bytes(src[base + 12..base + 16].try_into().ok()?) as usize;
        let end = off.checked_add(len)?;
        if end > src.len() {
            return None;
        }
        if &tag == b"name" {
            saw_name = true;
            tables.push((tag, name_table.clone()));
        } else {
            let mut body = src[off..end].to_vec();
            if &tag == b"head" && body.len() >= 12 {
                body[8..12].copy_from_slice(&0u32.to_be_bytes());
            }
            tables.push((tag, body));
        }
    }
    if !saw_name {
        tables.push((*b"name", name_table));
    }
    tables.sort_by_key(|(tag, _)| *tag);

    let out_num = tables.len();
    let max_pow2 = 1usize << (usize::BITS - 1 - out_num.leading_zeros());
    let entry_selector = max_pow2.trailing_zeros() as u16;
    let search_range = (max_pow2 * 16) as u16;
    let range_shift = (out_num * 16 - max_pow2 * 16) as u16;

    let mut out = Vec::with_capacity(src.len() + 512);
    out.extend_from_slice(&src[0..4]);
    out.extend_from_slice(&(out_num as u16).to_be_bytes());
    out.extend_from_slice(&search_range.to_be_bytes());
    out.extend_from_slice(&entry_selector.to_be_bytes());
    out.extend_from_slice(&range_shift.to_be_bytes());

    let dir_start = out.len();
    out.resize(dir_start + out_num * 16, 0);

    let mut head_file_off: Option<usize> = None;
    for (i, (tag, body)) in tables.iter().enumerate() {
        let offset = out.len();
        let len = body.len();
        if tag == b"head" && len >= 12 {
            head_file_off = Some(offset);
        }
        let checksum = sfnt_checksum(body);
        out.extend_from_slice(body);
        let pad = (4 - (len % 4)) % 4;
        out.resize(out.len() + pad, 0);

        let rec = dir_start + i * 16;
        out[rec..rec + 4].copy_from_slice(tag);
        out[rec + 4..rec + 8].copy_from_slice(&checksum.to_be_bytes());
        out[rec + 8..rec + 12].copy_from_slice(&(offset as u32).to_be_bytes());
        out[rec + 12..rec + 16].copy_from_slice(&(len as u32).to_be_bytes());
    }

    if let Some(hoff) = head_file_off {
        let whole_sum = sfnt_checksum(&out);
        let adj = 0xB1B0_AFBAu32.wrapping_sub(whole_sum);
        out[hoff + 8..hoff + 12].copy_from_slice(&adj.to_be_bytes());
    }

    Some(out)
}

/// Ensure macOS font directories contain host font visibility and a compatibility `Arial.ttf`
/// (rewritten from a host sans-serif `.ttf`) for apps that scan `/System/Library/Fonts` and
/// `/Library/Fonts` directly (such as Resolume Arena / JUCE).
pub fn ensure_compat_fonts(macos_root: &Path) {
    let sys_fonts = macos_root.join("System").join("Library").join("Fonts");
    let lib_fonts = macos_root.join("Library").join("Fonts");
    let _ = fs::create_dir_all(&sys_fonts);
    let _ = fs::create_dir_all(&lib_fonts);

    let host_fonts_dir = Path::new("/usr/share/fonts");
    let host_link = sys_fonts.join("HostFonts");
    if host_fonts_dir.is_dir() && fs::symlink_metadata(&host_link).is_err() {
        ensure_symlink(host_fonts_dir, &host_link);
    }

    let arial_dst = lib_fonts.join("Arial.ttf");
    if !arial_dst.exists() {
        const CANDIDATES: &[&str] = &[
            "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/TTF/LiberationSans-Regular.ttf",
            "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
        ];
        for cand in CANDIDATES {
            let p = Path::new(cand);
            if p.is_file() {
                if let Ok(bytes) = fs::read(p) {
                    if let Some(rewritten) = rewrite_ttf_family_name(&bytes, "Arial", "Regular") {
                        let _ = fs::write(&arial_dst, rewritten);
                        break;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use darwin_sys::mounts::{MacFilesystemSettings, MountEntry, UserDirsMode};
    use darwin_sys::security::{CodeSigningMode, KeychainMode, TrustCertsMode};

    #[test]
    fn prefix_security_settings_persist_across_version_changes() {
        let root = std::env::temp_dir().join(format!(
            "macrun_prefix_sec_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let prefix = PrefixLayout::new(root.clone());
        prefix.init().unwrap();
        assert!(prefix.custom_certs_dir().is_dir());

        let custom = MacSecuritySettings {
            trust_certs: TrustCertsMode::Prefix,
            ca_bundle: Some("/tmp/test-ca.pem".to_string()),
            code_signing: CodeSigningMode::Strict,
            keychain: KeychainMode::Memory,
        };
        prefix.set_security_settings(&custom).unwrap();
        assert_eq!(prefix.read_security_settings(), custom);

        prefix
            .set_version_profile(&MacOsVersionProfile::sequoia())
            .unwrap();
        assert_eq!(prefix.read_version_profile().major, 15);
        assert_eq!(prefix.read_security_settings(), custom);

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn prefix_mounts_sync_symlinks_and_persist_across_updates() {
        let root = std::env::temp_dir().join(format!(
            "macrun_prefix_mnt_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let prefix = PrefixLayout::new(root.clone());
        prefix.init().unwrap();

        let mut fs_cfg = MacFilesystemSettings {
            user_dirs: UserDirsMode::HostRo,
            host_home: Some("/var/home/okuu".to_string()),
            user_dir_overrides: Vec::new(),
            mounts: Vec::new(),
        };
        fs_cfg
            .upsert_mount(MountEntry {
                name: "Home".to_string(),
                host_path: "/var/home/okuu".to_string(),
                read_only: true,
            })
            .unwrap();
        fs_cfg
            .upsert_mount(MountEntry {
                name: "Host".to_string(),
                host_path: "/".to_string(),
                read_only: true,
            })
            .unwrap();
        prefix.set_filesystem_settings(&fs_cfg).unwrap();

        let vols = prefix.macos_root().join("Volumes");
        assert!(vols.join("Macintosh HD").symlink_metadata().is_ok());
        assert_eq!(
            fs::read_link(vols.join("Home")).unwrap(),
            Path::new("/var/home/okuu")
        );
        assert_eq!(fs::read_link(vols.join("Host")).unwrap(), Path::new("/"));

        // Version and security updates preserve [filesystem] and [[mounts]]
        prefix
            .set_version_profile(&MacOsVersionProfile::sequoia())
            .unwrap();
        prefix
            .set_security_settings(&MacSecuritySettings::default())
            .unwrap();
        assert_eq!(prefix.read_filesystem_settings(), fs_cfg);

        // Removing a mount removes its symlink without touching Macintosh HD
        fs_cfg.remove_mount("Host");
        prefix.set_filesystem_settings(&fs_cfg).unwrap();
        assert!(vols.join("Host").symlink_metadata().is_err());
        assert!(vols.join("Home").symlink_metadata().is_ok());
        assert!(vols.join("Macintosh HD").symlink_metadata().is_ok());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn native_macos_layout_and_migration_from_legacy() {
        let root = std::env::temp_dir().join(format!(
            "macrun_native_layout_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);

        // 1. Default init() uses pure native macOS root directly under prefix.root
        let native_root = root.join("native");
        let native = PrefixLayout::new(native_root.clone());
        native.init().unwrap();
        assert!(!native.is_legacy_nested());
        assert!(!native.has_wine_compat());
        assert_eq!(native.macos_root(), native_root);
        for d in ["Applications", "Library", "System", "Users", "Volumes", "private", "usr"] {
            assert!(native_root.join(d).is_dir(), "missing native dir {d}");
        }
        assert!(!native_root.join("drive_c").exists());
        assert!(!native_root.join("dosdevices").exists());
        assert!(!native_root.join("system.reg").exists());
        assert!(!native_root.join("user.reg").exists());

        // Native `/Applications/MyApp.app` lookup
        let app_dir = native_root.join("Applications").join("MyApp.app").join("Contents");
        fs::create_dir_all(app_dir.join("MacOS")).unwrap();
        fs::write(app_dir.join("MacOS").join("MyApp"), b"bin").unwrap();
        fs::write(
            app_dir.join("Info.plist"),
            "<plist><dict><key>CFBundleExecutable</key><string>MyApp</string></dict></plist>",
        )
        .unwrap();
        let resolved = native.resolve_launch_target("/Applications/MyApp.app").unwrap();
        assert_eq!(resolved, native_root.join("Applications").join("MyApp.app"));
        let by_name = native.resolve_launch_target("MyApp").unwrap();
        assert_eq!(by_name, native_root.join("Applications").join("MyApp.app"));

        // 2. Legacy nested `macos/` + `drive_c/` + `system.reg` migrates cleanly to native
        let leg_root = root.join("legacy");
        let leg_macos = leg_root.join("macos");
        fs::create_dir_all(leg_macos.join("Applications").join("Legacy.app")).unwrap();
        fs::create_dir_all(leg_macos.join("Library")).unwrap();
        fs::create_dir_all(leg_macos.join("Volumes")).unwrap();
        fs::create_dir_all(leg_root.join("drive_c").join("macrun-apps")).unwrap();
        fs::create_dir_all(leg_root.join("dosdevices")).unwrap();
        fs::write(leg_root.join("system.reg"), "reg").unwrap();
        fs::write(leg_root.join("user.reg"), "reg").unwrap();
        fs::write(leg_root.join("userdef.reg"), "reg").unwrap();
        fs::write(leg_root.join(".update-timestamp"), "disable").unwrap();

        let leg = PrefixLayout::new(leg_root.clone());
        assert!(leg.is_legacy_nested());
        assert!(leg.has_wine_compat());
        leg.migrate_to_native().unwrap();
        assert!(!leg.is_legacy_nested());
        assert!(!leg.has_wine_compat());
        assert!(!leg_root.join("macos").exists());
        assert!(!leg_root.join("drive_c").exists());
        assert!(!leg_root.join("system.reg").exists());
        assert!(leg_root.join("Applications").join("Legacy.app").is_dir());

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn windows_lnk_matches_bottles_parser_offsets() {
        let root = std::env::temp_dir().join(format!(
            "macrun_lnk_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let prefix = PrefixLayout::new(root.clone());
        prefix.init_with_options(None, None, true).unwrap();

        let app_dir = root.join("Applications").join("Demo.app").join("Contents");
        fs::create_dir_all(app_dir.join("MacOS")).unwrap();
        fs::write(app_dir.join("MacOS").join("Demo"), b"bin").unwrap();
        fs::write(
            app_dir.join("Info.plist"),
            "<plist><dict><key>CFBundleExecutable</key><string>Demo</string></dict></plist>",
        )
        .unwrap();

        let apps = prefix.sync_and_list_apps().unwrap();
        assert_eq!(apps.len(), 1);
        assert!(root.join("drive_c/macrun-apps/Demo.macrun.exe").is_file());

        let lnk = root.join("drive_c/users/user/Start Menu/Programs/macrun/Demo.lnk");
        assert!(lnk.is_file());
        let bytes = fs::read(&lnk).unwrap();

        let lflags = u32::from_le_bytes(bytes[0x14..0x18].try_into().unwrap());
        assert_eq!(lflags & 0x01, 1);
        let id_size = u16::from_le_bytes(bytes[0x4c..0x4e].try_into().unwrap()) as usize;
        let last_pos = 0x4e + id_size;
        assert_eq!(last_pos, 0x50);
        let info_len = u32::from_le_bytes(bytes[last_pos..last_pos + 4].try_into().unwrap()) as usize;
        let lb_off =
            u32::from_le_bytes(bytes[last_pos + 0x10..last_pos + 0x14].try_into().unwrap())
                as usize;
        let target_start = last_pos + lb_off;
        let size = (info_len + last_pos) - target_start - 2;
        assert_eq!(
            &bytes[target_start..target_start + size],
            b"C:\\macrun-apps\\Demo.macrun.exe"
        );

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn native_prefix_lifecycle_create_list_delete_has_no_wine_files() {
        let base = std::env::temp_dir().join(format!(
            "macrun_lifecycle_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&base);

        let prof = MacOsVersionProfile::sequoia();
        let layout = create_native_prefix("StudioMac", &prof, Some(&base)).unwrap();
        assert!(!layout.has_wine_compat());
        assert!(!layout.is_legacy_nested());
        assert!(layout.root.join("Applications").is_dir());
        assert!(!layout.root.join("drive_c").exists());
        assert!(!layout.root.join("dosdevices").exists());
        assert!(!layout.root.join("system.reg").exists());

        assert!(create_native_prefix("../bad", &prof, Some(&base)).is_err());
        assert!(create_native_prefix("StudioMac", &prof, Some(&base)).is_err());

        let listed = list_prefixes(Some(&base)).unwrap();
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].name, "StudioMac");
        assert_eq!(listed[0].profile.major, 15);
        assert!(!listed[0].has_wine_compat);

        delete_prefix(&layout.root).unwrap();
        assert!(list_prefixes(Some(&base)).unwrap().is_empty());

        let _ = fs::remove_dir_all(&base);
    }

    #[test]
    fn rewrite_ttf_family_name_produces_valid_sfnt_and_checksum() {
        let candidates = [
            "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
            "/usr/share/fonts/TTF/LiberationSans-Regular.ttf",
            "/usr/share/fonts/Adwaita/AdwaitaSans-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        ];
        let src = candidates
            .iter()
            .find_map(|p| fs::read(p).ok())
            .unwrap_or_else(|| {
                // Minimal synthetic SFNT with head + name tables.
                let mut f = vec![0u8; 12 + 32 + 54 + 6];
                f[0..4].copy_from_slice(&0x0001_0000u32.to_be_bytes());
                f[4..6].copy_from_slice(&2u16.to_be_bytes());
                f[6..8].copy_from_slice(&32u16.to_be_bytes());
                f[8..10].copy_from_slice(&1u16.to_be_bytes());
                f[10..12].copy_from_slice(&0u16.to_be_bytes());
                // head record
                f[12..16].copy_from_slice(b"head");
                f[20..24].copy_from_slice(&44u32.to_be_bytes());
                f[24..28].copy_from_slice(&54u32.to_be_bytes());
                // name record
                f[28..32].copy_from_slice(b"name");
                f[36..40].copy_from_slice(&98u32.to_be_bytes());
                f[40..44].copy_from_slice(&6u32.to_be_bytes());
                f
            });

        let out = rewrite_ttf_family_name(&src, "Arial", "Regular").expect("valid SFNT");
        assert_eq!(&out[0..4], &src[0..4]);
        assert_eq!(sfnt_checksum(&out), 0xB1B0_AFBA);

        let num_tables = u16::from_be_bytes(out[4..6].try_into().unwrap()) as usize;
        let mut name_slice = None;
        for i in 0..num_tables {
            let rec = 12 + i * 16;
            if &out[rec..rec + 4] == b"name" {
                let off = u32::from_be_bytes(out[rec + 8..rec + 12].try_into().unwrap()) as usize;
                let len = u32::from_be_bytes(out[rec + 12..rec + 16].try_into().unwrap()) as usize;
                name_slice = Some(&out[off..off + len]);
            }
        }
        let nt = name_slice.expect("name table present");
        let count = u16::from_be_bytes(nt[2..4].try_into().unwrap()) as usize;
        let storage_off = u16::from_be_bytes(nt[4..6].try_into().unwrap()) as usize;
        let mut saw_mac_arial = false;
        let mut saw_win_arial = false;
        let mut saw_mac_reg = false;
        let mut saw_win_reg = false;
        for i in 0..count {
            let r = 6 + i * 12;
            let plat = u16::from_be_bytes(nt[r..r + 2].try_into().unwrap());
            let nid = u16::from_be_bytes(nt[r + 6..r + 8].try_into().unwrap());
            let slen = u16::from_be_bytes(nt[r + 8..r + 10].try_into().unwrap()) as usize;
            let soff = u16::from_be_bytes(nt[r + 10..r + 12].try_into().unwrap()) as usize;
            let raw = &nt[storage_off + soff..storage_off + soff + slen];
            if plat == 1 && nid == 1 && raw == b"Arial" {
                saw_mac_arial = true;
            }
            if plat == 1 && nid == 2 && raw == b"Regular" {
                saw_mac_reg = true;
            }
            if plat == 3 && nid == 1 {
                let u16s: Vec<u16> = raw
                    .chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                if String::from_utf16(&u16s).ok().as_deref() == Some("Arial") {
                    saw_win_arial = true;
                }
            }
            if plat == 3 && nid == 2 {
                let u16s: Vec<u16> = raw
                    .chunks_exact(2)
                    .map(|c| u16::from_be_bytes([c[0], c[1]]))
                    .collect();
                if String::from_utf16(&u16s).ok().as_deref() == Some("Regular") {
                    saw_win_reg = true;
                }
            }
        }
        assert!(saw_mac_arial && saw_win_arial && saw_mac_reg && saw_win_reg);
    }
}
