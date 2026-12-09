//! Independent versioned macOS virtual environments ("OS runtimes") with linked abstract frameworks & dylibs.
//!
//! Each version environment lives at `$MACRUN_VERSIONS_DIR/<id>` (default
//! `~/.local/share/macrun/versions/<id>`) and contains:
//! - `version.toml` — OS identity (`macos_version`, `build_version`, `darwin_release`, `xnu_version`)
//! - `bin/macrun-bin` + `lib64/*.so*` — pinned ABI translator runtime for this version
//! - `rootfs/` — abstract `/System/Library/Frameworks/*.framework`, `/System/Library/CoreServices/SystemVersion.plist`,
//!   and `/usr/lib/*.dylib` tree symlinked into prefixes using this version.

use std::env;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use darwin_sys::os_version::{MacOsVersionProfile, canonical_version_id};

pub const ABSTRACT_FRAMEWORKS: &[&str] = &[
    "AppKit",
    "AudioToolbox",
    "Carbon",
    "CFNetwork",
    "Cocoa",
    "CoreAudio",
    "CoreFoundation",
    "CoreGraphics",
    "CoreServices",
    "CoreText",
    "CoreVideo",
    "Foundation",
    "ImageIO",
    "IOKit",
    "IOSurface",
    "Metal",
    "OpenGL",
    "QuartzCore",
    "Security",
    "SystemConfiguration",
    "UniformTypeIdentifiers",
];

pub const ABSTRACT_USR_LIBS: &[&str] = &[
    "libSystem.B.dylib",
    "libobjc.A.dylib",
    "libc++.1.dylib",
    "libc++abi.dylib",
    "libz.1.dylib",
    "libiconv.2.dylib",
    "libsqlite3.dylib",
    "libxml2.2.dylib",
    "system/libdispatch.dylib",
];

#[derive(Debug, Clone)]
pub struct MacOsVersionEnv {
    pub id: String,
    pub root: PathBuf,
    pub profile: MacOsVersionProfile,
}

/// Default directory holding independent versioned macOS runtime environments.
pub fn default_versions_dir() -> PathBuf {
    if let Ok(p) = env::var("MACRUN_VERSIONS_DIR") {
        if !p.is_empty() {
            return PathBuf::from(p);
        }
    }
    let home = env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    PathBuf::from(home)
        .join(".local")
        .join("share")
        .join("macrun")
        .join("versions")
}

/// Populate `rootfs_dir` with abstract system frameworks, `/usr/lib/*.dylib` markers,
/// and `SystemVersion.plist` for `profile`.
pub fn populate_abstract_rootfs(
    rootfs_dir: &Path,
    profile: &MacOsVersionProfile,
) -> Result<(), String> {
    let coresvc = rootfs_dir
        .join("System")
        .join("Library")
        .join("CoreServices");
    fs::create_dir_all(&coresvc)
        .map_err(|e| format!("failed to create {}: {e}", coresvc.display()))?;
    fs::write(
        coresvc.join("SystemVersion.plist"),
        profile.system_version_plist(),
    )
    .map_err(|e| format!("failed to write SystemVersion.plist: {e}"))?;

    let fw_root = rootfs_dir
        .join("System")
        .join("Library")
        .join("Frameworks");
    fs::create_dir_all(&fw_root)
        .map_err(|e| format!("failed to create {}: {e}", fw_root.display()))?;

    let prod_ver = profile.product_version();
    for fw in ABSTRACT_FRAMEWORKS {
        let fw_dir = fw_root.join(format!("{fw}.framework"));
        let ver_c = fw_dir.join("Versions").join("C");
        let res_dir = ver_c.join("Resources");
        fs::create_dir_all(&res_dir)
            .map_err(|e| format!("failed to create {}: {e}", res_dir.display()))?;

        let stub_desc = format!(
            "# macrun abstract system framework\n\
             framework={fw}\n\
             macos_version={prod_ver}\n\
             build_version={}\n\
             darwin_release={}\n\
             backed_by=macrun-native-thunks\n",
            profile.build_version, profile.darwin_release
        );
        fs::write(ver_c.join(fw), stub_desc)
            .map_err(|e| format!("failed to write abstract framework {fw}: {e}"))?;

        let info_plist = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\">\n\
             <dict>\n\
             \t<key>CFBundleIdentifier</key>\n\
             \t<string>com.apple.{fw}</string>\n\
             \t<key>CFBundleName</key>\n\
             \t<string>{fw}</string>\n\
             \t<key>CFBundleShortVersionString</key>\n\
             \t<string>{prod_ver}</string>\n\
             </dict>\n\
             </plist>\n"
        );
        fs::write(res_dir.join("Info.plist"), info_plist)
            .map_err(|e| format!("failed to write {fw} Info.plist: {e}"))?;

        replace_rel_symlink(Path::new("C"), &fw_dir.join("Versions").join("Current"))?;
        replace_rel_symlink(
            Path::new(&format!("Versions/Current/{fw}")),
            &fw_dir.join(fw),
        )?;
        replace_rel_symlink(
            Path::new("Versions/Current/Resources"),
            &fw_dir.join("Resources"),
        )?;
    }

    let usr_lib = rootfs_dir.join("usr").join("lib");
    let usr_sys = usr_lib.join("system");
    fs::create_dir_all(&usr_sys)
        .map_err(|e| format!("failed to create {}: {e}", usr_sys.display()))?;
    for rel in ABSTRACT_USR_LIBS {
        let p = usr_lib.join(rel);
        let desc = format!(
            "# macrun abstract system dylib\n\
             dylib=/usr/lib/{rel}\n\
             macos_version={prod_ver}\n\
             build_version={}\n\
             darwin_release={}\n\
             backed_by=macrun-native-thunks\n",
            profile.build_version, profile.darwin_release
        );
        fs::write(&p, desc).map_err(|e| format!("failed to write {}: {e}", p.display()))?;
    }

    Ok(())
}

/// Copy host-bridged runtime `.so` libraries (e.g. `libc++.so.1`) alongside `macrun_exe`.
pub(crate) fn copy_runtime_libs(macrun_exe: &Path, lib64_dir: &Path) {
    let mut lib_candidates = Vec::new();
    if let Some(bin_parent) = macrun_exe.parent() {
        lib_candidates.push(bin_parent.join("../lib64"));
        lib_candidates.push(bin_parent.join("../../runtime/lib64"));
    }
    lib_candidates.push(PathBuf::from("runtime/lib64"));
    for src_lib_dir in lib_candidates {
        if src_lib_dir.is_dir() {
            if let Ok(entries) = fs::read_dir(&src_lib_dir) {
                for entry in entries.flatten() {
                    let p = entry.path();
                    let name = entry.file_name();
                    let name_str = name.to_string_lossy();
                    if name_str.contains(".so") && p.is_file() {
                        let _ = fs::copy(&p, lib64_dir.join(&name));
                    }
                }
            }
            break;
        }
    }
}

impl MacOsVersionEnv {
    pub fn runner_name(&self) -> String {
        format!("macrun-{}", self.id)
    }

    pub fn rootfs_dir(&self) -> PathBuf {
        self.root.join("rootfs")
    }

    pub fn runtime_bin(&self) -> PathBuf {
        self.root.join("bin").join("macrun-bin")
    }

    /// Create or update an independent versioned macOS runtime environment.
    pub fn create(
        mut profile: MacOsVersionProfile,
        macrun_exe: &Path,
        versions_root: Option<&Path>,
    ) -> Result<Self, String> {
        let id = canonical_version_id(&profile.id);
        profile.id = id.clone();
        let base = versions_root
            .map(PathBuf::from)
            .unwrap_or_else(default_versions_dir);
        let root = base.join(&id);
        let bin_dir = root.join("bin");
        let lib64_dir = root.join("lib64");
        let rootfs_dir = root.join("rootfs");

        for d in [&bin_dir, &lib64_dir, &rootfs_dir] {
            fs::create_dir_all(d)
                .map_err(|e| format!("failed to create {}: {e}", d.display()))?;
        }

        let dst_bin = bin_dir.join("macrun-bin");
        fs::copy(macrun_exe, &dst_bin).map_err(|e| {
            format!(
                "failed to copy {} -> {}: {e}",
                macrun_exe.display(),
                dst_bin.display()
            )
        })?;
        let mut perms = fs::metadata(&dst_bin)
            .map_err(|e| format!("stat failed on {}: {e}", dst_bin.display()))?
            .permissions();
        perms.set_mode(0o755);
        fs::set_permissions(&dst_bin, perms)
            .map_err(|e| format!("chmod failed on {}: {e}", dst_bin.display()))?;

        copy_runtime_libs(macrun_exe, &lib64_dir);
        populate_abstract_rootfs(&rootfs_dir, &profile)?;

        fs::write(root.join("version.toml"), profile.to_toml())
            .map_err(|e| format!("failed to write version.toml: {e}"))?;

        Ok(Self { id, root, profile })
    }

    pub fn load(version_dir: &Path) -> Result<Self, String> {
        let toml_path = version_dir.join("version.toml");
        let text = fs::read_to_string(&toml_path)
            .map_err(|e| format!("failed to read {}: {e}", toml_path.display()))?;
        let mut profile = MacOsVersionProfile::from_toml(&text)
            .ok_or_else(|| format!("invalid manifest {}", toml_path.display()))?;
        if let Some(dir_name) = version_dir.file_name().and_then(|s| s.to_str()) {
            if dir_name != "macrun" && dir_name != "share" && profile.id.is_empty() {
                profile.id = canonical_version_id(dir_name);
            }
        }
        let id = canonical_version_id(&profile.id);
        let root = fs::canonicalize(version_dir).unwrap_or_else(|_| version_dir.to_path_buf());
        Ok(Self { id, root, profile })
    }

    pub fn list(versions_root: Option<&Path>) -> Result<Vec<Self>, String> {
        let base = versions_root
            .map(PathBuf::from)
            .unwrap_or_else(default_versions_dir);
        if !base.is_dir() {
            return Ok(Vec::new());
        }
        let mut envs = Vec::new();
        for entry in fs::read_dir(&base)
            .map_err(|e| format!("failed to read {}: {e}", base.display()))?
            .flatten()
        {
            let p = entry.path();
            if p.join("version.toml").is_file() {
                if let Ok(env) = Self::load(&p) {
                    envs.push(env);
                }
            }
        }
        envs.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(envs)
    }

    pub fn resolve(id_or_path: &str, versions_root: Option<&Path>) -> Option<Self> {
        let direct = Path::new(id_or_path);
        if direct.join("version.toml").is_file() {
            if let Ok(env) = Self::load(direct) {
                return Some(env);
            }
        }
        let base = versions_root
            .map(PathBuf::from)
            .unwrap_or_else(default_versions_dir);
        let exact = base.join(canonical_version_id(id_or_path));
        if exact.join("version.toml").is_file() {
            if let Ok(env) = Self::load(&exact) {
                return Some(env);
            }
        }
        if let Some(preset) = MacOsVersionProfile::from_preset(id_or_path) {
            let preset_dir = base.join(&preset.id);
            if preset_dir.join("version.toml").is_file() {
                if let Ok(env) = Self::load(&preset_dir) {
                    return Some(env);
                }
            }
        }
        None
    }

    pub fn delete(id: &str, versions_root: Option<&Path>) -> Result<(), String> {
        let base = versions_root
            .map(PathBuf::from)
            .unwrap_or_else(default_versions_dir);
        let target = base.join(canonical_version_id(id));
        if !target.exists() {
            return Err(format!("macOS version environment '{id}' not found"));
        }
        fs::remove_dir_all(&target)
            .map_err(|e| format!("failed to remove {}: {e}", target.display()))
    }
}

fn replace_rel_symlink(target: &Path, link_path: &Path) -> Result<(), String> {
    if link_path.symlink_metadata().is_ok() {
        let meta = fs::symlink_metadata(link_path)
            .map_err(|e| format!("stat failed {}: {e}", link_path.display()))?;
        if meta.file_type().is_dir() && !meta.file_type().is_symlink() {
            fs::remove_dir_all(link_path)
                .map_err(|e| format!("rmdir failed {}: {e}", link_path.display()))?;
        } else {
            fs::remove_file(link_path)
                .map_err(|e| format!("unlink failed {}: {e}", link_path.display()))?;
        }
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

    #[test]
    fn creates_loads_lists_and_deletes_version_env() {
        let tmp = env::temp_dir().join(format!("macrun_ver_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(&tmp).unwrap();

        let fake_exe = tmp.join("fake_macrun");
        fs::write(&fake_exe, b"#!/bin/sh\nexit 0\n").unwrap();

        let v13 = MacOsVersionProfile::from_preset("ventura").unwrap();
        let env13 = MacOsVersionEnv::create(v13, &fake_exe, Some(&tmp)).unwrap();
        assert_eq!(env13.id, "macos-13.6");
        assert!(env13.runtime_bin().is_file());
        assert!(env13
            .rootfs_dir()
            .join("System/Library/CoreServices/SystemVersion.plist")
            .is_file());
        assert!(env13
            .rootfs_dir()
            .join("System/Library/Frameworks/AppKit.framework/AppKit")
            .exists());
        assert!(env13
            .rootfs_dir()
            .join("usr/lib/libSystem.B.dylib")
            .is_file());

        let loaded = MacOsVersionEnv::resolve("ventura", Some(&tmp)).unwrap();
        assert_eq!(loaded.profile.product_version(), "13.6.9");

        let all = MacOsVersionEnv::list(Some(&tmp)).unwrap();
        assert_eq!(all.len(), 1);

        MacOsVersionEnv::delete("macos-13.6", Some(&tmp)).unwrap();
        assert!(MacOsVersionEnv::list(Some(&tmp)).unwrap().is_empty());

        let _ = fs::remove_dir_all(&tmp);
    }
}
