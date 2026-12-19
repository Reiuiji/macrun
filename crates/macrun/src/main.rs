//! `macrun` — Pure-userspace macOS Mach-O ABI translator & Bottles/Lutris runner CLI for Linux.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

mod monitor;

use macrun::goldia;

use darwin_dyld::{
    SymbolResolver, audit_transitive_symbols, init_runtime, is_system_dylib,
    load_macho_process_with_prefix, resolve_app_bundle,
};
use darwin_exec::{ExecutionBackend, LaunchPlan};
use darwin_exec::arm64::Arm64Backend;
#[cfg(target_arch = "x86_64")]
use darwin_exec::x86_64_sud::{X86_64NativeBackend, append_guest_ranges, check_sud_support};
use darwin_libs::LibSystemResolver;
use darwin_macho::{
    BinaryContainer, CPU_TYPE_ARM64, CPU_TYPE_X86_64, EntryPoint, MH_PIE, MachO, cpu_type_name,
    filetype_name,
};
use darwin_prefix::{
    ABSTRACT_FRAMEWORKS, ABSTRACT_USR_LIBS, InstallOptions, MacOsVersionEnv, PrefixLayout,
    RUNNER_NAME, default_versions_dir, detect_runner_parents, detect_runner_targets,
    generate_lutris_installer_yaml, install_package, install_runner_at,
    install_versioned_runner_at,
};
use darwin_sys::mounts::{
    MacFilesystemSettings, MountEntry, UserDirKind, UserDirOverride, UserDirsMode,
    detect_active_host_home,
};
use darwin_sys::os_version::{
    MacOsVersionProfile, canonical_version_id, set_active_os_version,
};
use darwin_sys::security::{
    CodeSigningMode, KeychainMode, MacSecuritySettings, TrustCertsMode,
    set_active_security_settings,
};
use darwin_sys::vfs::set_filesystem_settings;

fn usage() {
    eprintln!(
        "macrun — Pure-userspace macOS ABI translator & Bottles/Lutris runner for Linux\n\
         \n\
         USAGE:\n\
         \tmacrun run [--prefix <dir>] [--macos <ver>] [--trace-syscalls] [--verbose] [--monitor] [--timeout <secs>] [--out <file>] [--json] <macho|.app|AppName|/Applications/...|.macrun.exe> [args...]\n\
         \tmacrun inspect [--prefix <dir>] <macho|.app|AppName|/Applications/...|.macrun.exe>\n\
         \tmacrun analyze [--prefix <dir>] [--macos <ver>] [--monitor] [--timeout <secs>] [--out <file>] [--json] <macho|.app|AppName|/Applications/...|.macrun.exe> [args...]\n\
         \tmacrun install [--prefix <dir>] [--skip <substr>] [--verbose] <file.zip|file.dmg|file.pkg|App.app>\n\
         \tmacrun settings [--prefix <dir>] [--json]\n\
         \tmacrun ui [args...]\n\
         \tmacrun prefix init [--prefix <dir>] [--macos <ver>] [--version-dir <dir>] [--wine-compat] [--trust-certs <system|prefix|none>] [--ca-bundle <path>] [--code-signing <allow|strict>] [--keychain <prefix|memory|disabled>]\n\
         \tmacrun prefix migrate [--prefix <dir>]\n\
         \tmacrun prefix set-version [--prefix <dir>] <ver>\n\
         \tmacrun prefix set-security [--prefix <dir>] [--trust-certs <system|prefix|none>] [--ca-bundle <path>] [--code-signing <allow|strict>] [--keychain <prefix|memory|disabled>]\n\
         \tmacrun prefix mount <list|add|remove|user|host> [--prefix <dir>] [args...] [--ro|--rw]\n\
         \tmacrun prefix install-lib [--prefix <dir>] [--dest <rel-dir>] <lib.dylib|dir|pkg|dmg|zip>\n\
         \tmacrun libs <list|install|remove> [--prefix <dir>] [--from-file <path>] [<lib-id>]\n\
         \tmacrun prefix set-user-dirs [--prefix <dir>] <isolated|host|host-ro> [--home <dir|auto|active>]\n\
         \tmacrun prefix set-user-dir [--prefix <dir>] <documents|desktop|downloads|pictures|movies|music|all> <isolated|host|host-ro|reset|/abs/path> [--ro|--rw]\n\
         \tmacrun prefix info [--prefix <dir>]\n\
         \tmacrun prefix list [--prefix <dir>]\n\
         \tmacrun version <presets|list|create|info|delete> [args...]\n\
         \tmacrun integrate [--target <dir>] [--version <ver> | --all-versions]\n\
         \tmacrun lutris-yaml <app-name> <slug> [installer-hint]\n\
         \tmacrun goldia verify [--bundle <dir-or-tar.gz>] [--suite <name>] [--out <report.md>] [--json]\n\
         \tmacrun doctor [--prefix <dir>] [--target <app>] [--monitor] [--latest] [--timeout <secs>] [--out <file>] [--json]\n"
    );
}

fn resolve_profile_spec(spec: &str) -> Option<MacOsVersionProfile> {
    if let Some(env) = MacOsVersionEnv::resolve(spec, None) {
        return Some(env.profile);
    }
    if let Some(p) = MacOsVersionProfile::from_preset(spec) {
        return Some(p);
    }
    if let Some((maj, min, pat)) = MacOsVersionProfile::parse_semver(spec) {
        let mut base = MacOsVersionProfile::from_preset(&maj.to_string()).unwrap_or_default();
        base.id = format!("macos-{maj}.{min}");
        base.major = maj;
        base.minor = min;
        base.patch = pat;
        return Some(base);
    }
    None
}

fn resolve_or_create_version_env(spec: &str, self_exe: &Path) -> Result<MacOsVersionEnv, String> {
    if let Some(existing) = MacOsVersionEnv::resolve(spec, None) {
        return Ok(existing);
    }
    if let Some(profile) = resolve_profile_spec(spec) {
        return MacOsVersionEnv::create(profile, self_exe, None);
    }
    Err(format!(
        "unknown macOS version or preset '{spec}' (run `macrun version presets` to list options)"
    ))
}

fn resolve_target_binary(prefix: &PrefixLayout, raw_arg: &str) -> Result<PathBuf, String> {
    let resolved = prefix.resolve_launch_target(raw_arg)?;
    if let Some(bundle) = resolve_app_bundle(&resolved)? {
        Ok(bundle.executable_path)
    } else if resolved.is_file() {
        Ok(resolved)
    } else {
        Err(format!("target path not found: {}", resolved.display()))
    }
}

fn cmd_tiers(args: Vec<String>) -> ExitCode {
    let mut prefix_path: Option<std::path::PathBuf> = None;
    let mut iso_path: Option<std::path::PathBuf> = None;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--prefix" => {
                if i + 1 < args.len() {
                    prefix_path = Some(std::path::PathBuf::from(&args[i + 1]));
                    i += 2;
                } else {
                    eprintln!("macrun tiers: --prefix requires a path");
                    return ExitCode::FAILURE;
                }
            }
            "--iso" => {
                if i + 1 < args.len() {
                    iso_path = Some(std::path::PathBuf::from(&args[i + 1]));
                    i += 2;
                } else {
                    eprintln!("macrun tiers: --iso requires a path");
                    return ExitCode::FAILURE;
                }
            }
            other => {
                eprintln!("macrun tiers: unknown option '{other}'");
                return ExitCode::FAILURE;
            }
        }
    }
    let layout = prefix_path.map(darwin_prefix::PrefixLayout::new);
    let items = darwin_prefix::tiers::audit_tiers(layout.as_ref());
    let mut cur_tier: Option<darwin_prefix::tiers::Tier> = None;
    for item in &items {
        if cur_tier != Some(item.tier) {
            if cur_tier.is_some() {
                println!();
            }
            println!("=== {} ===", item.tier.label());
            cur_tier = Some(item.tier);
        }
        println!(
            "  [{:7}] {:42} | {}  ({})",
            item.state.as_str(),
            item.darwin_lib,
            item.detail,
            item.open_source_ref
        );
    }
    if let Some(iso) = iso_path {
        println!("\n=== macOS Installer ISO Inspection ===");
        match darwin_prefix::tiers::inspect_macos_iso(&iso) {
            Some(info) => {
                println!("  ISO:              {}", info.path);
                println!("  Size:             {:.2} GiB", (info.size_bytes as f64) / (1024.0 * 1024.0 * 1024.0));
                println!("  Installer App:    {}", info.installer_app.as_deref().unwrap_or("(not detected)"));
                println!("  SharedSupport:    {}", if info.has_shared_support_dmg { "present (SharedSupport.dmg)" } else { "not found" });
            }
            None => {
                println!("  Failed to inspect ISO '{}' (ensure 7z is installed and file exists)", iso.display());
            }
        }
    }
    ExitCode::SUCCESS
}

fn cmd_iso(args: Vec<String>) -> ExitCode {
    if args.len() < 2 {
        eprintln!("usage: macrun iso <inspect|list> <macos.iso> [filter]");
        return ExitCode::FAILURE;
    }
    let sub = args[0].as_str();
    let iso = PathBuf::from(&args[1]);
    match sub {
        "inspect" => match darwin_prefix::tiers::inspect_macos_iso(&iso) {
            Some(info) => {
                println!("ISO:           {}", info.path);
                println!("Size:          {:.2} GiB", (info.size_bytes as f64) / (1024.0 * 1024.0 * 1024.0));
                println!("Installer App: {}", info.installer_app.as_deref().unwrap_or("(not detected)"));
                println!("SharedSupport: {}", if info.has_shared_support_dmg { "present (SharedSupport.dmg)" } else { "not found" });
                ExitCode::SUCCESS
            }
            None => {
                eprintln!("failed to inspect ISO '{}' (ensure 7z is installed)", iso.display());
                ExitCode::FAILURE
            }
        },
        "list" => {
            let filter = args.get(2).map(|s| s.to_ascii_lowercase());
            match std::process::Command::new("7z").args(["l"]).arg(&iso).output() {
                Ok(out) if out.status.success() => {
                    let txt = String::from_utf8_lossy(&out.stdout);
                    let mut shown = 0usize;
                    for line in txt.lines() {
                        if let Some(ref f) = filter {
                            if !line.to_ascii_lowercase().contains(f) {
                                continue;
                            }
                        }
                        println!("{line}");
                        shown += 1;
                        if shown >= 100 {
                            println!("... (truncated at 100 matching lines)");
                            break;
                        }
                    }
                    ExitCode::SUCCESS
                }
                _ => {
                    eprintln!("failed to list ISO '{}' via 7z", iso.display());
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            eprintln!("usage: macrun iso <inspect|list> <macos.iso> [filter]");
            ExitCode::FAILURE
        }
    }
}

fn cmd_doctor(args: Vec<String>) -> ExitCode {
    let mut explicit_prefix: Option<PathBuf> = None;
    let mut target: Option<String> = None;
    let mut monitor_mode = false;
    let mut latest_mode = false;
    let mut timeout_secs: Option<u64> = None;
    let mut out_file: Option<PathBuf> = None;
    let mut json_mode = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--prefix" if i + 1 < args.len() => {
                explicit_prefix = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--target" if i + 1 < args.len() => {
                target = Some(args[i + 1].clone());
                i += 2;
            }
            "--monitor" => {
                monitor_mode = true;
                i += 1;
            }
            "--latest" => {
                latest_mode = true;
                i += 1;
            }
            "--timeout" if i + 1 < args.len() => {
                match args[i + 1].parse::<u64>() {
                    Ok(v) => timeout_secs = Some(v),
                    Err(_) => {
                        eprintln!("macrun doctor: invalid --timeout value '{}'", args[i + 1]);
                        return ExitCode::FAILURE;
                    }
                }
                i += 2;
            }
            "--out" if i + 1 < args.len() => {
                out_file = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--json" => {
                json_mode = true;
                i += 1;
            }
            other if !other.starts_with('-') && target.is_none() => {
                target = Some(other.to_string());
                i += 1;
            }
            other => {
                eprintln!("unknown doctor option: {other}");
                usage();
                return ExitCode::FAILURE;
            }
        }
    }

    monitor::run_doctor_extended(
        explicit_prefix,
        target,
        monitor_mode,
        latest_mode,
        timeout_secs,
        out_file,
        json_mode,
    )
}

fn cmd_analyze(args: Vec<String>) -> ExitCode {
    let mut explicit_prefix: Option<PathBuf> = None;
    let mut macos_spec: Option<String> = None;
    let mut monitor_mode = false;
    let mut timeout_secs: Option<u64> = None;
    let mut out_file: Option<PathBuf> = None;
    let mut json_mode = false;
    let mut target: Option<String> = None;
    let mut target_args: Vec<String> = Vec::new();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--prefix" if i + 1 < args.len() => {
                explicit_prefix = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--macos" if i + 1 < args.len() => {
                macos_spec = Some(args[i + 1].clone());
                i += 2;
            }
            "--monitor" => {
                monitor_mode = true;
                i += 1;
            }
            "--timeout" if i + 1 < args.len() => {
                match args[i + 1].parse::<u64>() {
                    Ok(v) => timeout_secs = Some(v),
                    Err(_) => {
                        eprintln!("macrun analyze: invalid --timeout value '{}'", args[i + 1]);
                        return ExitCode::FAILURE;
                    }
                }
                i += 2;
            }
            "--out" if i + 1 < args.len() => {
                out_file = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--json" => {
                json_mode = true;
                i += 1;
            }
            "--" => {
                i += 1;
                if i < args.len() {
                    target = Some(args[i].clone());
                    target_args.extend(args[i + 1..].iter().cloned());
                }
                break;
            }
            other if other.starts_with('-') => {
                eprintln!("unknown analyze option: {other}");
                usage();
                return ExitCode::FAILURE;
            }
            other => {
                target = Some(other.to_string());
                target_args.extend(args[i + 1..].iter().cloned());
                break;
            }
        }
    }

    let Some(raw_target) = target else {
        usage();
        return ExitCode::FAILURE;
    };

    if monitor_mode {
        monitor::run_monitored_session(monitor::MonitorOptions {
            explicit_prefix,
            macos_spec,
            target: raw_target,
            target_args,
            timeout_secs,
            out_file,
            json_mode,
            trace_syscalls: false,
            verbose: false,
        })
    } else {
        monitor::run_analyze(
            explicit_prefix,
            macos_spec,
            &raw_target,
            out_file,
            json_mode,
        )
    }
}

fn apply_security_flags(
    sec: &mut MacSecuritySettings,
    trust_certs: Option<&str>,
    ca_bundle: Option<&str>,
    code_signing: Option<&str>,
    keychain: Option<&str>,
) -> Result<bool, String> {
    let mut changed = false;
    if let Some(v) = trust_certs {
        sec.trust_certs = TrustCertsMode::parse(v).ok_or_else(|| {
            format!("invalid --trust-certs value '{v}' (expected: system, prefix, none)")
        })?;
        changed = true;
    }
    if let Some(v) = ca_bundle {
        let trimmed = v.trim();
        sec.ca_bundle =
            if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("auto") || trimmed.eq_ignore_ascii_case("none") {
                None
            } else {
                Some(trimmed.to_string())
            };
        changed = true;
    }
    if let Some(v) = code_signing {
        sec.code_signing = CodeSigningMode::parse(v).ok_or_else(|| {
            format!("invalid --code-signing value '{v}' (expected: allow, strict)")
        })?;
        changed = true;
    }
    if let Some(v) = keychain {
        sec.keychain = KeychainMode::parse(v).ok_or_else(|| {
            format!("invalid --keychain value '{v}' (expected: prefix, memory, disabled)")
        })?;
        changed = true;
    }
    Ok(changed)
}

fn count_custom_certs(dir: &Path) -> usize {
    let Ok(rd) = fs::read_dir(dir) else {
        return 0;
    };
    rd.flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                    matches!(e.to_ascii_lowercase().as_str(), "pem" | "crt" | "cer" | "der")
                })
        })
        .count()
}

fn print_security_summary(prefix: &PrefixLayout, sec: &MacSecuritySettings) {
    let certs_dir = prefix.custom_certs_dir();
    let custom_count = count_custom_certs(&certs_dir);
    let resolved_ca = sec
        .effective_ca_bundle_path()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "none".to_string());
    println!("  Trust certs:    {} (CA bundle: {})", sec.trust_certs, resolved_ca);
    if let Some(ref explicit) = sec.ca_bundle {
        println!("  CA override:    {explicit}");
    }
    println!("  Code signing:   {}", sec.code_signing);
    println!("  Keychain:       {}", sec.keychain);
    println!(
        "  Custom certs:   {} ({} file(s))",
        certs_dir.display(),
        custom_count
    );
}

fn print_filesystem_summary(fs_cfg: &MacFilesystemSettings) {
    let home_desc = fs_cfg
        .effective_host_home()
        .unwrap_or_else(|| "unset".to_string());
    if fs_cfg.user_dirs == UserDirsMode::Isolated {
        println!("  User dirs:      {}", fs_cfg.user_dirs);
    } else {
        println!("  User dirs:      {} -> {}", fs_cfg.user_dirs, home_desc);
    }
    if !fs_cfg.user_dir_overrides.is_empty() {
        println!("  User dir overrides ({}):", fs_cfg.user_dir_overrides.len());
        for (kind, mode, path_opt) in fs_cfg.resolved_user_dirs() {
            if !fs_cfg.user_dir_overrides.iter().any(|o| o.dir == kind) {
                continue;
            }
            match path_opt {
                Some(p) => println!("    - {:<14} -> {} [{}]", kind.virtual_path(), p, mode),
                None => println!("    - {:<14} -> (prefix) [{}]", kind.virtual_path(), mode),
            }
        }
    }
    if fs_cfg.mounts.is_empty() {
        println!("  Mounts:         /Volumes/Macintosh HD (prefix root only)");
    } else {
        println!("  Mounts ({}):", fs_cfg.mounts.len());
        for m in &fs_cfg.mounts {
            let mode = if m.read_only { "ro" } else { "rw" };
            println!("    - /Volumes/{:<14} -> {} [{}]", m.name, m.host_path, mode);
        }
    }
}

fn cmd_libs(mut args: Vec<String>) -> ExitCode {
    let sub = if args.is_empty() {
        "list".to_string()
    } else {
        args.remove(0)
    };
    let mut explicit_prefix: Option<PathBuf> = None;
    let mut from_file: Option<PathBuf> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--prefix" if i + 1 < args.len() => {
                explicit_prefix = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--from-file" if i + 1 < args.len() => {
                from_file = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            other => {
                positional.push(other.to_string());
                i += 1;
            }
        }
    }
    let prefix = PrefixLayout::resolve(explicit_prefix.as_deref());
    match sub.as_str() {
        "list" => {
            println!(
                "macrun Library Manager (cache: {}, prefix: {}):",
                darwin_prefix::default_libraries_dir().display(),
                prefix.root.display()
            );
            for st in darwin_prefix::list_prefix_libraries(&prefix) {
                let state = if st.installed_in_prefix {
                    format!("installed ({} dylibs)", st.installed_files)
                } else if st.cached {
                    "cached (ready to install)".to_string()
                } else {
                    format!("available (~{} MB download)", st.entry.approx_download_mb)
                };
                println!("  - {:<14} {}  [{}]", st.entry.id, st.entry.name, state);
                println!("      {}", st.entry.description);
                println!("      source: {}", st.entry.homepage);
            }
            let dylibs = darwin_prefix::list_installed_macho_dylibs(&prefix);
            println!(
                "\nActive Mach-O runtime overrides in prefix ({}):",
                dylibs.len()
            );
            for p in dylibs.iter().take(20) {
                println!("  * {}", p.display());
            }
            if dylibs.len() > 20 {
                println!("  ... and {} more", dylibs.len() - 20);
            }
            ExitCode::SUCCESS
        }
        "install" => {
            let Some(id) = positional.first() else {
                eprintln!("usage: macrun libs install [--prefix <dir>] [--from-file <pkg|dir>] <lib-id>");
                return ExitCode::FAILURE;
            };
            match darwin_prefix::install_library_into_prefix(
                &prefix,
                id,
                from_file.as_deref(),
                &mut |msg| eprintln!("[macrun-libs] {msg}"),
            ) {
                Ok(installed) => {
                    println!(
                        "Installed '{}' ({} Mach-O dylibs) into {}",
                        id,
                        installed.len(),
                        prefix.root.display()
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("macrun libs install failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "remove" | "uninstall" => {
            let Some(id) = positional.first() else {
                eprintln!("usage: macrun libs remove [--prefix <dir>] <lib-id>");
                return ExitCode::FAILURE;
            };
            match darwin_prefix::remove_library_from_prefix(&prefix, id) {
                Ok(n) => {
                    println!("Removed {n} file(s) for '{id}' from {}", prefix.root.display());
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("macrun libs remove failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "override" | "overrides" => {
            let cfg_path = prefix.root.join("macrun_lib_overrides.conf");
            let mut entries: Vec<(String, String)> = std::fs::read_to_string(&cfg_path)
                .unwrap_or_default()
                .lines()
                .filter_map(|l| {
                    let t = l.trim();
                    if t.is_empty() || t.starts_with('#') {
                        return None;
                    }
                    let (k, v) = t.split_once('=')?;
                    Some((k.trim().to_string(), v.trim().to_string()))
                })
                .collect();

            if positional.is_empty() || positional[0] == "list" {
                println!("Library overrides in {} ({}):", cfg_path.display(), entries.len());
                if entries.is_empty() {
                    println!("  (none — auto: prefix Mach-O for Swift/3rd-party, Rust native for system ABI)");
                } else {
                    for (k, v) in &entries {
                        println!("  {k:<32} = {v}");
                    }
                }
                println!("\nTip: swap any library with `macrun libs override [--prefix <dir>] <lib> <native|macho|auto>`");
                println!("     or per-run via `MACRUN_LIB_OVERRIDES=\"libswiftCore=native,Foundation=macho\"`");
                return ExitCode::SUCCESS;
            }

            let (lib, mode) = if positional[0] == "set" && positional.len() >= 3 {
                (positional[1].clone(), positional[2].to_ascii_lowercase())
            } else if positional.len() >= 2 {
                (positional[0].clone(), positional[1].to_ascii_lowercase())
            } else {
                eprintln!("usage: macrun libs override [--prefix <dir>] [list | <lib> <native|macho|auto>]");
                return ExitCode::FAILURE;
            };

            entries.retain(|(k, _)| !k.eq_ignore_ascii_case(&lib));
            match mode.as_str() {
                "auto" | "default" | "reset" | "remove" => {
                    println!("Reset override for '{lib}' to auto");
                }
                "native" | "rust" | "builtin" | "thunk" => {
                    entries.push((lib.clone(), "native".to_string()));
                    println!("Set '{lib}' -> native (macrun Rust/host-bridge)");
                }
                "macho" | "apple" | "prefix" => {
                    entries.push((lib.clone(), "macho".to_string()));
                    println!("Set '{lib}' -> macho (prefix Apple/open-source Mach-O)");
                }
                _ => {
                    eprintln!("invalid override mode '{mode}' (expected native, macho, or auto)");
                    return ExitCode::FAILURE;
                }
            }
            let _ = std::fs::create_dir_all(&prefix.root);
            let mut out = String::from("# macrun per-library swap overrides (native = Rust, macho = prefix Mach-O)\n");
            for (k, v) in &entries {
                out.push_str(&format!("{k}={v}\n"));
            }
            if let Err(e) = std::fs::write(&cfg_path, out) {
                eprintln!("failed to write {}: {e}", cfg_path.display());
                return ExitCode::FAILURE;
            }
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("usage: macrun libs <list|install|remove|override> [--prefix <dir>] [--from-file <path>] [<lib-id>]");
            ExitCode::FAILURE
        }
    }
}

fn cmd_prefix(mut args: Vec<String>) -> ExitCode {
    if args.is_empty() {
        usage();
        return ExitCode::FAILURE;
    }
    let sub = args.remove(0);
    let mut explicit_prefix: Option<PathBuf> = None;
    let mut macos_spec: Option<String> = None;
    let mut version_dir: Option<PathBuf> = None;
    let mut trust_certs_flag: Option<String> = None;
    let mut ca_bundle_flag: Option<String> = None;
    let mut code_signing_flag: Option<String> = None;
    let mut keychain_flag: Option<String> = None;
    let mut source_flag: Option<String> = None;
    let mut home_flag: Option<String> = None;
    let mut dest_flag: Option<String> = None;
    let mut ro_flag: Option<bool> = None;
    let mut wine_compat = false;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--prefix" if i + 1 < args.len() => {
                explicit_prefix = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--macos" | "--version" if i + 1 < args.len() => {
                macos_spec = Some(args[i + 1].clone());
                i += 2;
            }
            "--version-dir" if i + 1 < args.len() => {
                version_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--trust-certs" if i + 1 < args.len() => {
                trust_certs_flag = Some(args[i + 1].clone());
                i += 2;
            }
            "--ca-bundle" if i + 1 < args.len() => {
                ca_bundle_flag = Some(args[i + 1].clone());
                i += 2;
            }
            "--code-signing" if i + 1 < args.len() => {
                code_signing_flag = Some(args[i + 1].clone());
                i += 2;
            }
            "--keychain" if i + 1 < args.len() => {
                keychain_flag = Some(args[i + 1].clone());
                i += 2;
            }
            "--dest" if i + 1 < args.len() => {
                dest_flag = Some(args[i + 1].clone());
                i += 2;
            }
            "--source" if i + 1 < args.len() => {
                source_flag = Some(args[i + 1].clone());
                i += 2;
            }
            "--home" if i + 1 < args.len() => {
                home_flag = Some(args[i + 1].clone());
                i += 2;
            }
            "--ro" | "--read-only" => {
                ro_flag = Some(true);
                i += 1;
            }
            "--rw" | "--read-write" => {
                ro_flag = Some(false);
                i += 1;
            }
            "--wine-compat" => {
                wine_compat = true;
                i += 1;
            }
            other => {
                positional.push(other.to_string());
                i += 1;
            }
        }
    }

    let prefix = PrefixLayout::resolve(explicit_prefix.as_deref());
    match sub.as_str() {
        "init" => {
            let linked_dir = if let Some(vdir) = version_dir {
                Some(vdir)
            } else if let Some(ref spec) = macos_spec {
                let self_exe = match env::current_exe() {
                    Ok(p) => p,
                    Err(e) => {
                        eprintln!("failed to locate current macrun binary: {e}");
                        return ExitCode::FAILURE;
                    }
                };
                match resolve_or_create_version_env(spec, &self_exe) {
                    Ok(env_v) => Some(env_v.root),
                    Err(e) => {
                        eprintln!("macrun prefix init failed: {e}");
                        return ExitCode::FAILURE;
                    }
                }
            } else {
                None
            };
            match prefix.init_with_options(linked_dir.as_deref(), None, wine_compat) {
                Ok(prof) => {
                    let mut sec = prefix.read_security_settings();
                    match apply_security_flags(
                        &mut sec,
                        trust_certs_flag.as_deref(),
                        ca_bundle_flag.as_deref(),
                        code_signing_flag.as_deref(),
                        keychain_flag.as_deref(),
                    ) {
                        Ok(true) => {
                            if let Err(e) = prefix.set_security_settings(&sec) {
                                eprintln!("macrun prefix init failed: {e}");
                                return ExitCode::FAILURE;
                            }
                        }
                        Ok(false) => {}
                        Err(e) => {
                            eprintln!("macrun prefix init failed: {e}");
                            return ExitCode::FAILURE;
                        }
                    }
                    println!("Initialized macrun prefix at {}", prefix.root.display());
                    println!(
                        "  macOS version:    {} ({}, Darwin {}, Build {})",
                        prof.product_version(),
                        prof.marketing_name,
                        prof.darwin_release,
                        prof.build_version
                    );
                    if let Some(vdir) = prefix.read_linked_version_dir() {
                        println!("  Linked runtime:   {}", vdir.display());
                    }
                    println!("  macOS root:       {}", prefix.macos_root().display());
                    println!("  Applications:     {}", prefix.applications_dir().display());
                    if prefix.has_wine_compat() {
                        println!("  Bottles/Lutris:   {}", prefix.launchers_dir().display());
                    } else {
                        println!("  Layout:           native macOS");
                    }
                    println!(
                        "  Security:         trust_certs={}, code_signing={}, keychain={}",
                        sec.trust_certs, sec.code_signing, sec.keychain
                    );
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("macrun prefix init failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "migrate" => match prefix.migrate_to_native() {
            Ok(()) => {
                println!(
                    "Migrated prefix {} to native macOS layout (macOS root: {})",
                    prefix.root.display(),
                    prefix.macos_root().display()
                );
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("macrun prefix migrate failed: {e}");
                ExitCode::FAILURE
            }
        }
        "set-security" | "security" => {
            let mut sec = prefix.read_security_settings();
            let changed = match apply_security_flags(
                &mut sec,
                trust_certs_flag.as_deref(),
                ca_bundle_flag.as_deref(),
                code_signing_flag.as_deref(),
                keychain_flag.as_deref(),
            ) {
                Ok(c) => c,
                Err(e) => {
                    eprintln!("macrun prefix set-security failed: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let has_sec_section = fs::read_to_string(prefix.root.join("macrun.toml"))
                .map(|t| t.contains("[security]"))
                .unwrap_or(false);
            if changed || !has_sec_section {
                if let Err(e) = prefix.set_security_settings(&sec) {
                    eprintln!("macrun prefix set-security failed: {e}");
                    return ExitCode::FAILURE;
                }
            }
            println!("Security settings for prefix {}:", prefix.root.display());
            print_security_summary(&prefix, &sec);
            ExitCode::SUCCESS
        }
        "set-version" => {
            let spec = macos_spec.or_else(|| positional.into_iter().next());
            let Some(spec) = spec else {
                eprintln!("usage: macrun prefix set-version [--prefix <dir>] <macos-version-or-preset>");
                return ExitCode::FAILURE;
            };
            let self_exe = match env::current_exe() {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("failed to locate current macrun binary: {e}");
                    return ExitCode::FAILURE;
                }
            };
            let env_v = match resolve_or_create_version_env(&spec, &self_exe) {
                Ok(e) => e,
                Err(e) => {
                    eprintln!("macrun prefix set-version failed: {e}");
                    return ExitCode::FAILURE;
                }
            };
            if !prefix.macos_root().is_dir() {
                if let Err(e) = prefix.init_with_version(Some(&env_v.root), None) {
                    eprintln!("macrun prefix set-version failed: {e}");
                    return ExitCode::FAILURE;
                }
            } else if let Err(e) = prefix.link_version(&env_v.root) {
                eprintln!("macrun prefix set-version failed: {e}");
                return ExitCode::FAILURE;
            }
            println!(
                "Prefix {} now linked to {} (macOS {} {}, Darwin {}, Build {})",
                prefix.root.display(),
                env_v.root.display(),
                env_v.profile.product_version(),
                env_v.profile.marketing_name,
                env_v.profile.darwin_release,
                env_v.profile.build_version,
            );
            ExitCode::SUCCESS
        }
        "mount" => {
            let action = positional.first().map(|s| s.as_str()).unwrap_or("list");
            let mut fs_cfg = prefix.read_filesystem_settings();
            match action {
                "list" | "ls" => {
                    println!("Filesystem mounts for prefix {}:", prefix.root.display());
                    print_filesystem_summary(&fs_cfg);
                    ExitCode::SUCCESS
                }
                "add" => {
                    if positional.len() < 3 {
                        eprintln!(
                            "usage: macrun prefix mount add [--prefix <dir>] <name> <host-path> [--ro|--rw]"
                        );
                        return ExitCode::FAILURE;
                    }
                    let name = &positional[1];
                    let host_path = &positional[2];
                    let read_only = ro_flag.unwrap_or(false);
                    if let Err(e) = fs_cfg.upsert_mount(MountEntry {
                        name: name.clone(),
                        host_path: host_path.clone(),
                        read_only,
                    }) {
                        eprintln!("macrun prefix mount add failed: {e}");
                        return ExitCode::FAILURE;
                    }
                    if let Err(e) = prefix.set_filesystem_settings(&fs_cfg) {
                        eprintln!("macrun prefix mount add failed: {e}");
                        return ExitCode::FAILURE;
                    }
                    print_filesystem_summary(&fs_cfg);
                    ExitCode::SUCCESS
                }
                "remove" | "rm" | "unmount" => {
                    let Some(name) = positional.get(1) else {
                        eprintln!("usage: macrun prefix mount remove [--prefix <dir>] <name>");
                        return ExitCode::FAILURE;
                    };
                    if !fs_cfg.remove_mount(name) {
                        eprintln!("mount '{name}' not found in prefix");
                        return ExitCode::FAILURE;
                    }
                    if let Err(e) = prefix.set_filesystem_settings(&fs_cfg) {
                        eprintln!("macrun prefix mount remove failed: {e}");
                        return ExitCode::FAILURE;
                    }
                    print_filesystem_summary(&fs_cfg);
                    ExitCode::SUCCESS
                }
                "user" => {
                    let host_home = source_flag
                        .or_else(|| env::var("HOME").ok())
                        .unwrap_or_else(|| "/tmp".to_string());
                    let read_only = ro_flag.unwrap_or(false);
                    if let Err(e) = fs_cfg.upsert_mount(MountEntry {
                        name: "Home".to_string(),
                        host_path: host_home,
                        read_only,
                    }) {
                        eprintln!("macrun prefix mount user failed: {e}");
                        return ExitCode::FAILURE;
                    }
                    if let Err(e) = prefix.set_filesystem_settings(&fs_cfg) {
                        eprintln!("macrun prefix mount user failed: {e}");
                        return ExitCode::FAILURE;
                    }
                    print_filesystem_summary(&fs_cfg);
                    ExitCode::SUCCESS
                }
                "host" => {
                    // Wine `Z:` equivalent at `/Volumes/Host` — defaults to read-only for safety
                    let read_only = ro_flag.unwrap_or(true);
                    if let Err(e) = fs_cfg.upsert_mount(MountEntry {
                        name: "Host".to_string(),
                        host_path: "/".to_string(),
                        read_only,
                    }) {
                        eprintln!("macrun prefix mount host failed: {e}");
                        return ExitCode::FAILURE;
                    }
                    if let Err(e) = prefix.set_filesystem_settings(&fs_cfg) {
                        eprintln!("macrun prefix mount host failed: {e}");
                        return ExitCode::FAILURE;
                    }
                    print_filesystem_summary(&fs_cfg);
                    ExitCode::SUCCESS
                }
                other => {
                    eprintln!("unknown mount action '{other}' (expected: list, add, remove, user, host)");
                    ExitCode::FAILURE
                }
            }
        }
        "set-user-dirs" | "user-dirs" => {
            let Some(mode_raw) = positional.first() else {
                eprintln!(
                    "usage: macrun prefix set-user-dirs [--prefix <dir>] <isolated|host|host-ro> [--home <dir|auto|active>]"
                );
                return ExitCode::FAILURE;
            };
            let Some(mode) = UserDirsMode::parse(mode_raw) else {
                eprintln!(
                    "invalid user-dirs mode '{mode_raw}' (expected: isolated, host, host-ro)"
                );
                return ExitCode::FAILURE;
            };
            let mut fs_cfg = prefix.read_filesystem_settings();
            fs_cfg.user_dirs = mode;
            if let Some(ref h) = home_flag {
                let trimmed = h.trim();
                if trimmed.is_empty()
                    || trimmed.eq_ignore_ascii_case("auto")
                    || trimmed.eq_ignore_ascii_case("none")
                {
                    fs_cfg.host_home = None;
                } else if trimmed.eq_ignore_ascii_case("active") {
                    fs_cfg.host_home = detect_active_host_home();
                } else if let Some(norm) = MountEntry::normalize_host_path(trimmed) {
                    fs_cfg.host_home = Some(norm);
                } else {
                    eprintln!("invalid --home path '{trimmed}' (must be an absolute path)");
                    return ExitCode::FAILURE;
                }
            }
            if let Err(e) = prefix.set_filesystem_settings(&fs_cfg) {
                eprintln!("macrun prefix set-user-dirs failed: {e}");
                return ExitCode::FAILURE;
            }
            print_filesystem_summary(&fs_cfg);
            ExitCode::SUCCESS
        }
        "set-user-dir" | "user-dir" => {
            if positional.len() < 2 {
                eprintln!(
                    "usage: macrun prefix set-user-dir [--prefix <dir>] <documents|desktop|downloads|pictures|movies|music|all> <isolated|host|host-ro|reset|/abs/path> [--ro|--rw]"
                );
                return ExitCode::FAILURE;
            }
            let target_raw = positional[0].trim();
            let val_raw = positional[1].trim();
            let mut fs_cfg = prefix.read_filesystem_settings();
            if target_raw.eq_ignore_ascii_case("all") {
                if val_raw.eq_ignore_ascii_case("reset") || val_raw.eq_ignore_ascii_case("default") {
                    fs_cfg.user_dir_overrides.clear();
                } else if let Some(mode) = UserDirsMode::parse(val_raw) {
                    fs_cfg.user_dirs = mode;
                    fs_cfg.user_dir_overrides.clear();
                    if mode != UserDirsMode::Isolated && fs_cfg.host_home.is_none() {
                        if let Some(active) = detect_active_host_home() {
                            fs_cfg.host_home = Some(active);
                        }
                    }
                } else if let Some(norm) = MountEntry::normalize_host_path(val_raw) {
                    fs_cfg.host_home = Some(norm);
                    fs_cfg.user_dirs = if ro_flag.unwrap_or(false) {
                        UserDirsMode::HostRo
                    } else {
                        UserDirsMode::Host
                    };
                    fs_cfg.user_dir_overrides.clear();
                } else {
                    eprintln!("invalid value '{val_raw}' (expected: isolated, host, host-ro, reset, or /abs/path)");
                    return ExitCode::FAILURE;
                }
            } else {
                let Some(dir) = UserDirKind::parse(target_raw) else {
                    eprintln!(
                        "invalid user dir '{target_raw}' (expected: documents, desktop, downloads, pictures, movies, music, or all)"
                    );
                    return ExitCode::FAILURE;
                };
                if val_raw.eq_ignore_ascii_case("reset") || val_raw.eq_ignore_ascii_case("default") {
                    fs_cfg.remove_user_dir_override(dir);
                } else if let Some(mode) = UserDirsMode::parse(val_raw) {
                    if mode != UserDirsMode::Isolated && fs_cfg.host_home.is_none() {
                        let env_ok = std::env::var("HOME")
                            .ok()
                            .is_some_and(|h| std::path::Path::new(&h).join(dir.macos_name()).is_dir());
                        if !env_ok {
                            fs_cfg.host_home = detect_active_host_home();
                        }
                    }
                    let _ = fs_cfg.upsert_user_dir_override(UserDirOverride {
                        dir,
                        mode,
                        host_path: None,
                    });
                } else if let Some(norm) = MountEntry::normalize_host_path(val_raw) {
                    let mode = if ro_flag.unwrap_or(false) {
                        UserDirsMode::HostRo
                    } else {
                        UserDirsMode::Host
                    };
                    let _ = fs_cfg.upsert_user_dir_override(UserDirOverride {
                        dir,
                        mode,
                        host_path: Some(norm),
                    });
                } else {
                    eprintln!("invalid value '{val_raw}' (expected: isolated, host, host-ro, reset, or /abs/path)");
                    return ExitCode::FAILURE;
                }
            }
            if let Err(e) = prefix.set_filesystem_settings(&fs_cfg) {
                eprintln!("macrun prefix set-user-dir failed: {e}");
                return ExitCode::FAILURE;
            }
            print_filesystem_summary(&fs_cfg);
            ExitCode::SUCCESS
        }
        "info" => {
            let prof = prefix.read_version_profile();
            let sec = prefix.read_security_settings();
            let fs_cfg = prefix.read_filesystem_settings();
            let linked = prefix.read_linked_version_dir();
            let app_count = prefix.sync_and_list_apps().map(|a| a.len()).unwrap_or(0);
            println!("macrun prefix: {}", prefix.root.display());
            println!("  Version ID:     {}", prof.id);
            println!(
                "  macOS version:  {} ({}, Build {})",
                prof.product_version(),
                prof.marketing_name,
                prof.build_version
            );
            println!("  Darwin kernel:  {}", prof.darwin_release);
            println!(
                "  Linked runtime: {}",
                linked
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "standalone (embedded)".to_string())
            );
            print_security_summary(&prefix, &sec);
            print_filesystem_summary(&fs_cfg);
            println!("  Apps installed: {app_count}");
            ExitCode::SUCCESS
        }
        "install-lib" => {
            let Some(src_arg) = positional.first() else {
                eprintln!("usage: macrun prefix install-lib [--prefix <dir>] [--dest <rel-dir>] <lib.dylib|dir|pkg|dmg|zip>");
                return ExitCode::FAILURE;
            };
            let src = PathBuf::from(src_arg);
            match darwin_prefix::install_runtime_libs(&prefix, &src, dest_flag.as_deref()) {
                Ok(installed) => {
                    println!(
                        "Installed {} Darwin Mach-O library item(s) into {}:",
                        installed.len(),
                        prefix.root.display()
                    );
                    for p in &installed {
                        println!("  + {}", p.display());
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("macrun prefix install-lib failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "list" => match prefix.sync_and_list_apps() {
            Ok(apps) => {
                println!(
                    "Installed macOS apps in {} ({}):",
                    prefix.root.display(),
                    apps.len()
                );
                for app in apps {
                    println!(
                        "  - {} ({})\n      bundle:   {}",
                        app.name,
                        app.bundle_id.as_deref().unwrap_or("unknown"),
                        app.bundle_path.display()
                    );
                    if let Some(ref exe) = app.shortcut_exe {
                        println!("      shortcut: {}", exe.display());
                    }
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("macrun prefix list failed: {e}");
                ExitCode::FAILURE
            }
        },
        _ => {
            usage();
            ExitCode::FAILURE
        }
    }
}

fn cmd_version(mut args: Vec<String>) -> ExitCode {
    if args.is_empty() {
        eprintln!(
            "usage: macrun version <presets|list|create|info|delete> [args...]"
        );
        return ExitCode::FAILURE;
    }
    let sub = args.remove(0);
    match sub.as_str() {
        "presets" => {
            println!("Built-in macOS version presets:");
            for p in MacOsVersionProfile::presets() {
                println!(
                    "  {:<12} macOS {:<8} ({:<8}) Build {:<8} Darwin {}",
                    p.id,
                    p.product_version(),
                    p.marketing_name,
                    p.build_version,
                    p.darwin_release
                );
            }
            ExitCode::SUCCESS
        }
        "list" => match MacOsVersionEnv::list(None) {
            Ok(envs) => {
                println!(
                    "Installed macOS version environments in {} ({}):",
                    default_versions_dir().display(),
                    envs.len()
                );
                for env_v in envs {
                    println!(
                        "  - {:<14} macOS {:<8} ({:<8}) Build {:<8} runner={}",
                        env_v.id,
                        env_v.profile.product_version(),
                        env_v.profile.marketing_name,
                        env_v.profile.build_version,
                        env_v.runner_name()
                    );
                }
                ExitCode::SUCCESS
            }
            Err(e) => {
                eprintln!("macrun version list failed: {e}");
                ExitCode::FAILURE
            }
        },
        "create" => {
            let mut spec: Option<String> = None;
            let mut os_override: Option<String> = None;
            let mut build_override: Option<String> = None;
            let mut darwin_override: Option<String> = None;
            let mut name_override: Option<String> = None;
            let mut do_integrate = false;

            let mut i = 0;
            while i < args.len() {
                match args[i].as_str() {
                    "--os" if i + 1 < args.len() => {
                        os_override = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--build" if i + 1 < args.len() => {
                        build_override = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--darwin" if i + 1 < args.len() => {
                        darwin_override = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--name" if i + 1 < args.len() => {
                        name_override = Some(args[i + 1].clone());
                        i += 2;
                    }
                    "--integrate" => {
                        do_integrate = true;
                        i += 1;
                    }
                    other => {
                        spec = Some(other.to_string());
                        i += 1;
                    }
                }
            }

            let Some(spec) = spec else {
                eprintln!(
                    "usage: macrun version create <name-or-preset> [--os M.m.p] [--build B] [--darwin D] [--name Name] [--integrate]"
                );
                return ExitCode::FAILURE;
            };

            let mut profile = resolve_profile_spec(&spec).unwrap_or_else(|| {
                let mut p = MacOsVersionProfile::default();
                p.id = canonical_version_id(&spec);
                p
            });
            if MacOsVersionProfile::from_preset(&spec).is_none()
                && MacOsVersionProfile::parse_semver(&spec).is_none()
            {
                profile.id = canonical_version_id(&spec);
            }
            if let Some(ref os_str) = os_override {
                if let Some((maj, min, pat)) = MacOsVersionProfile::parse_semver(os_str) {
                    if MacOsVersionProfile::from_preset(&spec).is_none() {
                        if let Some(base) = MacOsVersionProfile::from_preset(&maj.to_string()) {
                            profile.marketing_name = base.marketing_name;
                            profile.build_version = base.build_version;
                            profile.darwin_release = base.darwin_release;
                            profile.xnu_version = base.xnu_version;
                        }
                    }
                    profile.major = maj;
                    profile.minor = min;
                    profile.patch = pat;
                } else {
                    eprintln!("invalid --os version '{os_str}' (expected M.m.p)");
                    return ExitCode::FAILURE;
                }
            }
            if let Some(b) = build_override {
                profile.build_version = b;
            }
            if let Some(d) = darwin_override {
                profile.darwin_release = d;
            }
            if let Some(n) = name_override {
                profile.marketing_name = n;
            }

            let self_exe = match env::current_exe() {
                Ok(p) => p,
                Err(e) => {
                    eprintln!("failed to locate current macrun binary: {e}");
                    return ExitCode::FAILURE;
                }
            };

            match MacOsVersionEnv::create(profile, &self_exe, None) {
                Ok(env_v) => {
                    println!("Created macOS version environment '{}':", env_v.id);
                    println!("  Location:         {}", env_v.root.display());
                    println!(
                        "  OS Identity:      macOS {} ({}, Darwin {}, Build {})",
                        env_v.profile.product_version(),
                        env_v.profile.marketing_name,
                        env_v.profile.darwin_release,
                        env_v.profile.build_version
                    );
                    println!(
                        "  Abstract libs:    {} frameworks + {} /usr/lib dylibs",
                        ABSTRACT_FRAMEWORKS.len(),
                        ABSTRACT_USR_LIBS.len()
                    );
                    println!(
                        "  Use with prefix:  macrun prefix init --prefix <dir> --macos {}",
                        env_v.id
                    );
                    if do_integrate {
                        let runner_name = env_v.runner_name();
                        for (label, parent) in detect_runner_parents() {
                            let target = parent.join(&runner_name);
                            match install_versioned_runner_at(
                                &env_v.runtime_bin(),
                                &target,
                                &runner_name,
                                Some(&env_v.profile),
                            ) {
                                Ok(()) => println!(
                                    "  Integrated {runner_name} for {label}: {}",
                                    target.display()
                                ),
                                Err(e) => eprintln!("  Failed integrating for {label}: {e}"),
                            }
                        }
                    }
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("macrun version create failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        "info" => {
            let Some(id) = args.first() else {
                eprintln!("usage: macrun version info <id>");
                return ExitCode::FAILURE;
            };
            let Some(env_v) = MacOsVersionEnv::resolve(id, None) else {
                eprintln!("macOS version environment '{id}' not found");
                return ExitCode::FAILURE;
            };
            println!("macOS Version Environment: {}", env_v.id);
            println!("  Root:             {}", env_v.root.display());
            println!("  Runtime bin:      {}", env_v.runtime_bin().display());
            println!(
                "  macOS version:    {} ({})",
                env_v.profile.product_version(),
                env_v.profile.marketing_name
            );
            println!("  Build version:    {}", env_v.profile.build_version);
            println!("  Darwin release:   {}", env_v.profile.darwin_release);
            println!("  XNU release:      {}", env_v.profile.xnu_version);
            println!("  Runner name:      {}", env_v.runner_name());
            println!(
                "  Abstract libs:    {} frameworks, {} /usr/lib dylibs",
                ABSTRACT_FRAMEWORKS.len(),
                ABSTRACT_USR_LIBS.len()
            );
            ExitCode::SUCCESS
        }
        "delete" => {
            let Some(id) = args.first() else {
                eprintln!("usage: macrun version delete <id>");
                return ExitCode::FAILURE;
            };
            match MacOsVersionEnv::delete(id, None) {
                Ok(()) => {
                    println!("Deleted macOS version environment '{id}'.");
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("macrun version delete failed: {e}");
                    ExitCode::FAILURE
                }
            }
        }
        _ => {
            eprintln!("unknown `macrun version` subcommand '{sub}'");
            ExitCode::FAILURE
        }
    }
}

fn cmd_install(args: Vec<String>) -> ExitCode {
    let mut explicit_prefix: Option<PathBuf> = None;
    let mut opts = InstallOptions::default();
    let mut source: Option<String> = None;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--prefix" if i + 1 < args.len() => {
                explicit_prefix = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--skip" if i + 1 < args.len() => {
                opts.skip_patterns.push(args[i + 1].clone());
                i += 2;
            }
            "--verbose" | "-v" => {
                opts.verbose = true;
                i += 1;
            }
            other => {
                source = Some(other.to_string());
                i += 1;
            }
        }
    }

    let Some(raw_src) = source else {
        usage();
        return ExitCode::FAILURE;
    };
    let prefix = PrefixLayout::resolve(explicit_prefix.as_deref());
    let src = prefix.translate_wine_path(&raw_src);

    match install_package(&prefix, &src, &opts) {
        Ok(report) => {
            println!(
                "Installed into prefix: {}",
                report.prefix_root.display()
            );
            println!("  Packages extracted: {}", report.installed_packages.len());
            println!("  Apps discovered:    {}", report.installed_apps.len());
            for app in &report.installed_apps {
                println!(
                    "    * {}\n      .app:     {}",
                    app.name,
                    app.bundle_path.display()
                );
                if let Some(ref exe) = app.shortcut_exe {
                    println!("      shortcut: {}", exe.display());
                }
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("macrun install error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn cmd_integrate(args: Vec<String>) -> ExitCode {
    let self_exe = match env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("failed to locate current macrun binary: {e}");
            return ExitCode::FAILURE;
        }
    };

    let mut explicit_target: Option<PathBuf> = None;
    let mut version_spec: Option<String> = None;
    let mut all_versions = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--target" if i + 1 < args.len() => {
                explicit_target = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--version" if i + 1 < args.len() => {
                version_spec = Some(args[i + 1].clone());
                i += 2;
            }
            "--all-versions" => {
                all_versions = true;
                i += 1;
            }
            _ => i += 1,
        }
    }

    if let Some(ref spec) = version_spec {
        let env_v = match resolve_or_create_version_env(spec, &self_exe) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("macrun integrate failed: {e}");
                return ExitCode::FAILURE;
            }
        };
        let runner_name = env_v.runner_name();
        let targets: Vec<(&'static str, PathBuf)> = if let Some(t) = explicit_target {
            vec![("Custom target", t)]
        } else {
            detect_runner_parents()
                .into_iter()
                .map(|(l, p)| (l, p.join(&runner_name)))
                .collect()
        };
        if targets.is_empty() {
            eprintln!("No Bottles or Lutris runner directories were auto-detected.");
            return ExitCode::FAILURE;
        }
        let mut ok_count = 0usize;
        for (label, dir) in targets {
            match install_versioned_runner_at(
                &env_v.runtime_bin(),
                &dir,
                &runner_name,
                Some(&env_v.profile),
            ) {
                Ok(()) => {
                    println!(
                        "Installed runner '{runner_name}' (macOS {} {}) for {label}:",
                        env_v.profile.product_version(),
                        env_v.profile.marketing_name
                    );
                    println!("  {}", dir.display());
                    ok_count += 1;
                }
                Err(e) => eprintln!("Failed installing runner for {label} ({}): {e}", dir.display()),
            }
        }
        return if ok_count > 0 {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    let targets: Vec<(&'static str, PathBuf)> = if let Some(t) = explicit_target {
        vec![("Custom target", t)]
    } else {
        detect_runner_targets()
    };

    if targets.is_empty() {
        eprintln!(
            "No Bottles or Lutris runner directories were auto-detected.\n\
             Specify one manually with: macrun integrate --target <dir>/{RUNNER_NAME}"
        );
        return ExitCode::FAILURE;
    }

    let mut ok_count = 0usize;
    for (label, dir) in targets {
        match install_runner_at(&self_exe, &dir) {
            Ok(()) => {
                println!("Installed runner '{RUNNER_NAME}' for {label}:");
                println!("  {}", dir.display());
                ok_count += 1;
            }
            Err(e) => {
                eprintln!("Failed installing runner for {label} ({}): {e}", dir.display());
            }
        }
    }

    if all_versions {
        if let Ok(envs) = MacOsVersionEnv::list(None) {
            let parents = detect_runner_parents();
            for env_v in envs {
                let rname = env_v.runner_name();
                for (label, parent) in &parents {
                    let dir = parent.join(&rname);
                    match install_versioned_runner_at(
                        &env_v.runtime_bin(),
                        &dir,
                        &rname,
                        Some(&env_v.profile),
                    ) {
                        Ok(()) => {
                            println!(
                                "Installed runner '{rname}' (macOS {} {}) for {label}:\n  {}",
                                env_v.profile.product_version(),
                                env_v.profile.marketing_name,
                                dir.display()
                            );
                            ok_count += 1;
                        }
                        Err(e) => eprintln!("Failed installing {rname} for {label}: {e}"),
                    }
                }
            }
        }
    }

    if ok_count > 0 {
        println!("\nNext steps:");
        println!("  Bottles: Create a Custom Bottle -> select Runner '{RUNNER_NAME}' -> click 'Run Executable' on any .zip/.dmg/.pkg/.app!");
        println!("  Lutris:  Add Game -> Wine runner -> select version '{RUNNER_NAME}' -> point Executable to a .zip/.dmg/.pkg or drive_c/macrun-apps/*.macrun.exe!");
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

fn cmd_lutris_yaml(args: Vec<String>) -> ExitCode {
    if args.len() < 2 {
        eprintln!("usage: macrun lutris-yaml <app-name> <slug> [installer-hint]");
        return ExitCode::FAILURE;
    }
    let hint = args.get(2).map(|s| s.as_str()).unwrap_or("*.zip / *.dmg / *.pkg");
    print!("{}", generate_lutris_installer_yaml(&args[0], &args[1], hint));
    ExitCode::SUCCESS
}

fn cmd_inspect(args: Vec<String>) -> ExitCode {
    let mut explicit_prefix: Option<PathBuf> = None;
    let mut target_arg: Option<String> = None;
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--prefix" && i + 1 < args.len() {
            explicit_prefix = Some(PathBuf::from(&args[i + 1]));
            i += 2;
        } else {
            target_arg = Some(args[i].clone());
            i += 1;
        }
    }
    let Some(raw) = target_arg else {
        usage();
        return ExitCode::FAILURE;
    };

    let prefix = PrefixLayout::resolve(explicit_prefix.as_deref());
    let target = match resolve_target_binary(&prefix, &raw) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    };
    let data = match fs::read(&target) {
        Ok(d) => d,
        Err(e) => {
            eprintln!("error reading {}: {e}", target.display());
            return ExitCode::FAILURE;
        }
    };
    let container = match BinaryContainer::parse(&data) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error parsing {}: {e}", target.display());
            return ExitCode::FAILURE;
        }
    };

    println!("Target: {}", target.display());
    match &container {
        BinaryContainer::Thin(_) => println!("Container: Thin Mach-O"),
        BinaryContainer::Fat(arches, _) => {
            let names: Vec<_> = arches.iter().map(|a| cpu_type_name(a.cpu_type)).collect();
            println!("Container: Universal/Fat Mach-O ({})", names.join(", "));
        }
    }

    let preferred = if container.architectures().contains(&CPU_TYPE_X86_64) {
        CPU_TYPE_X86_64
    } else if let Some(&first) = container.architectures().first() {
        first
    } else {
        eprintln!("error: no architectures found");
        return ExitCode::FAILURE;
    };

    let slice = match container.slice_for_cpu(preferred) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("error extracting slice: {e}");
            return ExitCode::FAILURE;
        }
    };
    let macho = match MachO::parse(slice) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("error parsing Mach-O: {e}");
            return ExitCode::FAILURE;
        }
    };

    println!(
        "Header: {} | {} | PIE={} | {} load commands",
        cpu_type_name(macho.header.cpu_type),
        filetype_name(macho.header.filetype),
        (macho.header.flags & MH_PIE) != 0,
        macho.header.ncmds
    );
    if let Some(ep) = macho.entry_point {
        match ep {
            EntryPoint::Main { entryoff, stacksize } => {
                println!("Entry:  LC_MAIN (offset=0x{entryoff:x}, stacksize=0x{stacksize:x})");
            }
            EntryPoint::UnixThread { pc } => {
                println!("Entry:  LC_UNIXTHREAD (pc=0x{pc:x})");
            }
        }
    }
    if let Some(ref bv) = macho.build_version {
        println!(
            "Build:  platform={} minos={}.{}.{} sdk={}.{}.{}",
            bv.platform,
            (bv.minos >> 16) & 0xffff,
            (bv.minos >> 8) & 0xff,
            bv.minos & 0xff,
            (bv.sdk >> 16) & 0xffff,
            (bv.sdk >> 8) & 0xff,
            bv.sdk & 0xff,
        );
    }

    println!("\nSegments ({}):", macho.segments.len());
    for seg in &macho.segments {
        println!(
            "  {:<14} vm=0x{:012x}..0x{:012x} file=0x{:x}+0x{:x} prot={}{}{}",
            seg.segname,
            seg.vmaddr,
            seg.vmaddr + seg.vmsize,
            seg.fileoff,
            seg.filesize,
            if (seg.initprot & 1) != 0 { 'r' } else { '-' },
            if (seg.initprot & 2) != 0 { 'w' } else { '-' },
            if (seg.initprot & 4) != 0 { 'x' } else { '-' },
        );
    }

    let macos_root = prefix.macos_root();
    let prefix_opt = if macos_root.is_dir() {
        Some(macos_root.as_path())
    } else {
        None
    };

    println!("\nLinked Dylibs ({}):", macho.dylibs.len());
    for d in &macho.dylibs {
        let tag = if is_system_dylib(&d.name) {
            if darwin_dyld::resolve_prefix_system_macho(&d.name, prefix_opt).is_some() {
                "prefix/macho"
            } else {
                "system/thunked"
            }
        } else {
            "external"
        };
        println!("  [{tag}] {}", d.name);
    }

    let resolver = LibSystemResolver::new();

    match audit_transitive_symbols(&target, preferred, &resolver, prefix_opt) {
        Ok(audit) => {
            println!(
                "\nTransitive Dependency Audit ({} bundled dylibs resolved):",
                audit.bundled_dylibs.len()
            );
            for d in &audit.bundled_dylibs {
                println!("  [bundled] {}", d.file_name().unwrap_or_default().to_string_lossy());
            }
            if !audit.missing_dylibs.is_empty() {
                println!("  Missing external dylibs:");
                for m in &audit.missing_dylibs {
                    println!("    - {m}");
                }
            }
            let resolved_total = audit.resolved_by_bundled + audit.resolved_by_thunks;
            let unresolved_total = audit.total_imports.saturating_sub(resolved_total);
            println!(
                "\nSymbol Compatibility: {}/{} resolved ({} bundled dylibs, {} native thunks, {} remaining)",
                resolved_total,
                audit.total_imports,
                audit.resolved_by_bundled,
                audit.resolved_by_thunks,
                unresolved_total,
            );
            if !audit.unresolved_by_dylib.is_empty() {
                let mut groups: Vec<_> = audit.unresolved_by_dylib.iter().collect();
                groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
                println!("  Unresolved symbols by framework/dylib:");
                let show_all = std::env::var_os("MACRUN_INSPECT_ALL").is_some();
                for (dylib, syms) in groups {
                    if show_all {
                        println!("    {:>4}  {}", syms.len(), dylib);
                        for sym in syms {
                            println!("          {sym}");
                        }
                    } else {
                        let preview: Vec<_> = syms.iter().take(5).map(|s| s.as_str()).collect();
                        println!("    {:>4}  {}  (e.g. {})", syms.len(), dylib, preview.join(", "));
                    }
                }
            }
        }
        Err(_) => {
            let imported = macho.imported_symbols();
            let mut resolved_cnt = 0usize;
            for sym in &imported {
                if resolver.resolve(None, sym).is_some() {
                    resolved_cnt += 1;
                }
            }
            println!(
                "\nSymbol Compatibility: {}/{} imported symbols resolved by native libSystem thunks",
                resolved_cnt,
                imported.len()
            );
        }
    }

    ExitCode::SUCCESS
}

fn cmd_run(mut args: Vec<String>) -> ExitCode {
    let mut trace_syscalls = env::var("MACRUN_TRACE_SYSCALLS").is_ok();
    let mut verbose = false;
    let mut explicit_prefix: Option<PathBuf> = None;
    let mut explicit_macos: Option<String> = None;
    let mut monitor_mode = false;
    let mut timeout_secs: Option<u64> = None;
    let mut out_file: Option<PathBuf> = None;
    let mut json_mode = false;

    while !args.is_empty() {
        match args[0].as_str() {
            "--trace-syscalls" => {
                trace_syscalls = true;
                args.remove(0);
            }
            "--verbose" | "-v" => {
                verbose = true;
                args.remove(0);
            }
            "--prefix" if args.len() >= 2 => {
                args.remove(0);
                explicit_prefix = Some(PathBuf::from(args.remove(0)));
            }
            "--macos" if args.len() >= 2 => {
                args.remove(0);
                explicit_macos = Some(args.remove(0));
            }
            "--monitor" => {
                monitor_mode = true;
                args.remove(0);
            }
            "--timeout" if args.len() >= 2 => {
                args.remove(0);
                let raw = args.remove(0);
                match raw.parse::<u64>() {
                    Ok(v) => timeout_secs = Some(v),
                    Err(_) => {
                        eprintln!("macrun run: invalid --timeout value '{raw}'");
                        return ExitCode::FAILURE;
                    }
                }
            }
            "--out" if args.len() >= 2 => {
                args.remove(0);
                out_file = Some(PathBuf::from(args.remove(0)));
            }
            "--json" => {
                json_mode = true;
                args.remove(0);
            }
            "--" => {
                args.remove(0);
                break;
            }
            _ => break,
        }
    }

    if args.is_empty() {
        usage();
        return ExitCode::FAILURE;
    }

    if monitor_mode {
        let target = args.remove(0);
        return monitor::run_monitored_session(monitor::MonitorOptions {
            explicit_prefix,
            macos_spec: explicit_macos,
            target,
            target_args: args,
            timeout_secs,
            out_file,
            json_mode,
            trace_syscalls,
            verbose,
        });
    }

    darwin_sys::set_syscall_tracing(trace_syscalls);

    let prefix = PrefixLayout::resolve(explicit_prefix.as_deref());
    let macos_root = prefix.macos_root();
    if macos_root.is_dir() {
        darwin_prefix::ensure_compat_fonts(&macos_root);
        darwin_sys::vfs::set_prefix_macos_root(macos_root.to_str());
    }

    let active_profile = if let Some(ref spec) = explicit_macos {
        match resolve_profile_spec(spec) {
            Some(p) => p,
            None => {
                eprintln!("macrun: unknown --macos version '{spec}'");
                return ExitCode::FAILURE;
            }
        }
    } else if prefix.root.join("macrun.toml").is_file() {
        prefix.read_version_profile()
    } else if let Ok(env_spec) = env::var("MACRUN_MACOS_VERSION") {
        resolve_profile_spec(&env_spec).unwrap_or_default()
    } else {
        MacOsVersionProfile::default()
    };
    set_active_os_version(active_profile.clone());

    let mut active_security = prefix.read_security_settings();
    active_security.apply_env_overrides();
    set_active_security_settings(active_security.clone());

    let persisted_fs = prefix.read_filesystem_settings();
    if macos_root.is_dir() {
        let _ = prefix.sync_volume_mounts(&persisted_fs);
    }
    let mut active_fs = persisted_fs;
    active_fs.apply_env_overrides();
    set_filesystem_settings(&active_fs);

    let prefix_backend = prefix.read_display_backend();
    darwin_gui::x11_backend::set_default_backend_preference(match prefix_backend {
        darwin_prefix::DisplayBackendMode::Auto => darwin_gui::x11_backend::BackendPreference::Auto,
        darwin_prefix::DisplayBackendMode::Wayland => darwin_gui::x11_backend::BackendPreference::Wayland,
        darwin_prefix::DisplayBackendMode::X11 => darwin_gui::x11_backend::BackendPreference::X11,
    });

    if verbose {
        eprintln!(
            "[macrun] graphics: backend={}",
            prefix_backend
        );
        eprintln!(
            "[macrun] os=macOS {} {} (Darwin {}, Build {})",
            active_profile.product_version(),
            active_profile.marketing_name,
            active_profile.darwin_release,
            active_profile.build_version
        );
        eprintln!(
            "[macrun] security: trust_certs={} code_signing={} keychain={}",
            active_security.trust_certs, active_security.code_signing, active_security.keychain
        );
        eprintln!(
            "[macrun] filesystem: user_dirs={} mounts={}",
            active_fs.user_dirs,
            active_fs.mounts.len()
        );
    }

    let target = match resolve_target_binary(&prefix, &args[0]) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("macrun: {e}");
            return ExitCode::FAILURE;
        }
    };

    let raw_bytes = match fs::read(&target) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("macrun: failed to read {}: {e}", target.display());
            return ExitCode::FAILURE;
        }
    };
    let container = match BinaryContainer::parse(&raw_bytes) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("macrun: failed to parse {}: {e}", target.display());
            return ExitCode::FAILURE;
        }
    };
    let arches = container.architectures();

    let (cpu_type, backend): (u32, Box<dyn ExecutionBackend>) =
        if arches.contains(&CPU_TYPE_X86_64) {
            #[cfg(target_arch = "x86_64")]
            {
                (CPU_TYPE_X86_64, Box::new(X86_64NativeBackend))
            }
            #[cfg(not(target_arch = "x86_64"))]
            {
                eprintln!("macrun: x86_64 Mach-O execution requires an x86_64 host");
                return ExitCode::FAILURE;
            }
        } else if arches.contains(&CPU_TYPE_ARM64) {
            (CPU_TYPE_ARM64, Box::new(Arm64Backend))
        } else {
            eprintln!("macrun: unsupported architecture(s): {arches:?}");
            return ExitCode::FAILURE;
        };

    let slice = match container.slice_for_cpu(cpu_type) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("macrun: {e}");
            return ExitCode::FAILURE;
        }
    };
    let macho = match MachO::parse(slice) {
        Ok(m) => m,
        Err(e) => {
            eprintln!("macrun: {e}");
            return ExitCode::FAILURE;
        }
    };
    let is_unixthread = matches!(macho.entry_point, Some(EntryPoint::UnixThread { .. }));

    let resolver = Arc::new(LibSystemResolver::new());
    let prefix_opt = if macos_root.is_dir() {
        Some(macos_root.as_path())
    } else {
        None
    };
    let loaded = match load_macho_process_with_prefix(&target, cpu_type, resolver.as_ref(), prefix_opt) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("macrun: load error: {e}");
            return ExitCode::FAILURE;
        }
    };

    if verbose {
        eprintln!(
            "[macrun] backend={} base=0x{:x} slide=0x{:x} entry={:?} dylibs={}",
            backend.name(),
            loaded.main_image.base_addr,
            loaded.main_image.slide,
            loaded.main_image.entry_addr.map(|a| format!("0x{a:x}")),
            loaded.dylibs.len()
        );
        if !loaded.main_image.unresolved_symbols.is_empty() {
            eprintln!(
                "[macrun] warning: {} unresolved symbol(s) in main image stubbed",
                loaded.main_image.unresolved_symbols.len(),
            );
        }
    }

    #[cfg(target_arch = "x86_64")]
    let on_exec_added: Option<fn(&[darwin_dyld::ExecRange])> = Some(append_guest_ranges);
    #[cfg(not(target_arch = "x86_64"))]
    let on_exec_added: Option<fn(&[darwin_dyld::ExecRange])> = None;

    let (main_base, exec_ranges, init_funcs, entry_addr, main_path) = init_runtime(
        loaded,
        cpu_type,
        macho.rpaths.clone(),
        prefix_opt.map(|p| p.to_path_buf()),
        resolver,
        on_exec_added,
        Some(darwin_libs::objc::register_objc_categories),
    );

    let plan = LaunchPlan {
        main_path,
        main_base,
        entry_addr,
        exec_ranges,
        init_funcs,
        is_unixthread,
    };

    let mut guest_argv = Vec::with_capacity(args.len());
    guest_argv.push(target.to_string_lossy().into_owned());
    guest_argv.extend(args.into_iter().skip(1));

    // Ensure MACRUN_CRASH_DIR defaults to <prefix>/crashes (or default_crash_dir(None)) and is
    // exported to both host env and guest_env so spawned child processes (e.g. QtWebEngineProcess)
    // write crash reports into the active crash directory.
    let crash_dir_unset = env::var("MACRUN_CRASH_DIR")
        .map(|s| s.trim().is_empty())
        .unwrap_or(true);
    if crash_dir_unset {
        let crash_dir = if prefix_opt.is_some() || explicit_prefix.is_some() {
            darwin_dyld::crash::default_crash_dir(Some(&prefix.root))
        } else {
            darwin_dyld::crash::default_crash_dir(None)
        };
        let _ = fs::create_dir_all(&crash_dir);
        unsafe {
            env::set_var("MACRUN_CRASH_DIR", crash_dir.as_os_str());
        }
    }

    let guest_env: Vec<String> = if prefix_opt.is_some() {
        let mut envs: Vec<String> = env::vars()
            .filter(|(k, _)| !matches!(k.as_str(), "HOME" | "TMPDIR" | "USER" | "LOGNAME"))
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        envs.push("HOME=/Users/user".to_string());
        envs.push("TMPDIR=/private/tmp/".to_string());
        envs.push("USER=user".to_string());
        envs.push("LOGNAME=user".to_string());
        envs
    } else {
        env::vars().map(|(k, v)| format!("{k}={v}")).collect()
    };

    match backend.run(&plan, &guest_argv, &guest_env) {
        Ok(code) => ExitCode::from((code & 0xff) as u8),
        Err(e) => {
            eprintln!("macrun: execution error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn cmd_settings(args: Vec<String>) -> ExitCode {
    let mut explicit_prefix: Option<PathBuf> = None;
    let mut json_mode = false;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--prefix" if i + 1 < args.len() => {
                explicit_prefix = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--json" => {
                json_mode = true;
                i += 1;
            }
            other => {
                eprintln!("unknown settings option: {other}");
                usage();
                return ExitCode::FAILURE;
            }
        }
    }

    let prefix = PrefixLayout::resolve(explicit_prefix.as_deref());
    let prof = prefix.read_version_profile();
    let linked = prefix.read_linked_version_dir();
    let sec = prefix.read_security_settings();
    let custom_cert_count = count_custom_certs(&prefix.custom_certs_dir());
    let fs_cfg = prefix.read_filesystem_settings();
    let apps = prefix.sync_and_list_apps().unwrap_or_default();
    let layout_kind = if prefix.is_legacy_nested() {
        "legacy-nested"
    } else {
        "native-macos"
    };
    let wine_compat = prefix.has_wine_compat();
    let fw_dir = prefix.library_dir().join("Frameworks");
    let mut frameworks = Vec::new();
    if let Ok(rd) = fs::read_dir(&fw_dir) {
        for entry in rd.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".framework") {
                frameworks.push(name);
            }
        }
        frameworks.sort();
    }

    let resolver = LibSystemResolver::new();
    #[cfg(target_arch = "x86_64")]
    let sud_ok = check_sud_support().is_ok();
    #[cfg(not(target_arch = "x86_64"))]
    let sud_ok = false;

    if json_mode {
        let linked_json = linked
            .as_ref()
            .map(|p| json_escape(&p.display().to_string()))
            .unwrap_or_else(|| "null".to_string());
        let ca_bundle_json = sec
            .ca_bundle
            .as_deref()
            .map(json_escape)
            .unwrap_or_else(|| "null".to_string());
        let host_home_json = fs_cfg
            .effective_host_home()
            .as_deref()
            .map(json_escape)
            .unwrap_or_else(|| "null".to_string());
        let mounts_json: Vec<String> = fs_cfg
            .mounts
            .iter()
            .map(|m| {
                format!(
                    "{{\"name\":{},\"virtual_path\":{},\"host_path\":{},\"read_only\":{}}}",
                    json_escape(&m.name),
                    json_escape(&m.virtual_path()),
                    json_escape(&m.host_path),
                    m.read_only
                )
            })
            .collect();
        let resolved_dirs_json: Vec<String> = fs_cfg
            .resolved_user_dirs()
            .iter()
            .map(|(k, mode, path_opt)| {
                let p_json = path_opt
                    .as_deref()
                    .map(json_escape)
                    .unwrap_or_else(|| "null".to_string());
                let overridden = fs_cfg.user_dir_overrides.iter().any(|o| o.dir == *k);
                format!(
                    "{{\"dir\":{},\"virtual_path\":{},\"mode\":{},\"host_path\":{},\"overridden\":{}}}",
                    json_escape(k.key()),
                    json_escape(k.virtual_path()),
                    json_escape(mode.as_str()),
                    p_json,
                    overridden
                )
            })
            .collect();
        let apps_json: Vec<String> = apps
            .iter()
            .map(|a| {
                let bid = a
                    .bundle_id
                    .as_deref()
                    .map(json_escape)
                    .unwrap_or_else(|| "null".to_string());
                format!(
                    "{{\"name\":{},\"bundle_id\":{},\"bundle_path\":{}}}",
                    json_escape(&a.name),
                    bid,
                    json_escape(&a.bundle_path.display().to_string())
                )
            })
            .collect();
        let fws_json: Vec<String> = frameworks.iter().map(|f| json_escape(f)).collect();

        println!(
            "{{\n\
             \x20 \"prefix_root\": {},\n\
             \x20 \"macos_root\": {},\n\
             \x20 \"layout\": {},\n\
             \x20 \"wine_compat\": {},\n\
             \x20 \"about\": {{\n\
             \x20   \"product_version\": {},\n\
             \x20   \"marketing_name\": {},\n\
             \x20   \"darwin_release\": {},\n\
             \x20   \"build_version\": {},\n\
             \x20   \"linked_version_dir\": {}\n\
             \x20 }},\n\
             \x20 \"storage\": {{\n\
             \x20   \"user_dirs\": {},\n\
             \x20   \"host_home\": {},\n\
             \x20   \"user_dir_overrides\": [{}],\n\
             \x20   \"mounts\": [{}]\n\
             \x20 }},\n\
             \x20 \"security\": {{\n\
             \x20   \"trust_certs\": {},\n\
             \x20   \"ca_bundle\": {},\n\
             \x20   \"code_signing\": {},\n\
             \x20   \"keychain\": {},\n\
             \x20   \"custom_cert_count\": {}\n\
             \x20 }},\n\
             \x20 \"applications\": [{}],\n\
             \x20 \"frameworks\": [{}],\n\
             \x20 \"runtime\": {{\n\
             \x20   \"arch\": {},\n\
             \x20   \"os\": {},\n\
             \x20   \"sud_supported\": {},\n\
             \x20   \"native_thunks\": {},\n\
             \x20   \"host_libz\": {},\n\
             \x20   \"host_libcxx\": {}\n\
             \x20 }}\n\
             }}",
            json_escape(&prefix.root.display().to_string()),
            json_escape(&prefix.macos_root().display().to_string()),
            json_escape(layout_kind),
            wine_compat,
            json_escape(&prof.product_version()),
            json_escape(&prof.marketing_name),
            json_escape(&prof.darwin_release),
            json_escape(&prof.build_version),
            linked_json,
            json_escape(&fs_cfg.user_dirs.to_string()),
            host_home_json,
            resolved_dirs_json.join(", "),
            mounts_json.join(", "),
            json_escape(&sec.trust_certs.to_string()),
            ca_bundle_json,
            json_escape(&sec.code_signing.to_string()),
            json_escape(&sec.keychain.to_string()),
            custom_cert_count,
            apps_json.join(", "),
            fws_json.join(", "),
            json_escape(env::consts::ARCH),
            json_escape(env::consts::OS),
            sud_ok,
            resolver.symbol_count(),
            resolver.has_host_libz(),
            resolver.has_host_libcxx(),
        );
        return ExitCode::SUCCESS;
    }

    println!("macrun System Settings ({})", prefix.root.display());
    println!("\nGeneral -> About");
    println!(
        "  macOS:          {} {} (Build {}, Darwin {})",
        prof.marketing_name,
        prof.product_version(),
        prof.build_version,
        prof.darwin_release
    );
    println!("  macOS Root:     {}", prefix.macos_root().display());
    println!(
        "  Layout:         {}{}",
        layout_kind,
        if wine_compat { " + wine-compat" } else { "" }
    );
    println!(
        "  Linked Runtime: {}",
        linked
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "standalone (embedded)".to_string())
    );

    println!("\nStorage & Volumes");
    print_filesystem_summary(&fs_cfg);

    println!("\nPrivacy & Security");
    print_security_summary(&prefix, &sec);

    println!("\nApplications ({})", apps.len());
    if apps.is_empty() {
        println!("  (none installed in {})", prefix.applications_dir().display());
    } else {
        for app in &apps {
            println!(
                "  - {} ({}) -> {}",
                app.name,
                app.bundle_id.as_deref().unwrap_or("unknown"),
                app.bundle_path.display()
            );
        }
    }

    println!("\nRuntime & Frameworks");
    println!(
        "  Host:           {}/{} (SUD: {}, libz: {}, libc++: {})",
        env::consts::ARCH,
        env::consts::OS,
        if sud_ok { "OK" } else { "unavailable" },
        if resolver.has_host_libz() { "OK" } else { "missing" },
        if resolver.has_host_libcxx() { "OK" } else { "missing" }
    );
    println!("  Native Thunks:  {} registered", resolver.symbol_count());
    if frameworks.is_empty() {
        println!("  3P Frameworks:  (none in /Library/Frameworks)");
    } else {
        println!("  3P Frameworks:  {}", frameworks.join(", "));
    }

    ExitCode::SUCCESS
}

fn cmd_ui(args: Vec<String>) -> ExitCode {
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("macrun-ui"));
        }
    }
    candidates.push(PathBuf::from("macrun-ui"));

    let program = candidates
        .iter()
        .find(|p| p.is_file())
        .cloned()
        .unwrap_or_else(|| PathBuf::from("macrun-ui"));

    match std::process::Command::new(&program).args(&args).status() {
        Ok(st) => ExitCode::from(st.code().unwrap_or(1) as u8),
        Err(e) => {
            eprintln!(
                "macrun ui: failed to launch {}: {e}\nHint: build the Rune desktop UI with `cargo build --release -p macrun-ui`.",
                program.display()
            );
            ExitCode::FAILURE
        }
    }
}

fn main() -> ExitCode {
    let mut args: Vec<String> = env::args().skip(1).collect();
    if args.is_empty() {
        usage();
        return ExitCode::FAILURE;
    }

    let sub = args.remove(0);
    match sub.as_str() {
        "doctor" => cmd_doctor(args),
        "goldia" | "golden" => goldia::cmd_goldia(args),
        "tiers" => cmd_tiers(args),
        "iso" => cmd_iso(args),
        "analyze" => cmd_analyze(args),
        "settings" => cmd_settings(args),
        "ui" => cmd_ui(args),
        "prefix" => cmd_prefix(args),
        "libs" | "library" => cmd_libs(args),
        "version" => cmd_version(args),
        "install" => cmd_install(args),
        "integrate" => cmd_integrate(args),
        "lutris-yaml" => cmd_lutris_yaml(args),
        "inspect" => cmd_inspect(args),
        "run" => cmd_run(args),
        "-h" | "--help" | "help" => {
            usage();
            ExitCode::SUCCESS
        }
        other => {
            let mut full = vec![other.to_string()];
            full.extend(args);
            cmd_run(full)
        }
    }
}
