//! Third-party open-source Darwin Mach-O library manager (e.g. Swift runtime from `swift.org`).
//!
//! Downloads official macOS `.pkg` / archive distributions once, selectively extracts only the
//! Darwin Mach-O `.dylib` runtime libraries into a shared cache (`~/.local/share/macrun/libraries/<id>/`),
//! and installs them into any prefix's `/usr/lib/swift/` (or `/usr/local/lib/`) so `darwin-dyld`
//! loads them natively ahead of thunks.

use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::installer::{decode_pbzx_to_writer, is_macho_header};
use crate::prefix::PrefixLayout;

#[derive(Debug, Clone)]
pub struct LibraryEntry {
    pub id: &'static str,
    pub name: &'static str,
    pub version: &'static str,
    pub category: &'static str,
    pub description: &'static str,
    pub homepage: &'static str,
    pub download_url: &'static str,
    pub approx_download_mb: u32,
    pub dest_rel: &'static str,
    pub cpio_patterns: &'static [&'static str],
}

#[derive(Debug, Clone)]
pub struct LibraryStatus {
    pub entry: LibraryEntry,
    pub cached: bool,
    pub installed_in_prefix: bool,
    pub installed_files: usize,
}

const CATALOG: &[LibraryEntry] = &[
    LibraryEntry {
        id: "swift-5.10.1",
        name: "Swift 5.10.1 Runtime (macOS)",
        version: "5.10.1",
        category: "Swift",
        description: "Open-source Swift 5.10 macOS runtime dylibs (libswiftCore, Foundation, Dispatch, os, Concurrency) from swift.org.",
        homepage: "https://www.swift.org/install/macos/",
        download_url: "https://download.swift.org/swift-5.10.1-release/xcode/swift-5.10.1-RELEASE/swift-5.10.1-RELEASE-osx.pkg",
        approx_download_mb: 1053,
        dest_rel: "usr/lib/swift",
        cpio_patterns: &["*usr/lib/swift/macosx/*.dylib"],
    },
    LibraryEntry {
        id: "swift-6.0.3",
        name: "Swift 6.0.3 Runtime (macOS)",
        version: "6.0.3",
        category: "Swift",
        description: "Open-source Swift 6.0 macOS runtime dylibs from swift.org.",
        homepage: "https://www.swift.org/install/macos/",
        download_url: "https://download.swift.org/swift-6.0.3-release/xcode/swift-6.0.3-RELEASE/swift-6.0.3-RELEASE-osx.pkg",
        approx_download_mb: 1358,
        dest_rel: "usr/lib/swift",
        cpio_patterns: &["*usr/lib/swift/macosx/*.dylib"],
    },
    LibraryEntry {
        id: "swift-6.1",
        name: "Swift 6.1 Runtime (macOS)",
        version: "6.1",
        category: "Swift",
        description: "Open-source Swift 6.1 macOS runtime dylibs from swift.org.",
        homepage: "https://www.swift.org/install/macos/",
        download_url: "https://download.swift.org/swift-6.1-release/xcode/swift-6.1-RELEASE/swift-6.1-RELEASE-osx.pkg",
        approx_download_mb: 1462,
        dest_rel: "usr/lib/swift",
        cpio_patterns: &["*usr/lib/swift/macosx/*.dylib"],
    },
    LibraryEntry {
        id: "swift-6.3.1",
        name: "Swift 6.3.1 Runtime (macOS)",
        version: "6.3.1",
        category: "Swift",
        description: "Open-source Swift 6.3.1 macOS runtime dylibs from swift.org (matches macOS 26 / Swift 6.3 ABI).",
        homepage: "https://www.swift.org/install/macos/",
        download_url: "https://download.swift.org/swift-6.3.1-release/xcode/swift-6.3.1-RELEASE/swift-6.3.1-RELEASE-osx.pkg",
        approx_download_mb: 1600,
        dest_rel: "usr/lib/swift",
        cpio_patterns: &["*usr/lib/swift/macosx/*.dylib"],
    },
];

pub fn library_catalog() -> &'static [LibraryEntry] {
    CATALOG
}

pub fn find_library(id: &str) -> Option<&'static LibraryEntry> {
    CATALOG.iter().find(|e| e.id.eq_ignore_ascii_case(id))
}

/// Shared cache directory for extracted third-party Darwin Mach-O libraries:
/// `$MACRUN_LIBRARIES_DIR`, or `$XDG_DATA_HOME/macrun/libraries`, or `~/.local/share/macrun/libraries`.
pub fn default_libraries_dir() -> PathBuf {
    if let Ok(custom) = std::env::var("MACRUN_LIBRARIES_DIR") {
        if !custom.is_empty() {
            return PathBuf::from(custom);
        }
    }
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("macrun").join("libraries");
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string());
    PathBuf::from(home)
        .join(".local")
        .join("share")
        .join("macrun")
        .join("libraries")
}

fn cache_dir_for(id: &str) -> PathBuf {
    default_libraries_dir().join(id)
}

fn prefix_manifest_path(prefix: &PrefixLayout, entry: &LibraryEntry) -> PathBuf {
    prefix
        .macos_root()
        .join(entry.dest_rel)
        .join(format!(".macrun-lib-{}.manifest", entry.id))
}

fn count_cached_dylibs(dir: &Path) -> usize {
    let Ok(rd) = fs::read_dir(dir) else {
        return 0;
    };
    rd.flatten()
        .filter(|e| {
            e.file_name()
                .to_str()
                .is_some_and(|n| n.ends_with(".dylib"))
                && e.path().is_file()
        })
        .count()
}

pub fn list_prefix_libraries(prefix: &PrefixLayout) -> Vec<LibraryStatus> {
    CATALOG
        .iter()
        .map(|entry| {
            let cached = count_cached_dylibs(&cache_dir_for(entry.id)) > 0;
            let manifest = prefix_manifest_path(prefix, entry);
            let installed_files = fs::read_to_string(&manifest)
                .map(|s| s.lines().filter(|l| !l.trim().is_empty()).count())
                .unwrap_or(0);
            LibraryStatus {
                entry: entry.clone(),
                cached,
                installed_in_prefix: installed_files > 0,
                installed_files,
            }
        })
        .collect()
}

/// List all real Mach-O `.dylib` files installed in `<prefix>/usr/lib/swift`, `<prefix>/usr/lib`, and `<prefix>/usr/local/lib`.
pub fn list_installed_macho_dylibs(prefix: &PrefixLayout) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let root = prefix.macos_root();
    for rel in ["usr/lib/swift", "usr/lib", "usr/local/lib"] {
        let dir = root.join(rel);
        if let Ok(rd) = fs::read_dir(&dir) {
            for e in rd.flatten() {
                let p = e.path();
                if p.extension().and_then(|x| x.to_str()) == Some("dylib") && is_macho_header(&p) {
                    out.push(p);
                }
            }
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Return the `.dylib` filenames installed by a catalog runtime package (via its manifest).
pub fn list_catalog_library_files(prefix: &PrefixLayout, id: &str) -> Vec<String> {
    let Some(entry) = find_library(id) else {
        return Vec::new();
    };
    let manifest = prefix_manifest_path(prefix, entry);
    fs::read_to_string(&manifest)
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect()
}

/// Download (or use `local_source`), selectively extract Mach-O `.dylib`s into the shared cache,
/// and install them into `prefix`.
pub fn install_library_into_prefix(
    prefix: &PrefixLayout,
    id: &str,
    local_source: Option<&Path>,
    progress: &mut dyn FnMut(&str),
) -> Result<Vec<PathBuf>, String> {
    let entry = find_library(id).ok_or_else(|| {
        let valid: Vec<&str> = CATALOG.iter().map(|e| e.id).collect();
        format!("unknown library '{id}' (available: {})", valid.join(", "))
    })?;
    prefix.init()?;

    let cache_dir = cache_dir_for(entry.id);
    let need_populate = local_source.is_some() || count_cached_dylibs(&cache_dir) == 0;

    if need_populate {
        let staging = std::env::temp_dir().join(format!(
            "macrun_libmgr_{}_{}",
            entry.id,
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&staging);
        fs::create_dir_all(&staging).map_err(|e| e.to_string())?;

        let populate_res = (|| -> Result<(), String> {
            let pkg_path = if let Some(src) = local_source {
                if !src.exists() {
                    return Err(format!("local source not found: {}", src.display()));
                }
                src.to_path_buf()
            } else {
                let dl = staging.join(format!("{}.pkg", entry.id));
                progress(&format!(
                    "Downloading {} (~{} MB) from {}...",
                    entry.name, entry.approx_download_mb, entry.download_url
                ));
                let st = Command::new("curl")
                    .args(["-fL", "--retry", "2", "-o"])
                    .arg(&dl)
                    .arg(entry.download_url)
                    .status()
                    .map_err(|e| format!("failed to run curl: {e}"))?;
                if !st.success() {
                    return Err(format!("curl failed downloading {}", entry.download_url));
                }
                dl
            };

            let extract_dir = staging.join("extracted");
            fs::create_dir_all(&extract_dir).map_err(|e| e.to_string())?;

            if pkg_path.is_dir() {
                progress(&format!("Scanning {} for Mach-O dylibs...", pkg_path.display()));
                copy_macho_dylibs_flat(&pkg_path, &cache_dir)?;
            } else {
                progress(&format!(
                    "Extracting Darwin Mach-O runtime dylibs from {}...",
                    pkg_path.display()
                ));
                extract_pkg_matching_dylibs(&pkg_path, entry.cpio_patterns, &extract_dir)?;
                let _ = fs::remove_dir_all(&cache_dir);
                copy_macho_dylibs_flat(&extract_dir, &cache_dir)?;
            }
            if count_cached_dylibs(&cache_dir) == 0 {
                return Err(format!(
                    "no Mach-O .dylib files were extracted for {}",
                    entry.id
                ));
            }
            Ok(())
        })();

        let _ = fs::remove_dir_all(&staging);
        populate_res?;
    } else {
        progress(&format!(
            "Using cached {} from {}...",
            entry.name,
            cache_dir.display()
        ));
    }

    // Install from cache into prefix
    let dest_dir = prefix.macos_root().join(entry.dest_rel);
    fs::create_dir_all(&dest_dir).map_err(|e| e.to_string())?;

    let mut installed = Vec::new();
    let mut manifest_lines = Vec::new();
    for e in fs::read_dir(&cache_dir).map_err(|e| e.to_string())?.flatten() {
        let src = e.path();
        let fname = e.file_name();
        let fname_str = fname.to_string_lossy().into_owned();
        if !fname_str.ends_with(".dylib") {
            continue;
        }
        let dst = dest_dir.join(&fname);
        let meta = fs::symlink_metadata(&src).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            if let Ok(target) = fs::read_link(&src) {
                let _ = fs::remove_file(&dst);
                std::os::unix::fs::symlink(&target, &dst).map_err(|e| e.to_string())?;
                manifest_lines.push(fname_str);
                installed.push(dst);
            }
        } else if is_macho_header(&src) {
            let _ = fs::remove_file(&dst);
            // Symlink into cache to save disk space across prefixes; fall back to copy if symlink fails
            if std::os::unix::fs::symlink(&src, &dst).is_err() {
                fs::copy(&src, &dst).map_err(|e| e.to_string())?;
            }
            manifest_lines.push(fname_str);
            installed.push(dst);
        }
    }

    manifest_lines.sort();
    fs::write(
        prefix_manifest_path(prefix, entry),
        manifest_lines.join("\n") + "\n",
    )
    .map_err(|e| e.to_string())?;

    progress(&format!(
        "Installed {} ({} dylibs) into {}",
        entry.name,
        installed.len(),
        dest_dir.display()
    ));
    Ok(installed)
}

/// Remove a library's installed files from `prefix` (leaves the shared cache intact).
pub fn remove_library_from_prefix(prefix: &PrefixLayout, id: &str) -> Result<usize, String> {
    let entry = find_library(id).ok_or_else(|| format!("unknown library '{id}'"))?;
    let manifest = prefix_manifest_path(prefix, entry);
    let dest_dir = prefix.macos_root().join(entry.dest_rel);
    let mut removed = 0usize;
    if let Ok(text) = fs::read_to_string(&manifest) {
        for line in text.lines() {
            let name = line.trim();
            if name.is_empty() {
                continue;
            }
            let p = dest_dir.join(name);
            if fs::symlink_metadata(&p).is_ok() && fs::remove_file(&p).is_ok() {
                removed += 1;
            }
        }
        let _ = fs::remove_file(&manifest);
    }
    Ok(removed)
}

fn extract_pkg_matching_dylibs(
    pkg_path: &Path,
    cpio_patterns: &[&str],
    out_dir: &Path,
) -> Result<(), String> {
    let list_out = Command::new("7z")
        .args(["l", "-slt"])
        .arg(pkg_path)
        .output()
        .map_err(|e| format!("failed to run 7z: {e}"))?;
    if !list_out.status.success() {
        return Err(format!("7z failed listing {}", pkg_path.display()));
    }
    let listing = String::from_utf8_lossy(&list_out.stdout);
    let mut payloads = Vec::new();
    for line in listing.lines() {
        if let Some(p) = line.strip_prefix("Path = ") {
            let trimmed = p.trim();
            if trimmed == "Payload" || trimmed.ends_with("/Payload") {
                payloads.push(trimmed.to_string());
            }
        }
    }
    if payloads.is_empty() {
        return Err(format!("no Payload entries found in {}", pkg_path.display()));
    }

    for payload_entry in payloads {
        let mut p7z = Command::new("7z")
            .args(["x", "-so"])
            .arg(pkg_path)
            .arg(&payload_entry)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("failed to spawn 7z: {e}"))?;
        let mut stdout = p7z.stdout.take().unwrap();
        let mut magic = [0u8; 4];
        if stdout.read_exact(&mut magic).is_err() {
            let _ = p7z.wait();
            continue;
        }
        let mut cpio_cmd = Command::new("cpio");
        cpio_cmd
            .args(["-idm", "--quiet", "--no-absolute-filenames"])
            .args(cpio_patterns)
            .current_dir(out_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let mut cpio = cpio_cmd
            .spawn()
            .map_err(|e| format!("failed to spawn cpio: {e}"))?;
        let mut cpio_in = cpio.stdin.take().unwrap();

        let pipe_res = if &magic == b"pbzx" {
            decode_pbzx_to_writer(&mut stdout, &mut cpio_in)
        } else if magic[0] == 0x1f && magic[1] == 0x8b {
            let mut gz = Command::new("gzip")
                .args(["-dc"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .map_err(|e| format!("failed to spawn gzip: {e}"))?;
            let mut gz_in = gz.stdin.take().unwrap();
            let mut gz_out = gz.stdout.take().unwrap();
            let t = std::thread::spawn(move || -> io::Result<()> {
                use std::io::Write;
                gz_in.write_all(&magic)?;
                io::copy(&mut stdout, &mut gz_in)?;
                Ok(())
            });
            let r = io::copy(&mut gz_out, &mut cpio_in).map(|_| ());
            let _ = t.join();
            let _ = gz.wait();
            r
        } else {
            use std::io::Write;
            cpio_in
                .write_all(&magic)
                .and_then(|_| io::copy(&mut stdout, &mut cpio_in).map(|_| ()))
        };
        drop(cpio_in);
        let _ = cpio.wait();
        let _ = p7z.wait();
        if let Err(e) = pipe_res {
            if e.kind() != io::ErrorKind::BrokenPipe {
                return Err(format!("error extracting {payload_entry}: {e}"));
            }
        }
    }
    Ok(())
}

fn is_x86_64_macho(path: &Path) -> bool {
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut hdr = [0u8; 256];
    let Ok(n) = f.read(&mut hdr) else {
        return false;
    };
    if n < 12 {
        return false;
    }
    let magic = [hdr[0], hdr[1], hdr[2], hdr[3]];
    match magic {
        // Thin 64-bit Mach-O LE: cputype at offset 4 (x86_64 = 0x01000007)
        [0xcf, 0xfa, 0xed, 0xfe] => u32::from_le_bytes(hdr[4..8].try_into().unwrap()) == 0x0100_0007,
        // Fat 32-bit BE: nfat_arch at offset 4, then 20-byte fat_arch entries (cputype at +0)
        [0xca, 0xfe, 0xba, 0xbe] => {
            let count = u32::from_be_bytes(hdr[4..8].try_into().unwrap()) as usize;
            for i in 0..count.min((n - 8) / 20) {
                let off = 8 + i * 20;
                if u32::from_be_bytes(hdr[off..off + 4].try_into().unwrap()) == 0x0100_0007 {
                    return true;
                }
            }
            false
        }
        // Fat 64-bit BE: nfat_arch at offset 4, then 32-byte fat_arch_64 entries (cputype at +0)
        [0xca, 0xfe, 0xba, 0xbf] => {
            let count = u32::from_be_bytes(hdr[4..8].try_into().unwrap()) as usize;
            for i in 0..count.min((n - 8) / 32) {
                let off = 8 + i * 32;
                if u32::from_be_bytes(hdr[off..off + 4].try_into().unwrap()) == 0x0100_0007 {
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

fn is_non_macos_platform_path(path: &Path) -> bool {
    let s = path.to_string_lossy().to_ascii_lowercase();
    for bad in [
        "/iphoneos/",
        "/iphonesimulator/",
        "/watchos/",
        "/watchsimulator/",
        "/appletvos/",
        "/appletvsimulator/",
        "/xros/",
        "/xrsimulator/",
        "/embedded/",
    ] {
        if s.contains(bad) {
            return true;
        }
    }
    false
}

fn copy_macho_dylibs_flat(src_dir: &Path, dst_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dst_dir).map_err(|e| e.to_string())?;
    fn walk(d: &Path, dst_dir: &Path) -> Result<(), String> {
        let Ok(rd) = fs::read_dir(d) else {
            return Ok(());
        };
        for e in rd.flatten() {
            let p = e.path();
            if is_non_macos_platform_path(&p) {
                continue;
            }
            let fname = e.file_name();
            let fname_str = fname.to_string_lossy();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.is_dir() {
                walk(&p, dst_dir)?;
            } else if fname_str.ends_with(".dylib") {
                let dst = dst_dir.join(&fname);
                if meta.file_type().is_symlink() {
                    if let Ok(target) = fs::read_link(&p) {
                        let _ = fs::remove_file(&dst);
                        let _ = std::os::unix::fs::symlink(&target, &dst);
                    }
                } else if is_x86_64_macho(&p) {
                    fs::copy(&p, &dst).map_err(|e| format!("failed to copy {}: {e}", p.display()))?;
                }
            }
        }
        Ok(())
    }
    walk(src_dir, dst_dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_contains_swift_and_install_remove_roundtrip() {
        assert!(find_library("swift-5.10.1").is_some());
        assert!(find_library("swift-6.0.3").is_some());
        assert!(find_library("swift-6.1").is_some());

        let root = std::env::temp_dir().join(format!(
            "macrun_libmgr_test_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let cache = root.join("cache");
        let prefix = PrefixLayout::new(root.join("prefix"));
        let fake_src = root.join("fake_swift_dir");
        fs::create_dir_all(&fake_src).unwrap();
        fs::write(fake_src.join("libswiftCore.dylib"), b"\xcf\xfa\xed\xfe\x07\x00\x00\x01\x03\x00\x00\x00").unwrap();
        fs::write(fake_src.join("libswiftFoundation.dylib"), b"\xcf\xfa\xed\xfe\x07\x00\x00\x01\x03\x00\x00\x00").unwrap();

        // Point cache to temp dir for isolated testing
        unsafe { std::env::set_var("MACRUN_LIBRARIES_DIR", &cache) };
        let mut logs = Vec::new();
        let installed = install_library_into_prefix(
            &prefix,
            "swift-5.10.1",
            Some(&fake_src),
            &mut |m| logs.push(m.to_string()),
        )
        .unwrap();
        assert_eq!(installed.len(), 2);

        let statuses = list_prefix_libraries(&prefix);
        let s510 = statuses.iter().find(|s| s.entry.id == "swift-5.10.1").unwrap();
        assert!(s510.cached);
        assert!(s510.installed_in_prefix);
        assert_eq!(s510.installed_files, 2);

        let removed = remove_library_from_prefix(&prefix, "swift-5.10.1").unwrap();
        assert_eq!(removed, 2);
        let statuses2 = list_prefix_libraries(&prefix);
        let s510_after = statuses2.iter().find(|s| s.entry.id == "swift-5.10.1").unwrap();
        assert!(s510_after.cached);
        assert!(!s510_after.installed_in_prefix);

        let _ = fs::remove_dir_all(&root);
    }
}
