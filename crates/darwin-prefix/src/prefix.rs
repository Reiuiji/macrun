//! macOS Prefix ("Bottle") layout compatible with both native `macrun` and Wine/Bottles/Lutris prefixes.

use std::env;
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
    pub shortcut_exe: PathBuf,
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
        Self::new(
            PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("macrun")
                .join("prefixes")
                .join("default"),
        )
    }

    pub fn macos_root(&self) -> PathBuf {
        self.root.join("macos")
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

    /// Initialize both the macOS virtual rootfs AND minimal Wine-compatible prefix markers
    /// so Bottles and Lutris accept this directory as a healthy 64-bit bottle/prefix.
    pub fn init(&self) -> Result<(), String> {
        self.init_with_version(None, None).map(|_| ())
    }

    /// Initialize this prefix, optionally linking against an independent macOS version environment
    /// (`version_dir` or `$MACRUN_VERSION_DIR`) or applying a specific OS `profile_override`.
    pub fn init_with_version(
        &self,
        version_dir: Option<&Path>,
        profile_override: Option<&MacOsVersionProfile>,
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
            self.drive_c().join("windows").join("system32"),
            self.drive_c().join("windows").join("syswow64"),
            self.drive_c().join("users").join("user"),
            self.launchers_dir(),
            self.root.join("dosdevices"),
        ];

        for d in &dirs {
            fs::create_dir_all(d)
                .map_err(|e| format!("failed to create {}: {e}", d.display()))?;
        }

        // Symlinks bridging Wine drive_c <-> macOS rootfs
        ensure_symlink(
            Path::new(".."),
            &macos.join("Volumes").join("Macintosh HD"),
        );
        ensure_symlink(
            Path::new("../macos/Applications"),
            &self.drive_c().join("Applications"),
        );
        ensure_symlink(
            Path::new("../macos/Applications"),
            &self.drive_c().join("Program Files"),
        );
        ensure_symlink(
            Path::new("../macos/Library"),
            &self.drive_c().join("Library"),
        );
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
        self.write_system_reg(&profile, profile_override.is_some());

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
            let _ = self.write_macrun_toml(&profile, None, &security, &fs_cfg);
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
        self.write_macrun_toml(&env_ver.profile, Some(&env_ver.root), &security, &fs_cfg)?;
        self.write_system_reg(&env_ver.profile, true);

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
        self.write_macrun_toml(profile, None, &security, &fs_cfg)?;
        self.write_system_reg(profile, true);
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
        self.write_macrun_toml(&profile, linked.as_deref(), settings, &fs_cfg)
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
        self.write_macrun_toml(&profile, linked.as_deref(), &security, fs_cfg)?;
        self.sync_volume_mounts(fs_cfg)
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
    ) -> Result<(), String> {
        let mut toml = profile.to_toml();
        if let Some(vdir) = version_dir {
            toml.push_str(&format!("version_dir = \"{}\"\n", vdir.display()));
        }
        toml.push('\n');
        toml.push_str(&security.to_toml_section());
        toml.push('\n');
        toml.push_str(&fs_cfg.to_toml_section());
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

    /// Translate a Wine path (`C:\...`, `Z:\...`) or `#!macrun-shortcut` launcher file
    /// into the underlying host path to a `.app` bundle or Mach-O binary.
    pub fn resolve_launch_target(&self, raw: &str) -> Result<PathBuf, String> {
        let mut path = self.translate_wine_path(raw);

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

    /// Discover all `.app` bundles installed inside `<prefix>/macos/Applications` and ensure
    /// Bottles/Lutris `.macrun.exe` launcher shortcuts exist in `<prefix>/drive_c/macrun-apps/`.
    pub fn sync_and_list_apps(&self) -> Result<Vec<InstalledApp>, String> {
        let apps_dir = self.applications_dir();
        let mut apps = Vec::new();
        if !apps_dir.is_dir() {
            return Ok(apps);
        }

        let _ = fs::create_dir_all(self.launchers_dir());
        scan_apps_recursive(&apps_dir, 0, 4, self, &mut apps);
        apps.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(apps)
    }
}

fn scan_apps_recursive(
    dir: &Path,
    depth: usize,
    max_depth: usize,
    prefix: &PrefixLayout,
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

                // Create a `.exe`-named shortcut inside drive_c/macrun-apps so Bottles & Lutris
                // file pickers and program scanners detect this macOS app automatically.
                let rel_macos = path
                    .strip_prefix(prefix.macos_root())
                    .map(|p| format!("/{}", p.to_string_lossy()))
                    .unwrap_or_else(|_| path.to_string_lossy().into_owned());
                let safe_name = display_name.replace('/', "_");
                let shortcut_exe = prefix.launchers_dir().join(format!("{safe_name}.macrun.exe"));
                let _ = fs::write(
                    &shortcut_exe,
                    format!("#!macrun-shortcut\n{rel_macos}\n"),
                );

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
        scan_apps_recursive(&path, depth + 1, max_depth, prefix, out);
    }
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
}
