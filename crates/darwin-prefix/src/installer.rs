//! Automatic macOS app installer supporting `.zip`, `.dmg`, `.pkg` (XAR + cpio/gzip/pbzx), and `.app`.

use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use crate::prefix::{InstalledApp, PrefixLayout};

#[derive(Debug, Clone, Default)]
pub struct InstallOptions {
    /// Skip optional giant firmware/asset sub-packages when installing (useful for fast testing).
    pub skip_patterns: Vec<String>,
    /// Verbose progress logging.
    pub verbose: bool,
}

#[derive(Debug, Clone)]
pub struct InstallReport {
    pub prefix_root: PathBuf,
    pub installed_packages: Vec<String>,
    pub installed_apps: Vec<InstalledApp>,
}

/// Install a macOS `.zip`, `.dmg`, `.pkg`, or `.app` into `prefix`.
pub fn install_package(
    prefix: &PrefixLayout,
    source: &Path,
    opts: &InstallOptions,
) -> Result<InstallReport, String> {
    prefix.init()?;

    if !source.exists() {
        return Err(format!("installer source not found: {}", source.display()));
    }

    let mut installed_packages = Vec::new();
    let staging = std::env::temp_dir().join(format!(
        "macrun_install_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis())
            .unwrap_or(0)
    ));
    fs::create_dir_all(&staging)
        .map_err(|e| format!("failed to create staging dir {}: {e}", staging.display()))?;

    let result = dispatch_install(prefix, source, &staging, opts, &mut installed_packages);
    let _ = fs::remove_dir_all(&staging);
    result?;

    let installed_apps = prefix.sync_and_list_apps()?;
    Ok(InstallReport {
        prefix_root: prefix.root.clone(),
        installed_packages,
        installed_apps,
    })
}

fn dispatch_install(
    prefix: &PrefixLayout,
    source: &Path,
    staging: &Path,
    opts: &InstallOptions,
    installed_packages: &mut Vec<String>,
) -> Result<(), String> {
    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    match ext.as_str() {
        "app" if source.is_dir() => install_app_bundle(prefix, source, opts, installed_packages),
        "zip" => install_zip(prefix, source, staging, opts, installed_packages),
        "dmg" => install_dmg(prefix, source, staging, opts, installed_packages),
        "pkg" => install_pkg(prefix, source, staging, opts, installed_packages),
        _ => Err(format!(
            "unsupported installer format '{}' (expected .zip, .dmg, .pkg, or .app)",
            source.display()
        )),
    }
}

fn install_app_bundle(
    prefix: &PrefixLayout,
    app_src: &Path,
    opts: &InstallOptions,
    installed_packages: &mut Vec<String>,
) -> Result<(), String> {
    let name = app_src
        .file_name()
        .ok_or_else(|| format!("invalid .app path: {}", app_src.display()))?;
    let dst = prefix.applications_dir().join(name);
    if opts.verbose {
        eprintln!(
            "[macrun-install] copying {} -> {}",
            app_src.display(),
            dst.display()
        );
    }
    copy_dir_recursive(app_src, &dst)?;
    installed_packages.push(name.to_string_lossy().into_owned());
    Ok(())
}

fn install_zip(
    prefix: &PrefixLayout,
    zip_path: &Path,
    staging: &Path,
    opts: &InstallOptions,
    installed_packages: &mut Vec<String>,
) -> Result<(), String> {
    let zip_out = staging.join("zip_out");
    fs::create_dir_all(&zip_out).map_err(|e| e.to_string())?;
    eprintln!("[macrun-install] extracting zip {}...", zip_path.display());

    let status = Command::new("unzip")
        .args(["-o", "-q"])
        .arg(zip_path)
        .arg("-d")
        .arg(&zip_out)
        .status()
        .map_err(|e| format!("failed to run unzip: {e}"))?;
    if !status.success() {
        return Err(format!("unzip failed on {}", zip_path.display()));
    }

    let mut found_any = false;
    for entry in find_installable_items(&zip_out, 3) {
        found_any = true;
        dispatch_install(prefix, &entry, staging, opts, installed_packages)?;
    }
    if !found_any {
        return Err(format!(
            "no .dmg, .pkg, or .app found inside {}",
            zip_path.display()
        ));
    }
    Ok(())
}

fn install_dmg(
    prefix: &PrefixLayout,
    dmg_path: &Path,
    staging: &Path,
    opts: &InstallOptions,
    installed_packages: &mut Vec<String>,
) -> Result<(), String> {
    let dmg_out = staging.join("dmg_out");
    fs::create_dir_all(&dmg_out).map_err(|e| e.to_string())?;
    eprintln!(
        "[macrun-install] inspecting DMG {}...",
        dmg_path.display()
    );

    // List DMG contents first so we only extract .pkg / .app items (skipping giant PDF manuals if possible).
    let list_out = Command::new("7z")
        .args(["l", "-slt"])
        .arg(dmg_path)
        .output()
        .map_err(|e| format!("failed to run 7z (is p7zip installed?): {e}"))?;
    if !list_out.status.success() {
        return Err(format!(
            "7z failed to read DMG {}: {}",
            dmg_path.display(),
            String::from_utf8_lossy(&list_out.stderr)
        ));
    }

    let listing = String::from_utf8_lossy(&list_out.stdout);
    let mut pkg_paths = Vec::new();
    let mut app_paths = Vec::new();
    for line in listing.lines() {
        if let Some(p) = line.strip_prefix("Path = ") {
            let trimmed = p.trim();
            if trimmed.ends_with(".pkg") {
                pkg_paths.push(trimmed.to_string());
            } else if trimmed.ends_with(".app")
                && !trimmed.contains(".app/")
                && !trimmed.to_ascii_lowercase().contains("uninstall")
            {
                app_paths.push(trimmed.to_string());
            }
        }
    }

    if !pkg_paths.is_empty() {
        for pkg_rel in &pkg_paths {
            eprintln!("[macrun-install] extracting {pkg_rel} from DMG...");
            let st = Command::new("7z")
                .arg("x")
                .arg("-y")
                .arg(format!("-o{}", dmg_out.display()))
                .arg(dmg_path)
                .arg(pkg_rel)
                .stdout(if opts.verbose {
                    Stdio::inherit()
                } else {
                    Stdio::null()
                })
                .status()
                .map_err(|e| format!("failed to run 7z: {e}"))?;
            if !st.success() {
                return Err(format!("7z failed extracting {pkg_rel} from DMG"));
            }
            let extracted_pkg = dmg_out.join(pkg_rel);
            install_pkg(prefix, &extracted_pkg, staging, opts, installed_packages)?;
            // Free staging space promptly on multi-GB installers
            let _ = fs::remove_file(&extracted_pkg);
        }
        return Ok(());
    }

    if !app_paths.is_empty() {
        for app_rel in &app_paths {
            eprintln!("[macrun-install] extracting {app_rel} from DMG...");
            let st = Command::new("7z")
                .arg("x")
                .arg("-y")
                .arg(format!("-o{}", dmg_out.display()))
                .arg(dmg_path)
                .arg(app_rel)
                .stdout(if opts.verbose {
                    Stdio::inherit()
                } else {
                    Stdio::null()
                })
                .status()
                .map_err(|e| format!("failed to run 7z: {e}"))?;
            if !st.success() {
                return Err(format!("7z failed extracting {app_rel} from DMG"));
            }
            install_app_bundle(prefix, &dmg_out.join(app_rel), opts, installed_packages)?;
        }
        return Ok(());
    }

    // Fallback for single-partition HFS/APFS DMGs where `7z l` only lists the partition image
    // (e.g. `4.hfs`) and `7z x` transparently unpacks the filesystem contents.
    eprintln!(
        "[macrun-install] extracting DMG filesystem {}...",
        dmg_path.display()
    );
    let st = Command::new("7z")
        .arg("x")
        .arg("-y")
        .arg(format!("-o{}", dmg_out.display()))
        .arg(dmg_path)
        .stdout(if opts.verbose {
            Stdio::inherit()
        } else {
            Stdio::null()
        })
        .status()
        .map_err(|e| format!("failed to run 7z: {e}"))?;
    if !st.success() {
        return Err(format!("7z failed extracting DMG {}", dmg_path.display()));
    }

    let mut found_any = false;
    for entry in find_installable_items(&dmg_out, 3) {
        if entry
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.to_ascii_lowercase().contains("uninstall"))
        {
            continue;
        }
        found_any = true;
        dispatch_install(prefix, &entry, staging, opts, installed_packages)?;
    }
    if found_any {
        return Ok(());
    }

    Err(format!(
        "no .pkg or .app found inside DMG {}",
        dmg_path.display()
    ))
}

fn install_pkg(
    prefix: &PrefixLayout,
    pkg_path: &Path,
    staging: &Path,
    opts: &InstallOptions,
    installed_packages: &mut Vec<String>,
) -> Result<(), String> {
    eprintln!("[macrun-install] inspecting XAR package {}...", pkg_path.display());

    let list_out = Command::new("7z")
        .args(["l", "-slt"])
        .arg(pkg_path)
        .output()
        .map_err(|e| format!("failed to run 7z: {e}"))?;
    if !list_out.status.success() {
        return Err(format!("7z failed listing pkg {}", pkg_path.display()));
    }

    let listing = String::from_utf8_lossy(&list_out.stdout);
    let mut payloads: Vec<(String, Option<String>)> = Vec::new();
    let mut has_root_payload = false;
    let mut subpkg_names: Vec<String> = Vec::new();

    for line in listing.lines() {
        if let Some(p) = line.strip_prefix("Path = ") {
            let trimmed = p.trim();
            if trimmed == "Payload" {
                has_root_payload = true;
            } else if let Some(sub) = trimmed.strip_suffix("/Payload") {
                subpkg_names.push(sub.to_string());
            }
        }
    }

    if has_root_payload {
        payloads.push(("Payload".to_string(), Some("PackageInfo".to_string())));
    }
    for sub in subpkg_names {
        let should_skip = opts
            .skip_patterns
            .iter()
            .any(|pat| sub.to_ascii_lowercase().contains(&pat.to_ascii_lowercase()));
        if should_skip {
            eprintln!("[macrun-install] skipping subpackage {sub} (matched filter)");
            continue;
        }
        payloads.push((format!("{sub}/Payload"), Some(format!("{sub}/PackageInfo"))));
    }

    if payloads.is_empty() {
        return Err(format!("no Payload entries found in {}", pkg_path.display()));
    }

    let meta_dir = staging.join("pkg_meta");
    fs::create_dir_all(&meta_dir).map_err(|e| e.to_string())?;

    for (payload_entry, pkginfo_entry) in payloads {
        // Determine install-location from PackageInfo (defaults to "/")
        let mut install_loc = "/".to_string();
        if let Some(ref pi) = pkginfo_entry {
            let out = Command::new("7z")
                .args(["x", "-so"])
                .arg(pkg_path)
                .arg(pi)
                .output();
            if let Ok(o) = out {
                if o.status.success() {
                    let xml = String::from_utf8_lossy(&o.stdout);
                    if let Some(loc) = extract_xml_attr(&xml, "install-location") {
                        install_loc = loc;
                    }
                }
            }
        }

        let target_dir = if install_loc == "/" || install_loc.is_empty() {
            prefix.macos_root()
        } else {
            prefix
                .macos_root()
                .join(install_loc.trim_start_matches('/'))
        };
        fs::create_dir_all(&target_dir).map_err(|e| e.to_string())?;

        eprintln!(
            "[macrun-install] installing {} -> {}...",
            payload_entry,
            target_dir.display()
        );
        stream_extract_payload(pkg_path, &payload_entry, &target_dir)?;
        installed_packages.push(payload_entry);
    }

    Ok(())
}

/// Stream `7z x -so <pkg> <payload>` directly into `cpio -idmu`, auto-detecting:
/// - raw `cpio` (`070707` / `070701`)
/// - `gzip`-compressed `cpio` (`1f 8b`)
/// - Apple `pbzx` (`70 62 7a 78`) chunked `xz` streams
fn stream_extract_payload(
    pkg_path: &Path,
    payload_entry: &str,
    target_dir: &Path,
) -> Result<(), String> {
    let mut z7 = Command::new("7z")
        .args(["x", "-so"])
        .arg(pkg_path)
        .arg(payload_entry)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("failed to spawn 7z: {e}"))?;

    let mut src = z7.stdout.take().ok_or("failed to capture 7z stdout")?;
    let mut magic = [0u8; 4];
    src.read_exact(&mut magic)
        .map_err(|e| format!("failed reading payload header for {payload_entry}: {e}"))?;

    let mut cpio = match Command::new("cpio")
        .args(["-idmu", "--quiet"])
        .current_dir(target_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
    {
        Ok(child) => child,
        Err(e) if e.kind() == io::ErrorKind::NotFound => Command::new("bsdtar")
            .args(["-xf", "-"])
            .current_dir(target_dir)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e2| format!("failed to spawn cpio ({e}) or bsdtar ({e2})"))?,
        Err(e) => return Err(format!("failed to spawn cpio: {e}")),
    };
    let mut cpio_in = cpio.stdin.take().ok_or("failed to open cpio stdin")?;

    let pipe_res: io::Result<()> = (|| {
        if &magic == b"pbzx" {
            decode_pbzx_to_writer(&mut src, &mut cpio_in)
        } else if magic[0] == 0x1f && magic[1] == 0x8b {
            // gzip-compressed cpio
            let mut gz = Command::new("gzip")
                .args(["-dc"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?;
            let mut gz_in = gz.stdin.take().unwrap();
            let mut gz_out = gz.stdout.take().unwrap();
            let writer_thread = std::thread::spawn(move || -> io::Result<()> {
                gz_in.write_all(&magic)?;
                io::copy(&mut src, &mut gz_in)?;
                Ok(())
            });
            io::copy(&mut gz_out, &mut cpio_in)?;
            let _ = writer_thread.join();
            let _ = gz.wait();
            Ok(())
        } else {
            // Raw cpio
            cpio_in.write_all(&magic)?;
            io::copy(&mut src, &mut cpio_in)?;
            Ok(())
        }
    })();

    drop(cpio_in);
    let _ = cpio.wait();
    let _ = z7.wait();

    if let Err(e) = pipe_res {
        // BrokenPipe after cpio reads TRAILER!!! is normal
        if e.kind() != io::ErrorKind::BrokenPipe {
            return Err(format!("error extracting {payload_entry}: {e}"));
        }
    }
    Ok(())
}

/// Pure-Rust Apple `pbzx` container decoder (pipes xz chunks through `xz -dc`).
pub(crate) fn decode_pbzx_to_writer<R: Read, W: Write>(src: &mut R, dst: &mut W) -> io::Result<()> {
    // 8-byte flags follow the 4-byte "pbzx" magic
    let mut flags_buf = [0u8; 8];
    src.read_exact(&mut flags_buf)?;
    let mut flags = u64::from_be_bytes(flags_buf);

    while (flags & (1 << 24)) != 0 {
        let mut hdr = [0u8; 16];
        if src.read_exact(&mut hdr).is_err() {
            break;
        }
        flags = u64::from_be_bytes(hdr[0..8].try_into().unwrap());
        let chunk_len = u64::from_be_bytes(hdr[8..16].try_into().unwrap()) as usize;
        let mut chunk = vec![0u8; chunk_len];
        src.read_exact(&mut chunk)?;

        if chunk.len() >= 6 && &chunk[0..6] == b"\xfd7zXZ\x00" {
            let mut xz = Command::new("xz")
                .args(["-dc"])
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()?;
            let mut xz_in = xz.stdin.take().unwrap();
            let mut xz_out = xz.stdout.take().unwrap();
            let t = std::thread::spawn(move || {
                let _ = xz_in.write_all(&chunk);
            });
            io::copy(&mut xz_out, dst)?;
            let _ = t.join();
            let _ = xz.wait();
        } else {
            dst.write_all(&chunk)?;
        }
    }
    Ok(())
}

fn extract_xml_attr(xml: &str, attr: &str) -> Option<String> {
    let needle = format!("{attr}=\"");
    let start = xml.find(&needle)? + needle.len();
    let end = xml[start..].find('"')?;
    Some(xml[start..start + end].to_string())
}

fn find_installable_items(dir: &Path, max_depth: usize) -> Vec<PathBuf> {
    let mut found = Vec::new();
    fn walk(d: &Path, depth: usize, max_depth: usize, out: &mut Vec<PathBuf>) {
        if depth > max_depth {
            return;
        }
        let Ok(entries) = fs::read_dir(d) else {
            return;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(ext.as_str(), "dmg" | "pkg") && p.is_file() {
                out.push(p);
            } else if ext == "app" && p.is_dir() {
                out.push(p);
            } else if p.is_dir() {
                walk(&p, depth + 1, max_depth, out);
            }
        }
    }
    walk(dir, 0, max_depth, &mut found);
    found
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> Result<(), String> {
    fs::create_dir_all(dst).map_err(|e| format!("failed to create {}: {e}", dst.display()))?;
    let entries = fs::read_dir(src).map_err(|e| format!("failed to read {}: {e}", src.display()))?;
    for entry in entries.flatten() {
        let fname = entry.file_name();
        if fname
            .to_str()
            .is_some_and(|n| n.contains(":com.apple."))
        {
            continue;
        }
        let p = entry.path();
        let target = dst.join(fname);
        let meta = fs::symlink_metadata(&p).map_err(|e| e.to_string())?;
        if meta.file_type().is_symlink() {
            let link_target = fs::read_link(&p).map_err(|e| e.to_string())?;
            let _ = fs::remove_file(&target);
            std::os::unix::fs::symlink(&link_target, &target).map_err(|e| e.to_string())?;
        } else if meta.is_dir() {
            copy_dir_recursive(&p, &target)?;
        } else {
            fs::copy(&p, &target).map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

pub(crate) fn is_macho_header(path: &Path) -> bool {
    let Ok(mut f) = fs::File::open(path) else {
        return false;
    };
    let mut magic = [0u8; 4];
    if f.read_exact(&mut magic).is_err() {
        return false;
    }
    matches!(
        magic,
        [0xcf, 0xfa, 0xed, 0xfe]
            | [0xfe, 0xed, 0xfa, 0xcf]
            | [0xca, 0xfe, 0xba, 0xbe]
            | [0xbe, 0xba, 0xfe, 0xca]
            | [0xca, 0xfe, 0xba, 0xbf]
            | [0xbf, 0xba, 0xfe, 0xca]
    )
}

/// Install third-party Darwin Mach-O runtime libraries (such as open-source Swift `libswift*.dylib`
/// or `.framework` bundles) into a prefix so `darwin-dyld` loads them natively ahead of thunks.
///
/// `source` may be a single `.dylib`, a `.framework` directory, a directory of `.dylib`s (e.g. a
/// Swift toolchain's `usr/lib/swift/macosx/`), or a `.pkg`/`.dmg`/`.zip` containing them.
/// When `dest_rel` is `None`, `libswift*.dylib` installs to `usr/lib/swift`, `.framework` to
/// `Library/Frameworks`, and other `.dylib`s to `usr/local/lib`.
pub fn install_runtime_libs(
    prefix: &PrefixLayout,
    source: &Path,
    dest_rel: Option<&str>,
) -> Result<Vec<PathBuf>, String> {
    prefix.init()?;
    if !source.exists() {
        return Err(format!("library source not found: {}", source.display()));
    }

    let ext = source
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();

    let mut installed = Vec::new();
    let root = prefix.macos_root();

    if ext == "framework" && source.is_dir() {
        let name = source
            .file_name()
            .ok_or_else(|| format!("invalid framework path: {}", source.display()))?;
        let dst = match dest_rel {
            Some(rel) => root.join(rel.trim_start_matches('/')).join(name),
            None => root.join("Library").join("Frameworks").join(name),
        };
        copy_dir_recursive(source, &dst)?;
        installed.push(dst);
        return Ok(installed);
    }

    if source.is_file() && ext == "dylib" {
        if !is_macho_header(source) {
            return Err(format!(
                "{} is not a 64-bit/Universal Darwin Mach-O library",
                source.display()
            ));
        }
        let fname = source
            .file_name()
            .ok_or_else(|| format!("invalid dylib path: {}", source.display()))?;
        let fname_str = fname.to_string_lossy();
        let target_dir = match dest_rel {
            Some(rel) => root.join(rel.trim_start_matches('/')),
            None if fname_str.starts_with("libswift") => root.join("usr/lib/swift"),
            None => root.join("usr/local/lib"),
        };
        fs::create_dir_all(&target_dir).map_err(|e| e.to_string())?;
        let dst = target_dir.join(fname);
        fs::copy(source, &dst).map_err(|e| format!("failed to copy {}: {e}", source.display()))?;
        installed.push(dst);
        return Ok(installed);
    }

    if source.is_dir() {
        collect_and_install_dylibs_from_dir(source, &root, dest_rel, &mut installed)?;
        if installed.is_empty() {
            return Err(format!(
                "no Darwin Mach-O .dylib files found under {}",
                source.display()
            ));
        }
        return Ok(installed);
    }

    // Archive/installer container (.pkg, .dmg, .zip): extract to staging and install all Mach-O .dylibs
    if matches!(ext.as_str(), "pkg" | "dmg" | "zip") {
        let staging = std::env::temp_dir().join(format!(
            "macrun_lib_install_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_millis())
                .unwrap_or(0)
        ));
        fs::create_dir_all(&staging).map_err(|e| e.to_string())?;
        let res = (|| -> Result<(), String> {
            let st = Command::new("7z")
                .arg("x")
                .arg("-y")
                .arg(format!("-o{}", staging.display()))
                .arg(source)
                .stdout(Stdio::null())
                .status()
                .map_err(|e| format!("failed to run 7z: {e}"))?;
            if !st.success() {
                return Err(format!("7z failed extracting {}", source.display()));
            }
            // If a .pkg was extracted or provided, also unpack any Payload files via install_pkg into prefix
            if ext == "pkg" {
                let mut pkgs = Vec::new();
                install_pkg(
                    prefix,
                    source,
                    &staging,
                    &InstallOptions::default(),
                    &mut pkgs,
                )?;
                if root.join("usr/lib/swift").is_dir() {
                    for e in fs::read_dir(root.join("usr/lib/swift")).into_iter().flatten().flatten() {
                        let p = e.path();
                        if p.is_file() && is_macho_header(&p) {
                            installed.push(p);
                        }
                    }
                }
            } else {
                collect_and_install_dylibs_from_dir(&staging, &root, dest_rel, &mut installed)?;
            }
            Ok(())
        })();
        let _ = fs::remove_dir_all(&staging);
        res?;
        if installed.is_empty() {
            return Err(format!(
                "no Darwin Mach-O .dylib files found inside {}",
                source.display()
            ));
        }
        return Ok(installed);
    }

    Err(format!(
        "unsupported library source '{}' (expected .dylib, .framework, directory, .pkg, .dmg, or .zip)",
        source.display()
    ))
}

fn collect_and_install_dylibs_from_dir(
    dir: &Path,
    macos_root: &Path,
    dest_rel: Option<&str>,
    out: &mut Vec<PathBuf>,
) -> Result<(), String> {
    let entries = fs::read_dir(dir).map_err(|e| format!("failed to read {}: {e}", dir.display()))?;
    for entry in entries.flatten() {
        let p = entry.path();
        let fname = entry.file_name();
        let fname_str = fname.to_string_lossy();
        if fname_str.contains(":com.apple.") {
            continue;
        }
        let meta = fs::symlink_metadata(&p).map_err(|e| e.to_string())?;
        if meta.is_dir() {
            collect_and_install_dylibs_from_dir(&p, macos_root, dest_rel, out)?;
        } else if fname_str.ends_with(".dylib") {
            let target_dir = match dest_rel {
                Some(rel) => macos_root.join(rel.trim_start_matches('/')),
                None if fname_str.starts_with("libswift") => macos_root.join("usr/lib/swift"),
                None => macos_root.join("usr/local/lib"),
            };
            if meta.file_type().is_symlink() {
                if let Ok(link_target) = fs::read_link(&p) {
                    fs::create_dir_all(&target_dir).map_err(|e| e.to_string())?;
                    let dst = target_dir.join(&fname);
                    let _ = fs::remove_file(&dst);
                    let _ = std::os::unix::fs::symlink(&link_target, &dst);
                    out.push(dst);
                }
            } else if is_macho_header(&p) {
                fs::create_dir_all(&target_dir).map_err(|e| e.to_string())?;
                let dst = target_dir.join(&fname);
                fs::copy(&p, &dst).map_err(|e| format!("failed to copy {}: {e}", p.display()))?;
                out.push(dst);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_runtime_libs_places_swift_and_local_dylibs() {
        let root = std::env::temp_dir().join(format!(
            "macrun_install_rt_libs_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        let prefix = PrefixLayout::new(root.join("prefix"));
        let src_dir = root.join("src_libs");
        fs::create_dir_all(&src_dir).unwrap();

        fs::write(src_dir.join("libswiftCore.dylib"), b"\xcf\xfa\xed\xfe\x07\x00\x00\x01").unwrap();
        fs::write(src_dir.join("libcustom.dylib"), b"\xca\xfe\xba\xbe\x00\x00\x00\x02").unwrap();
        fs::write(src_dir.join("not_macho.dylib"), b"plain text").unwrap();

        let installed = install_runtime_libs(&prefix, &src_dir, None).unwrap();
        assert_eq!(installed.len(), 2);
        assert!(prefix.macos_root().join("usr/lib/swift/libswiftCore.dylib").is_file());
        assert!(prefix.macos_root().join("usr/local/lib/libcustom.dylib").is_file());
        assert!(!prefix.macos_root().join("usr/local/lib/not_macho.dylib").exists());

        let _ = fs::remove_dir_all(&root);
    }
}
