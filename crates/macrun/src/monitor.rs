//! Crash monitor, deep `.app` plugin/helper audit, and copy-paste-ready diagnostic reporting.

use std::collections::{HashMap, HashSet, VecDeque};
use std::env;
use std::fs;
use std::io::{BufRead, BufReader};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::sync::{Arc, Mutex, mpsc};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use darwin_dyld::crash::default_crash_dir;
use darwin_dyld::{audit_transitive_symbols, resolve_app_bundle};
#[cfg(target_arch = "x86_64")]
use darwin_exec::x86_64_sud::check_sud_support;
use darwin_libs::LibSystemResolver;
use darwin_macho::{
    BinaryContainer, CPU_TYPE_ARM64, CPU_TYPE_X86_64, MachO, N_EXT, N_SECT, N_STAB, N_TYPE,
    cpu_type_name,
};
use darwin_prefix::PrefixLayout;

unsafe extern "C" {
    fn setpgid(pid: i32, pgid: i32) -> i32;
    fn killpg(pgrp: i32, sig: i32) -> i32;
    fn kill(pid: i32, sig: i32) -> i32;
    fn prctl(option: i32, arg2: usize, arg3: usize, arg4: usize, arg5: usize) -> i32;
    fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
}

const SIGTERM: i32 = 15;
const SIGKILL: i32 = 9;
const PR_SET_CHILD_SUBREAPER: i32 = 36;
const WNOHANG: i32 = 1;
const MAX_OUTPUT_TAIL_LINES: usize = 120;

#[derive(Debug, Clone)]
pub struct MonitorOptions {
    pub explicit_prefix: Option<PathBuf>,
    pub macos_spec: Option<String>,
    pub target: String,
    pub target_args: Vec<String>,
    pub timeout_secs: Option<u64>,
    pub out_file: Option<PathBuf>,
    pub json_mode: bool,
    pub trace_syscalls: bool,
    pub verbose: bool,
}

#[derive(Debug, Clone)]
pub struct BinaryAuditEntry {
    pub relative_path: String,
    pub kind: &'static str,
    pub total_imports: usize,
    pub resolved_total: usize,
    pub unresolved_count: usize,
    pub missing_dylibs: Vec<String>,
    pub unresolved_by_dylib: Vec<(String, Vec<String>)>,
}

#[derive(Debug, Clone)]
pub struct BundleDeepAudit {
    pub target_path: PathBuf,
    pub bundle_path: Option<PathBuf>,
    pub bundle_name: Option<String>,
    pub bundle_id: Option<String>,
    pub main_arch: String,
    pub main_total_imports: usize,
    pub main_resolved_bundled: usize,
    pub main_resolved_thunks: usize,
    pub main_missing_dylibs: Vec<String>,
    pub main_unresolved: Vec<(String, Vec<String>)>,
    pub plugin_audits: Vec<BinaryAuditEntry>,
}

#[derive(Debug, Clone)]
pub struct CrashRecord {
    pub file_path: PathBuf,
    pub kind: String,
    pub pid: Option<i32>,
    pub tid: Option<i64>,
    pub signal: Option<String>,
    pub fault_address: Option<String>,
    pub executable: Option<String>,
    pub prefix: Option<String>,
    pub args: Option<String>,
    pub reason: Option<String>,
    pub registers: Vec<String>,
    pub backtrace: Vec<String>,
    pub recent_diagnostics: Vec<String>,
    pub raw_text: String,
}

#[derive(Debug, Clone)]
pub enum LatestArtifact {
    SessionReport {
        report_path: PathBuf,
        report_text: String,
        crash_count: usize,
    },
    RawCrash {
        crash: CrashRecord,
    },
}

pub fn json_escape(s: &str) -> String {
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

fn unix_secs_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

fn format_utc_timestamp(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3600;
    let min = (rem % 3600) / 60;
    let sec = rem % 60;

    // Civil-from-days (Howard Hinnant's algorithm, Gregorian calendar)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y + if m <= 2 { 1 } else { 0 };
    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}Z")
}

fn signal_name(sig: i32) -> &'static str {
    match sig {
        1 => "SIGHUP",
        2 => "SIGINT",
        3 => "SIGQUIT",
        4 => "SIGILL",
        5 => "SIGTRAP",
        6 => "SIGABRT",
        7 => "SIGBUS",
        8 => "SIGFPE",
        9 => "SIGKILL",
        11 => "SIGSEGV",
        13 => "SIGPIPE",
        14 => "SIGALRM",
        15 => "SIGTERM",
        31 => "SIGSYS",
        _ => "SIG",
    }
}

pub fn resolve_crash_base_dir(explicit_prefix: Option<&Path>, prefix: &PrefixLayout) -> PathBuf {
    if let Ok(env_dir) = env::var("MACRUN_CRASH_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            return PathBuf::from(trimmed);
        }
    }
    if explicit_prefix.is_some() || prefix.macos_root().is_dir() {
        default_crash_dir(Some(&prefix.root))
    } else {
        default_crash_dir(None)
    }
}

fn collect_candidate_crash_dirs(
    explicit_prefix: Option<&Path>,
    prefix: &PrefixLayout,
) -> Vec<PathBuf> {
    if let Ok(env_dir) = env::var("MACRUN_CRASH_DIR") {
        let trimmed = env_dir.trim();
        if !trimmed.is_empty() {
            return vec![PathBuf::from(trimmed)];
        }
    }
    if let Some(p) = explicit_prefix {
        return vec![default_crash_dir(Some(p))];
    }

    let mut dirs = Vec::new();
    if prefix.macos_root().is_dir() {
        dirs.push(default_crash_dir(Some(&prefix.root)));
    }
    let global = default_crash_dir(None);
    if !dirs.contains(&global) {
        dirs.push(global);
    }
    dirs
}

fn read_file_lossy(path: &Path) -> Option<String> {
    fs::read(path)
        .ok()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

pub fn parse_crash_file(path: &Path) -> Option<CrashRecord> {
    let raw_text = read_file_lossy(path)?;
    let mut rec = CrashRecord {
        file_path: path.to_path_buf(),
        kind: "UNKNOWN".to_string(),
        pid: None,
        tid: None,
        signal: None,
        fault_address: None,
        executable: None,
        prefix: None,
        args: None,
        reason: None,
        registers: Vec::new(),
        backtrace: Vec::new(),
        recent_diagnostics: Vec::new(),
        raw_text: raw_text.clone(),
    };

    #[derive(Copy, Clone, PartialEq, Eq)]
    enum Section {
        None,
        Registers,
        Backtrace,
        RecentDiagnostics,
    }
    let mut sec = Section::None;

    for line in raw_text.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("--- BEGIN MACRUN CRASH REPORT ---")
            || trimmed.starts_with("--- END MACRUN CRASH REPORT ---")
        {
            sec = Section::None;
            continue;
        }
        if trimmed == "Registers:" {
            sec = Section::Registers;
            continue;
        }
        if trimmed == "Backtrace:" {
            sec = Section::Backtrace;
            continue;
        }
        if trimmed == "RecentDiagnostics:" {
            sec = Section::RecentDiagnostics;
            continue;
        }

        if line.starts_with(' ') || line.starts_with('\t') {
            match sec {
                Section::Registers => rec.registers.push(trimmed.to_string()),
                Section::Backtrace => rec.backtrace.push(trimmed.to_string()),
                Section::RecentDiagnostics => rec.recent_diagnostics.push(trimmed.to_string()),
                Section::None => {}
            }
            continue;
        }

        sec = Section::None;
        if let Some(v) = line.strip_prefix("Kind:") {
            rec.kind = v.trim().to_string();
        } else if let Some(v) = line.strip_prefix("PID:") {
            rec.pid = v.trim().parse::<i32>().ok();
        } else if let Some(v) = line.strip_prefix("TID:") {
            rec.tid = v.trim().parse::<i64>().ok();
        } else if let Some(v) = line.strip_prefix("Signal:") {
            rec.signal = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("FaultAddress:") {
            rec.fault_address = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("Executable:") {
            rec.executable = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("Prefix:") {
            rec.prefix = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("Args:") {
            rec.args = Some(v.trim().to_string());
        } else if let Some(v) = line.strip_prefix("Reason:") {
            rec.reason = Some(v.trim().to_string());
        }
    }

    Some(rec)
}

fn collect_crash_files_in_dir(dir: &Path, out: &mut Vec<(SystemTime, PathBuf)>) {
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_file() && name.starts_with("crash_") && name.ends_with(".txt") {
            let mtime = entry
                .metadata()
                .and_then(|m| m.modified())
                .unwrap_or(UNIX_EPOCH);
            out.push((mtime, path));
        } else if path.is_dir() && name.starts_with("session_") {
            collect_crash_files_in_dir(&path, out);
        }
    }
}

pub fn find_recent_crashes(crash_dir: &Path, limit: usize) -> Vec<CrashRecord> {
    let mut files = Vec::new();
    collect_crash_files_in_dir(crash_dir, &mut files);
    files.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    let mut records = Vec::new();
    for (_, path) in files.into_iter().take(limit) {
        if let Some(rec) = parse_crash_file(&path) {
            records.push(rec);
        }
    }
    records
}

pub fn find_latest_session_or_crash(crash_dirs: &[PathBuf]) -> Option<LatestArtifact> {
    let mut best_session: Option<(SystemTime, PathBuf, usize)> = None;
    let mut best_crash: Option<(SystemTime, PathBuf)> = None;

    for dir in crash_dirs {
        let Ok(rd) = fs::read_dir(dir) else {
            continue;
        };
        for entry in rd.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_file() && name.starts_with("crash_") && name.ends_with(".txt") {
                let mtime = entry
                    .metadata()
                    .and_then(|m| m.modified())
                    .unwrap_or(UNIX_EPOCH);
                if best_crash.as_ref().is_none_or(|b| mtime > b.0) {
                    best_crash = Some((mtime, path));
                }
            } else if path.is_dir() && name.starts_with("session_") {
                let report_path = path.join("report.txt");
                let mut crash_files = Vec::new();
                collect_crash_files_in_dir(&path, &mut crash_files);
                for (cm, cp) in &crash_files {
                    if best_crash.as_ref().is_none_or(|b| *cm > b.0) {
                        best_crash = Some((*cm, cp.clone()));
                    }
                }
                if report_path.is_file() {
                    let mtime = fs::metadata(&report_path)
                        .and_then(|m| m.modified())
                        .unwrap_or(UNIX_EPOCH);
                    if best_session.as_ref().is_none_or(|b| mtime > b.0) {
                        best_session = Some((mtime, report_path, crash_files.len()));
                    }
                }
            }
        }
    }

    match (best_session, best_crash) {
        (Some((st, sp, cnt)), Some((ct, cp))) => {
            // If the latest crash belongs to a session with a newer/matching report, prefer the session report.
            let crash_in_session = cp.parent().is_some_and(|p| Some(p) == sp.parent());
            if st >= ct || crash_in_session {
                let text = read_file_lossy(&sp)?;
                Some(LatestArtifact::SessionReport {
                    report_path: sp,
                    report_text: text,
                    crash_count: cnt,
                })
            } else {
                let crash = parse_crash_file(&cp)?;
                Some(LatestArtifact::RawCrash { crash })
            }
        }
        (Some((_, sp, cnt)), None) => {
            let text = read_file_lossy(&sp)?;
            Some(LatestArtifact::SessionReport {
                report_path: sp,
                report_text: text,
                crash_count: cnt,
            })
        }
        (None, Some((_, cp))) => {
            let crash = parse_crash_file(&cp)?;
            Some(LatestArtifact::RawCrash { crash })
        }
        (None, None) => None,
    }
}

fn infer_app_bundle_from_exe(exe_path: &Path) -> Option<PathBuf> {
    let macos_dir = exe_path.parent()?;
    if macos_dir.file_name().and_then(|s| s.to_str()) != Some("MacOS") {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name().and_then(|s| s.to_str()) != Some("Contents") {
        return None;
    }
    let app_dir = contents_dir.parent()?;
    if app_dir.is_dir() {
        Some(app_dir.to_path_buf())
    } else {
        None
    }
}

fn walk_dir_rec(
    dir: &Path,
    visited_dirs: &mut HashSet<PathBuf>,
    out: &mut Vec<PathBuf>,
) {
    if !dir.is_dir() {
        return;
    }
    let canon = dir.canonicalize().unwrap_or_else(|_| dir.to_path_buf());
    if !visited_dirs.insert(canon) {
        return;
    }
    let Ok(rd) = fs::read_dir(dir) else {
        return;
    };
    let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        if p.is_dir() {
            walk_dir_rec(&p, visited_dirs, out);
        } else if p.is_file() {
            out.push(p);
        }
    }
}

fn collect_bundle_plugins_and_helpers(
    bundle_dir: &Path,
    main_exe: &Path,
) -> Vec<(&'static str, PathBuf)> {
    let contents = bundle_dir.join("Contents");
    let main_canon = main_exe
        .canonicalize()
        .unwrap_or_else(|_| main_exe.to_path_buf());
    let mut seen_files: HashSet<PathBuf> = HashSet::new();
    seen_files.insert(main_canon);

    let mut candidates: Vec<(&'static str, PathBuf)> = Vec::new();
    let mut push_unique = |kind: &'static str, p: PathBuf| {
        let canon = p.canonicalize().unwrap_or_else(|_| p.clone());
        if seen_files.insert(canon) {
            candidates.push((kind, p));
        }
    };

    // 1. Contents/PlugIns/**/*.{dylib,so,bundle} (and Mach-O inside *.bundle/Contents/MacOS/*)
    let plugins_dir = contents.join("PlugIns");
    if plugins_dir.is_dir() {
        let mut visited_dirs = HashSet::new();
        let mut files = Vec::new();
        walk_dir_rec(&plugins_dir, &mut visited_dirs, &mut files);
        for p in files {
            let ext = p
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| e.to_ascii_lowercase());
            let in_bundle_macos = p
                .parent()
                .and_then(|d| d.file_name())
                .and_then(|n| n.to_str())
                == Some("MacOS")
                && p.parent()
                    .and_then(|d| d.parent())
                    .and_then(|d| d.file_name())
                    .and_then(|n| n.to_str())
                    == Some("Contents");
            if matches!(ext.as_deref(), Some("dylib" | "so" | "bundle")) || in_bundle_macos {
                push_unique("plugin", p);
            }
        }
    }

    // 2. Contents/MacOS/*
    let macos_dir = contents.join("MacOS");
    if macos_dir.is_dir() {
        if let Ok(rd) = fs::read_dir(&macos_dir) {
            let mut entries: Vec<_> = rd.flatten().map(|e| e.path()).collect();
            entries.sort();
            for p in entries {
                if p.is_file() {
                    push_unique("macos-bin", p);
                }
            }
        }
    }

    // 3. Contents/Helpers/**/*
    let helpers_dir = contents.join("Helpers");
    if helpers_dir.is_dir() {
        let mut visited_dirs = HashSet::new();
        let mut files = Vec::new();
        walk_dir_rec(&helpers_dir, &mut visited_dirs, &mut files);
        for p in files {
            push_unique("helper", p);
        }
    }

    // 4. Contents/Frameworks/**/Helpers/* (and nested *.app inside Helpers)
    let frameworks_dir = contents.join("Frameworks");
    if frameworks_dir.is_dir() {
        let mut visited_dirs = HashSet::new();
        let mut files = Vec::new();
        walk_dir_rec(&frameworks_dir, &mut visited_dirs, &mut files);
        for p in files {
            if let Ok(rel) = p.strip_prefix(&frameworks_dir) {
                let has_helpers_component = rel
                    .components()
                    .any(|c| c.as_os_str().to_str() == Some("Helpers"));
                if has_helpers_component {
                    push_unique("framework-helper", p);
                }
            }
        }
    }

    candidates
}

fn collect_exports_for_image(path: &Path, cpu_type: u32, exports: &mut HashSet<String>) {
    let Ok(raw) = fs::read(path) else {
        return;
    };
    let Ok(macho) = MachO::parse_for_cpu(&raw, cpu_type) else {
        return;
    };
    for exp in &macho.exports {
        exports.insert(exp.name.clone());
    }
    for sym in &macho.symbols {
        if (sym.n_type & N_STAB) == 0
            && (sym.n_type & N_TYPE) == N_SECT
            && (sym.n_type & N_EXT) != 0
            && !sym.name.is_empty()
        {
            exports.insert(sym.name.clone());
        }
    }
}

fn pick_preferred_cpu(container: &BinaryContainer) -> Option<u32> {
    let arches = container.architectures();
    if arches.contains(&CPU_TYPE_X86_64) {
        Some(CPU_TYPE_X86_64)
    } else if arches.contains(&CPU_TYPE_ARM64) {
        Some(CPU_TYPE_ARM64)
    } else {
        arches.first().copied()
    }
}

pub fn audit_bundle_deep(
    prefix: &PrefixLayout,
    raw_target: &str,
) -> Result<BundleDeepAudit, String> {
    let resolved = prefix.resolve_launch_target(raw_target)?;
    let (bundle_info, target_path) = if let Some(info) = resolve_app_bundle(&resolved)? {
        let exe = info.executable_path.clone();
        (Some(info), exe)
    } else if resolved.is_file() {
        let inferred_bundle = infer_app_bundle_from_exe(&resolved);
        let info = inferred_bundle
            .as_deref()
            .and_then(|b| resolve_app_bundle(b).ok().flatten());
        (info, resolved)
    } else {
        return Err(format!("target path not found: {}", resolved.display()));
    };

    let data = fs::read(&target_path)
        .map_err(|e| format!("failed to read {}: {e}", target_path.display()))?;
    let container = BinaryContainer::parse(&data)
        .map_err(|e| format!("failed to parse {}: {e}", target_path.display()))?;
    let preferred = pick_preferred_cpu(&container)
        .ok_or_else(|| format!("no architectures found in {}", target_path.display()))?;

    let resolver = LibSystemResolver::new();
    let macos_root = prefix.macos_root();
    let prefix_opt = if macos_root.is_dir() {
        Some(macos_root.as_path())
    } else {
        None
    };

    let main_audit = audit_transitive_symbols(&target_path, preferred, &resolver, prefix_opt)?;
    let mut main_exports = HashSet::new();
    collect_exports_for_image(&target_path, preferred, &mut main_exports);
    for dylib in &main_audit.bundled_dylibs {
        collect_exports_for_image(dylib, preferred, &mut main_exports);
    }

    let mut main_unresolved: Vec<(String, Vec<String>)> =
        main_audit.unresolved_by_dylib.into_iter().collect();
    main_unresolved.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));

    let bundle_root = bundle_info
        .as_ref()
        .map(|b| b.bundle_path.clone())
        .or_else(|| infer_app_bundle_from_exe(&target_path));

    let mut plugin_audits = Vec::new();
    if let Some(ref bdir) = bundle_root {
        let candidates = collect_bundle_plugins_and_helpers(bdir, &target_path);
        for (kind, path) in candidates {
            let Ok(raw) = fs::read(&path) else {
                continue;
            };
            let Ok(c) = BinaryContainer::parse(&raw) else {
                continue;
            };
            let Some(cpu) = pick_preferred_cpu(&c) else {
                continue;
            };
            let Ok(pa) = audit_transitive_symbols(&path, cpu, &resolver, prefix_opt) else {
                continue;
            };
            let mut resolved_total = pa.resolved_by_bundled + pa.resolved_by_thunks;
            let mut filtered_unresolved: Vec<(String, Vec<String>)> = Vec::new();
            for (dylib, syms) in pa.unresolved_by_dylib {
                if dylib.starts_with('@') {
                    let mut rem = Vec::new();
                    for s in syms {
                        if main_exports.contains(&s) {
                            resolved_total += 1;
                        } else {
                            rem.push(s);
                        }
                    }
                    if !rem.is_empty() {
                        filtered_unresolved.push((dylib, rem));
                    }
                } else {
                    filtered_unresolved.push((dylib, syms));
                }
            }
            filtered_unresolved
                .sort_by(|a, b| b.1.len().cmp(&a.1.len()).then_with(|| a.0.cmp(&b.0)));
            let unresolved_count: usize = filtered_unresolved.iter().map(|(_, s)| s.len()).sum();
            let rel = path
                .strip_prefix(bdir)
                .map(|r| r.display().to_string())
                .unwrap_or_else(|_| path.display().to_string());
            plugin_audits.push(BinaryAuditEntry {
                relative_path: rel,
                kind,
                total_imports: pa.total_imports,
                resolved_total,
                unresolved_count,
                missing_dylibs: pa.missing_dylibs,
                unresolved_by_dylib: filtered_unresolved,
            });
        }
    }

    Ok(BundleDeepAudit {
        target_path,
        bundle_path: bundle_root,
        bundle_name: bundle_info.as_ref().and_then(|b| b.bundle_name.clone()),
        bundle_id: bundle_info.as_ref().and_then(|b| b.bundle_identifier.clone()),
        main_arch: cpu_type_name(preferred).to_string(),
        main_total_imports: main_audit.total_imports,
        main_resolved_bundled: main_audit.resolved_by_bundled,
        main_resolved_thunks: main_audit.resolved_by_thunks,
        main_missing_dylibs: main_audit.missing_dylibs,
        main_unresolved,
        plugin_audits,
    })
}

fn sud_status_summary() -> (bool, String) {
    #[cfg(target_arch = "x86_64")]
    {
        match check_sud_support() {
            Ok(()) => (
                true,
                "OK (PR_SET_SYSCALL_USER_DISPATCH supported)".to_string(),
            ),
            Err(e) => (false, format!("FAILED ({e})")),
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        (false, "unavailable (non-x86_64 host)".to_string())
    }
}

fn append_host_and_prefix_section(
    out: &mut String,
    prefix: &PrefixLayout,
    macos_spec: Option<&str>,
) {
    let resolver = LibSystemResolver::new();
    let (_, sud_desc) = sud_status_summary();
    let prof = prefix.read_version_profile();
    let sec = prefix.read_security_settings();
    let fs_cfg = prefix.read_filesystem_settings();

    out.push_str("\nHost & Prefix Summary:\n");
    out.push_str(&format!(
        "  Host:             {}/{}\n",
        env::consts::ARCH,
        env::consts::OS
    ));
    out.push_str(&format!("  Linux SUD:        {sud_desc}\n"));
    out.push_str(&format!(
        "  Host libz:        {}\n",
        if resolver.has_host_libz() {
            "OK (libz.so.1)"
        } else {
            "missing"
        }
    ));
    out.push_str(&format!(
        "  Host libc++:      {}\n",
        if resolver.has_host_libcxx() {
            "OK (libc++.so.1)"
        } else {
            "not installed"
        }
    ));
    out.push_str(&format!(
        "  Native Thunks:    {}\n",
        resolver.symbol_count()
    ));
    out.push_str(&format!("  Prefix:           {}\n", prefix.root.display()));
    out.push_str(&format!(
        "  macOS Identity:   {} {} (Darwin {}, Build {}{})\n",
        prof.marketing_name,
        prof.product_version(),
        prof.darwin_release,
        prof.build_version,
        macos_spec
            .map(|m| format!(", override={m}"))
            .unwrap_or_default()
    ));
    out.push_str(&format!(
        "  Security:         trust_certs={}, code_signing={}, keychain={}\n",
        sec.trust_certs, sec.code_signing, sec.keychain
    ));
    out.push_str(&format!(
        "  Filesystem:       user_dirs={}, mounts={}\n",
        fs_cfg.user_dirs,
        fs_cfg.mounts.len()
    ));
    let env_backend = env::var("MACRUN_BACKEND")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .map(|v| ("MACRUN_BACKEND", v))
        .or_else(|| {
            env::var("MACRUN_DISPLAY_BACKEND")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .map(|v| ("MACRUN_DISPLAY_BACKEND", v))
        });
    out.push_str(&format!(
        "  Display Backend:  {}\n",
        describe_display_backend(
            prefix.read_display_backend(),
            env_backend.as_ref().map(|(k, v)| (*k, v.as_str())),
            env::var("WAYLAND_DISPLAY").ok().as_deref(),
            env::var("DISPLAY").ok().as_deref(),
        )
    ));
}

/// Describe the display backend the launched app is expected to use, mirroring
/// `darwin_gui::x11_backend::active_backend()` precedence: explicit env var, then
/// the prefix's `[graphics] backend`, then auto-detection (Wayland -> X11 -> headless).
fn describe_display_backend(
    prefix_setting: darwin_prefix::DisplayBackendMode,
    env_override: Option<(&str, &str)>,
    wayland_display: Option<&str>,
    x11_display: Option<&str>,
) -> String {
    let wl = wayland_display.filter(|s| !s.is_empty());
    let x11 = x11_display.filter(|s| !s.is_empty());
    let (requested, source) = match env_override {
        Some((key, val)) => (val.trim().to_ascii_lowercase(), key.to_string()),
        None => (prefix_setting.as_str().to_string(), "prefix".to_string()),
    };
    let effective = match requested.as_str() {
        "wayland" | "wl" => if wl.is_some() { "wayland" } else { "headless (no WAYLAND_DISPLAY)" },
        "x11" | "xwayland" => if x11.is_some() { "x11" } else { "headless (no DISPLAY)" },
        "headless" | "none" => "headless",
        _ => {
            if wl.is_some() {
                "wayland"
            } else if x11.is_some() {
                "x11"
            } else {
                "headless"
            }
        }
    };
    format!(
        "{effective} (requested={requested}, source={source}, prefix={}; WAYLAND_DISPLAY={}, DISPLAY={})",
        prefix_setting.as_str(),
        wl.unwrap_or("unset"),
        x11.unwrap_or("unset"),
    )
}

fn append_audit_section(out: &mut String, audit: &BundleDeepAudit) {
    let main_resolved = audit.main_resolved_bundled + audit.main_resolved_thunks;
    let main_unresolved_cnt: usize = audit.main_unresolved.iter().map(|(_, s)| s.len()).sum();
    out.push_str("\nStatic & Plugin Audit Summary:\n");
    out.push_str(&format!(
        "  Main Binary:      {} ({}) -> {}/{} resolved ({} bundled, {} thunks, {} unresolved)\n",
        audit.target_path.display(),
        audit.main_arch,
        main_resolved,
        audit.main_total_imports,
        audit.main_resolved_bundled,
        audit.main_resolved_thunks,
        main_unresolved_cnt
    ));
    if !audit.main_missing_dylibs.is_empty() {
        out.push_str(&format!(
            "  Missing Dylibs:   {}\n",
            audit.main_missing_dylibs.join(", ")
        ));
    }
    for (dylib, syms) in &audit.main_unresolved {
        let preview: Vec<_> = syms.iter().take(8).map(|s| s.as_str()).collect();
        let more = if syms.len() > 8 {
            format!(" (+{} more)", syms.len() - 8)
        } else {
            String::new()
        };
        out.push_str(&format!(
            "    [main unresolved] {} ({}): {}{}\n",
            dylib,
            syms.len(),
            preview.join(", "),
            more
        ));
    }

    let plugins_with_issues: Vec<_> = audit
        .plugin_audits
        .iter()
        .filter(|p| p.unresolved_count > 0 || !p.missing_dylibs.is_empty())
        .collect();
    out.push_str(&format!(
        "  Plugins/Helpers:  {} Mach-O scanned, {} with unresolved symbols\n",
        audit.plugin_audits.len(),
        plugins_with_issues.len()
    ));
    for p in plugins_with_issues {
        out.push_str(&format!(
            "    [{}] {} -> {}/{} resolved ({} unresolved)\n",
            p.kind,
            p.relative_path,
            p.resolved_total,
            p.total_imports,
            p.unresolved_count
        ));
        if !p.missing_dylibs.is_empty() {
            out.push_str(&format!(
                "      missing dylibs: {}\n",
                p.missing_dylibs.join(", ")
            ));
        }
        for (dylib, syms) in &p.unresolved_by_dylib {
            let preview: Vec<_> = syms.iter().take(8).map(|s| s.as_str()).collect();
            let more = if syms.len() > 8 {
                format!(" (+{} more)", syms.len() - 8)
            } else {
                String::new()
            };
            out.push_str(&format!(
                "      {} ({}): {}{}\n",
                dylib,
                syms.len(),
                preview.join(", "),
                more
            ));
        }
    }
}

fn append_crash_records_section(out: &mut String, crashes: &[CrashRecord]) {
    out.push_str(&format!("\nCrash Records ({}):\n", crashes.len()));
    if crashes.is_empty() {
        out.push_str("  (none recorded)\n");
        return;
    }
    for (idx, c) in crashes.iter().enumerate() {
        let exe_role = c
            .executable
            .as_deref()
            .and_then(|p| Path::new(p).file_name().and_then(|n| n.to_str()))
            .unwrap_or("unknown");
        out.push_str(&format!(
            "  --- Process #{} [{} | PID={}] ---\n",
            idx + 1,
            exe_role,
            c.pid
                .map(|p| p.to_string())
                .unwrap_or_else(|| "?".to_string())
        ));
        out.push_str(&format!("  File:             {}\n", c.file_path.display()));
        out.push_str(&format!("  Kind:             {}\n", c.kind));
        if let Some(tid) = c.tid {
            out.push_str(&format!("  TID:              {tid}\n"));
        }
        if let Some(ref exe) = c.executable {
            out.push_str(&format!("  Executable:       {exe}\n"));
        }
        if let Some(ref sig) = c.signal {
            out.push_str(&format!("  Signal:           {sig}\n"));
        }
        if let Some(ref addr) = c.fault_address {
            out.push_str(&format!("  FaultAddress:     {addr}\n"));
        }
        if let Some(ref reason) = c.reason {
            out.push_str(&format!("  Reason:           {reason}\n"));
        }
        if !c.registers.is_empty() {
            out.push_str("  Registers:\n");
            for r in &c.registers {
                out.push_str(&format!("    {r}\n"));
            }
        }
        if !c.backtrace.is_empty() {
            out.push_str("  Backtrace:\n");
            for frame in &c.backtrace {
                out.push_str(&format!("    {frame}\n"));
            }
        }
        if !c.recent_diagnostics.is_empty() {
            out.push_str("  Diagnostics:\n");
            for d in &c.recent_diagnostics {
                out.push_str(&format!("    {d}\n"));
            }
        }
        if c.registers.is_empty()
            && c.backtrace.is_empty()
            && c.reason.is_none()
            && !c.raw_text.trim().is_empty()
        {
            out.push_str("  Raw:\n");
            for line in c.raw_text.lines().take(40) {
                out.push_str(&format!("    {line}\n"));
            }
        }
    }
}

struct ChildSubreaperGuard;

impl ChildSubreaperGuard {
    fn enable() -> Self {
        unsafe {
            prctl(PR_SET_CHILD_SUBREAPER, 1, 0, 0, 0);
        }
        Self
    }
}

impl Drop for ChildSubreaperGuard {
    fn drop(&mut self) {
        unsafe {
            prctl(PR_SET_CHILD_SUBREAPER, 0, 0, 0, 0);
        }
    }
}

fn collect_session_descendants(root_pid: i32, session_dir: &Path) -> Vec<i32> {
    let self_pid = std::process::id() as i32;
    let env_exact_a = format!("MACRUN_CRASH_DIR={}", session_dir.display()).into_bytes();
    let env_exact_b = session_dir
        .canonicalize()
        .ok()
        .map(|p| format!("MACRUN_CRASH_DIR={}", p.display()).into_bytes());

    let mut children_by_ppid: HashMap<i32, Vec<i32>> = HashMap::new();
    let mut env_matched_pids: Vec<i32> = Vec::new();

    if let Ok(rd) = fs::read_dir("/proc") {
        for entry in rd.flatten() {
            let Some(pid) = entry
                .file_name()
                .to_str()
                .and_then(|s| s.parse::<i32>().ok())
            else {
                continue;
            };
            if pid <= 1 || pid == self_pid {
                continue;
            }
            let proc_dir = entry.path();
            if let Ok(stat_bytes) = fs::read(proc_dir.join("stat")) {
                let stat_str = String::from_utf8_lossy(&stat_bytes);
                if let Some(rparen) = stat_str.rfind(')') {
                    if let Some(ppid) = stat_str[rparen + 1..]
                        .split_whitespace()
                        .nth(1)
                        .and_then(|s| s.parse::<i32>().ok())
                    {
                        children_by_ppid.entry(ppid).or_default().push(pid);
                    }
                }
            }
            if let Ok(env_bytes) = fs::read(proc_dir.join("environ")) {
                let matched = env_bytes.split(|&b| b == 0).any(|entry| {
                    entry == env_exact_a.as_slice()
                        || env_exact_b
                            .as_deref()
                            .is_some_and(|b| entry == b)
                });
                if matched {
                    env_matched_pids.push(pid);
                }
            }
        }
    }

    let mut seen: HashSet<i32> = HashSet::new();
    let mut queue: VecDeque<i32> = VecDeque::new();
    if root_pid > 1 && root_pid != self_pid {
        seen.insert(root_pid);
        queue.push_back(root_pid);
    }
    for pid in env_matched_pids {
        if seen.insert(pid) {
            queue.push_back(pid);
        }
    }

    let mut result = Vec::new();
    while let Some(pid) = queue.pop_front() {
        result.push(pid);
        if let Some(kids) = children_by_ppid.get(&pid) {
            for &kid in kids {
                if seen.insert(kid) {
                    queue.push_back(kid);
                }
            }
        }
    }
    result
}

fn reap_adopted_zombies(
    child_pid: i32,
    exited: &mut Option<std::process::ExitStatus>,
) {
    let mut status = 0i32;
    loop {
        let r = unsafe { waitpid(-1, &mut status, WNOHANG) };
        if r <= 0 {
            break;
        }
        if r == child_pid && exited.is_none() {
            *exited = Some(std::process::ExitStatus::from_raw(status));
        }
    }
}

fn spawn_pipe_reader<R: std::io::Read + Send + 'static>(
    reader: R,
    tail: Arc<Mutex<VecDeque<String>>>,
    tee_stdout: bool,
    tee_stderr: bool,
) -> (thread::JoinHandle<()>, mpsc::Receiver<()>) {
    let (done_tx, done_rx) = mpsc::channel();
    let handle = thread::spawn(move || {
        let mut br = BufReader::new(reader);
        let mut buf = Vec::new();
        loop {
            buf.clear();
            match br.read_until(b'\n', &mut buf) {
                Ok(0) => break,
                Ok(_) => {
                    let line = String::from_utf8_lossy(&buf)
                        .trim_end_matches(['\r', '\n'])
                        .to_string();
                    if tee_stdout {
                        println!("{line}");
                    } else if tee_stderr {
                        eprintln!("{line}");
                    }
                    if let Ok(mut guard) = tail.lock() {
                        if guard.len() >= MAX_OUTPUT_TAIL_LINES {
                            guard.pop_front();
                        }
                        guard.push_back(line);
                    }
                }
                Err(_) => break,
            }
        }
        let _ = done_tx.send(());
    });
    (handle, done_rx)
}

fn write_optional_out(out_file: Option<&Path>, content: &str) {
    if let Some(path) = out_file {
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            let _ = fs::create_dir_all(parent);
        }
        if let Err(e) = fs::write(path, content) {
            eprintln!("macrun: failed writing report to {}: {e}", path.display());
        }
    }
}

fn build_monitored_json(
    timestamp: &str,
    verdict: &str,
    target: &str,
    bundle_id: Option<&str>,
    exit_desc: &str,
    exit_code: Option<i32>,
    signal_num: Option<i32>,
    timed_out: bool,
    report_path: &Path,
    audit: Option<&BundleDeepAudit>,
    crashes: &[CrashRecord],
    stdout_tail: &[String],
    stderr_tail: &[String],
) -> String {
    let bid_json = bundle_id.map(json_escape).unwrap_or_else(|| "null".to_string());
    let exit_code_json = exit_code
        .map(|c| c.to_string())
        .unwrap_or_else(|| "null".to_string());
    let signal_json = signal_num
        .map(|s| s.to_string())
        .unwrap_or_else(|| "null".to_string());

    let crashes_json: Vec<String> = crashes
        .iter()
        .map(|c| {
            format!(
                "{{\"file\":{},\"kind\":{},\"pid\":{},\"executable\":{},\"signal\":{},\"fault_address\":{},\"reason\":{},\"backtrace\":[{}]}}",
                json_escape(&c.file_path.display().to_string()),
                json_escape(&c.kind),
                c.pid.map(|p| p.to_string()).unwrap_or_else(|| "null".to_string()),
                c.executable.as_deref().map(json_escape).unwrap_or_else(|| "null".to_string()),
                c.signal.as_deref().map(json_escape).unwrap_or_else(|| "null".to_string()),
                c.fault_address.as_deref().map(json_escape).unwrap_or_else(|| "null".to_string()),
                c.reason.as_deref().map(json_escape).unwrap_or_else(|| "null".to_string()),
                c.backtrace.iter().map(|b| json_escape(b)).collect::<Vec<_>>().join(", ")
            )
        })
        .collect();

    let audit_json = if let Some(a) = audit {
        let main_unresolved: usize = a.main_unresolved.iter().map(|(_, s)| s.len()).sum();
        let plugin_issues: Vec<String> = a
            .plugin_audits
            .iter()
            .filter(|p| p.unresolved_count > 0 || !p.missing_dylibs.is_empty())
            .map(|p| {
                format!(
                    "{{\"path\":{},\"kind\":{},\"unresolved_count\":{}}}",
                    json_escape(&p.relative_path),
                    json_escape(p.kind),
                    p.unresolved_count
                )
            })
            .collect();
        format!(
            "{{\"main_binary\":{},\"main_total_imports\":{},\"main_unresolved\":{},\"plugins_scanned\":{},\"plugins_with_issues\":[{}]}}",
            json_escape(&a.target_path.display().to_string()),
            a.main_total_imports,
            main_unresolved,
            a.plugin_audits.len(),
            plugin_issues.join(", ")
        )
    } else {
        "null".to_string()
    };

    let stdout_json: Vec<String> = stdout_tail.iter().map(|l| json_escape(l)).collect();
    let stderr_json: Vec<String> = stderr_tail.iter().map(|l| json_escape(l)).collect();

    format!(
        "{{\n\
         \x20 \"timestamp\": {},\n\
         \x20 \"verdict\": {},\n\
         \x20 \"target\": {},\n\
         \x20 \"bundle_id\": {},\n\
         \x20 \"exit_status\": {},\n\
         \x20 \"exit_code\": {},\n\
         \x20 \"signal\": {},\n\
         \x20 \"timed_out\": {},\n\
         \x20 \"report_file\": {},\n\
         \x20 \"audit\": {},\n\
         \x20 \"crashes\": [{}],\n\
         \x20 \"stdout_tail\": [{}],\n\
         \x20 \"stderr_tail\": [{}]\n\
         }}",
        json_escape(timestamp),
        json_escape(verdict),
        json_escape(target),
        bid_json,
        json_escape(exit_desc),
        exit_code_json,
        signal_json,
        timed_out,
        json_escape(&report_path.display().to_string()),
        audit_json,
        crashes_json.join(", "),
        stdout_json.join(", "),
        stderr_json.join(", "),
    )
}

pub fn run_monitored_session(opts: MonitorOptions) -> ExitCode {
    let prefix = PrefixLayout::resolve(opts.explicit_prefix.as_deref());
    let crash_base = resolve_crash_base_dir(opts.explicit_prefix.as_deref(), &prefix);
    let ts_secs = unix_secs_now();
    let timestamp = format_utc_timestamp(ts_secs);
    let session_dir = crash_base.join(format!("session_{}_{}", ts_secs, std::process::id()));
    if let Err(e) = fs::create_dir_all(&session_dir) {
        eprintln!(
            "macrun monitor: failed creating session dir {}: {e}",
            session_dir.display()
        );
        return ExitCode::FAILURE;
    }

    let audit = audit_bundle_deep(&prefix, &opts.target).ok();

    let self_exe = match env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("macrun monitor: failed locating current macrun executable: {e}");
            return ExitCode::FAILURE;
        }
    };

    let mut cmd = Command::new(&self_exe);
    cmd.arg("run");
    if opts.trace_syscalls {
        cmd.arg("--trace-syscalls");
    }
    if opts.verbose {
        cmd.arg("--verbose");
    }
    if let Some(ref p) = opts.explicit_prefix {
        cmd.arg("--prefix").arg(p);
    }
    if let Some(ref m) = opts.macos_spec {
        cmd.arg("--macos").arg(m);
    }
    cmd.arg("--").arg(&opts.target).args(&opts.target_args);
    cmd.env("MACRUN_CRASH_DIR", &session_dir)
        .env("MACRUN_CRASH_STDOUT", "1")
        .env("MACRUN_MONITOR", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());

    unsafe {
        cmd.pre_exec(|| {
            if setpgid(0, 0) != 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }

    let _subreaper_guard = ChildSubreaperGuard::enable();

    let mut child = match cmd.spawn() {
        Ok(c) => c,
        Err(e) => {
            eprintln!(
                "macrun monitor: failed spawning {}: {e}",
                self_exe.display()
            );
            return ExitCode::FAILURE;
        }
    };

    let pgid = child.id() as i32;
    let stdout_tail = Arc::new(Mutex::new(VecDeque::with_capacity(MAX_OUTPUT_TAIL_LINES)));
    let stderr_tail = Arc::new(Mutex::new(VecDeque::with_capacity(MAX_OUTPUT_TAIL_LINES)));

    let stdout_reader = child
        .stdout
        .take()
        .map(|out| spawn_pipe_reader(out, Arc::clone(&stdout_tail), !opts.json_mode, false));
    let stderr_reader = child
        .stderr
        .take()
        .map(|err| spawn_pipe_reader(err, Arc::clone(&stderr_tail), false, !opts.json_mode));

    let mut timed_out = false;
    let status = if let Some(secs) = opts.timeout_secs {
        let deadline = Instant::now() + Duration::from_secs(secs);
        loop {
            match child.try_wait() {
                Ok(Some(st)) => break Ok(st),
                Ok(None) => {
                    if Instant::now() >= deadline {
                        timed_out = true;
                        let term_pids = collect_session_descendants(pgid, &session_dir);
                        unsafe {
                            killpg(pgid, SIGTERM);
                            for &pid in &term_pids {
                                kill(pid, SIGTERM);
                            }
                        }
                        let grace_end = Instant::now() + Duration::from_millis(400);
                        let mut exited: Option<std::process::ExitStatus> = None;
                        while Instant::now() < grace_end {
                            if exited.is_none() {
                                if let Ok(Some(st)) = child.try_wait() {
                                    exited = Some(st);
                                }
                            }
                            reap_adopted_zombies(pgid, &mut exited);
                            if exited.is_some()
                                && collect_session_descendants(pgid, &session_dir).is_empty()
                            {
                                break;
                            }
                            thread::sleep(Duration::from_millis(25));
                        }
                        let kill_pids = collect_session_descendants(pgid, &session_dir);
                        unsafe {
                            killpg(pgid, SIGKILL);
                            for &pid in &kill_pids {
                                kill(pid, SIGKILL);
                            }
                        }
                        let final_st = match exited {
                            Some(st) => Ok(st),
                            None => child.wait(),
                        };
                        let mut post_reap = exited;
                        reap_adopted_zombies(pgid, &mut post_reap);
                        break final_st;
                    }
                    thread::sleep(Duration::from_millis(40));
                }
                Err(e) => break Err(e),
            }
        }
    } else {
        let st = child.wait();
        let mut post_reap = st.as_ref().ok().copied();
        reap_adopted_zombies(pgid, &mut post_reap);
        st
    };

    let drain_timeout = if timed_out {
        Duration::from_millis(300)
    } else {
        Duration::from_secs(2)
    };
    if let Some((handle, done_rx)) = stdout_reader {
        if done_rx.recv_timeout(drain_timeout).is_ok() {
            let _ = handle.join();
        }
    }
    if let Some((handle, done_rx)) = stderr_reader {
        if done_rx.recv_timeout(drain_timeout).is_ok() {
            let _ = handle.join();
        }
    }

    let status = match status {
        Ok(st) => st,
        Err(e) => {
            eprintln!("macrun monitor: wait failed: {e}");
            return ExitCode::FAILURE;
        }
    };

    let crashes = find_recent_crashes(&session_dir, 64);
    let stdout_lines: Vec<String> = stdout_tail
        .lock()
        .map(|g| g.iter().cloned().collect())
        .unwrap_or_default();
    let stderr_lines: Vec<String> = stderr_tail
        .lock()
        .map(|g| g.iter().cloned().collect())
        .unwrap_or_default();

    let stderr_has_unimplemented = stderr_lines
        .iter()
        .any(|l| l.contains("called unimplemented macOS symbol"));
    let has_unimplemented = stderr_has_unimplemented
        || crashes.iter().any(|c| {
            c.kind == "UNRESOLVED_SYMBOL"
                || c.reason
                    .as_deref()
                    .is_some_and(|r| r.contains("unimplemented macOS symbol"))
        });
    let has_aborted = crashes.iter().any(|c| {
        c.signal
            .as_deref()
            .is_some_and(|s| s.starts_with("SIGABRT"))
            || c.reason.as_deref().is_some_and(|r| {
                r.contains("Assertion") || r.contains("abort") || r.contains("pure virtual")
            })
    });

    let exit_code = status.code();
    let term_signal = status.signal();

    // Verdict Precedence:
    // Any crash_*.txt recorded (parent or child) or fatal signal / non-zero fatal exit
    // takes precedence over exit 0 or --timeout.
    let verdict = if has_unimplemented {
        "UNIMPLEMENTED_SYMBOL"
    } else if has_aborted {
        "ABORTED"
    } else if !crashes.is_empty() {
        "CRASHED"
    } else if !timed_out {
        if let Some(sig) = term_signal {
            if sig == 6 {
                "ABORTED"
            } else {
                "CRASHED"
            }
        } else {
            match exit_code {
                Some(0) => "OK",
                Some(127) => "UNIMPLEMENTED_SYMBOL",
                Some(134) => "ABORTED",
                _ => "CRASHED",
            }
        }
    } else {
        "TIMEOUT"
    };

    let exit_desc = if timed_out {
        if let Some(sig) = term_signal {
            format!("timed out (stopped with {} ({sig}))", signal_name(sig))
        } else if let Some(code) = exit_code {
            format!("timed out (exit {code})")
        } else {
            "timed out".to_string()
        }
    } else if let Some(sig) = term_signal {
        format!("signal {} ({sig})", signal_name(sig))
    } else if let Some(code) = exit_code {
        format!("exit {code}")
    } else {
        "unknown".to_string()
    };

    let target_display = audit
        .as_ref()
        .and_then(|a| a.bundle_name.clone())
        .unwrap_or_else(|| opts.target.clone());
    let bundle_id = audit.as_ref().and_then(|a| a.bundle_id.as_deref());
    let report_path = session_dir.join("report.txt");

    let mut report = String::new();
    report.push_str("--- BEGIN MACRUN CRASH REPORT ---\n");
    report.push_str(&format!("Timestamp:        {timestamp}\n"));
    report.push_str(&format!("Verdict:          {verdict}\n"));
    report.push_str(&format!("Target App:       {target_display}\n"));
    report.push_str(&format!(
        "Bundle ID:        {}\n",
        bundle_id.unwrap_or("unknown")
    ));
    report.push_str(&format!("Exit / Signal:    {exit_desc}\n"));
    report.push_str(&format!("Session Dir:      {}\n", session_dir.display()));

    append_host_and_prefix_section(&mut report, &prefix, opts.macos_spec.as_deref());
    if let Some(ref a) = audit {
        append_audit_section(&mut report, a);
    }
    append_crash_records_section(&mut report, &crashes);

    // Diagnostic trace tail (merged from crash records + stderr diagnostic lines)
    report.push_str("\nDiagnostic Trace Tail:\n");
    let mut diag_lines: Vec<String> = Vec::new();
    for c in &crashes {
        for d in &c.recent_diagnostics {
            diag_lines.push(format!("[pid={}] {d}", c.pid.unwrap_or(0)));
        }
    }
    for l in &stderr_lines {
        if l.starts_with("[macrun")
            || l.starts_with("[dyld")
            || l.starts_with("[objc")
            || l.starts_with("[mach")
        {
            diag_lines.push(l.clone());
        }
    }
    if diag_lines.is_empty() {
        report.push_str("  (none)\n");
    } else {
        let start = diag_lines.len().saturating_sub(40);
        for d in &diag_lines[start..] {
            report.push_str(&format!("  {d}\n"));
        }
    }

    report.push_str("\nStderr Tail:\n");
    if stderr_lines.is_empty() {
        report.push_str("  (empty)\n");
    } else {
        let start = stderr_lines.len().saturating_sub(40);
        for l in &stderr_lines[start..] {
            report.push_str(&format!("  {l}\n"));
        }
    }

    report.push_str("\nStdout Tail:\n");
    if stdout_lines.is_empty() {
        report.push_str("  (empty)\n");
    } else {
        let start = stdout_lines.len().saturating_sub(40);
        for l in &stdout_lines[start..] {
            report.push_str(&format!("  {l}\n"));
        }
    }

    report.push_str(&format!(
        "\nSaved Report:     {}\n",
        report_path.display()
    ));
    if let Some(ref extra_out) = opts.out_file {
        report.push_str(&format!("Exported Report:  {}\n", extra_out.display()));
    }
    report.push_str("--- END MACRUN CRASH REPORT ---\n");

    let _ = fs::write(&report_path, &report);

    if opts.json_mode {
        let json_out = build_monitored_json(
            &timestamp,
            verdict,
            &target_display,
            bundle_id,
            &exit_desc,
            exit_code,
            term_signal,
            timed_out,
            &report_path,
            audit.as_ref(),
            &crashes,
            &stdout_lines,
            &stderr_lines,
        );
        write_optional_out(opts.out_file.as_deref(), &json_out);
        println!("{json_out}");
    } else {
        write_optional_out(opts.out_file.as_deref(), &report);
        print!("{report}");
    }

    if matches!(
        verdict,
        "CRASHED" | "UNIMPLEMENTED_SYMBOL" | "ABORTED"
    ) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

pub fn run_analyze(
    explicit_prefix: Option<PathBuf>,
    macos_spec: Option<String>,
    raw_target: &str,
    out_file: Option<PathBuf>,
    json_mode: bool,
) -> ExitCode {
    let prefix = PrefixLayout::resolve(explicit_prefix.as_deref());
    let audit = match audit_bundle_deep(&prefix, raw_target) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("macrun analyze: {e}");
            return ExitCode::FAILURE;
        }
    };

    let crash_dir = resolve_crash_base_dir(explicit_prefix.as_deref(), &prefix);
    let recent_crashes = find_recent_crashes(&crash_dir, 10);
    let target_canon = audit
        .target_path
        .canonicalize()
        .unwrap_or_else(|_| audit.target_path.clone());
    let target_name = audit
        .target_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let matching_crashes: Vec<CrashRecord> = recent_crashes
        .into_iter()
        .filter(|c| {
            let exe_match = c.executable.as_deref().is_some_and(|e| {
                let ep = Path::new(e);
                ep == audit.target_path
                    || ep.canonicalize().ok().as_ref() == Some(&target_canon)
                    || ep.file_name().and_then(|s| s.to_str()) == Some(target_name)
                    || audit
                        .bundle_path
                        .as_ref()
                        .is_some_and(|b| ep.starts_with(b))
            });
            exe_match || c.prefix.as_deref() == Some(&*prefix.root.to_string_lossy())
        })
        .collect();

    if json_mode {
        let main_unresolved: usize = audit.main_unresolved.iter().map(|(_, s)| s.len()).sum();
        let plugins_json: Vec<String> = audit
            .plugin_audits
            .iter()
            .map(|p| {
                let unres_groups: Vec<String> = p
                    .unresolved_by_dylib
                    .iter()
                    .map(|(d, syms)| {
                        format!(
                            "{{\"dylib\":{},\"symbols\":[{}]}}",
                            json_escape(d),
                            syms.iter().map(|s| json_escape(s)).collect::<Vec<_>>().join(", ")
                        )
                    })
                    .collect();
                format!(
                    "{{\"path\":{},\"kind\":{},\"total_imports\":{},\"resolved_total\":{},\"unresolved_count\":{},\"missing_dylibs\":[{}],\"unresolved_by_dylib\":[{}]}}",
                    json_escape(&p.relative_path),
                    json_escape(p.kind),
                    p.total_imports,
                    p.resolved_total,
                    p.unresolved_count,
                    p.missing_dylibs.iter().map(|m| json_escape(m)).collect::<Vec<_>>().join(", "),
                    unres_groups.join(", ")
                )
            })
            .collect();
        let crashes_json: Vec<String> = matching_crashes
            .iter()
            .map(|c| {
                format!(
                    "{{\"file\":{},\"kind\":{},\"pid\":{},\"signal\":{},\"reason\":{}}}",
                    json_escape(&c.file_path.display().to_string()),
                    json_escape(&c.kind),
                    c.pid.map(|p| p.to_string()).unwrap_or_else(|| "null".to_string()),
                    c.signal.as_deref().map(json_escape).unwrap_or_else(|| "null".to_string()),
                    c.reason.as_deref().map(json_escape).unwrap_or_else(|| "null".to_string())
                )
            })
            .collect();

        let json = format!(
            "{{\n\
             \x20 \"target\": {},\n\
             \x20 \"bundle_path\": {},\n\
             \x20 \"bundle_id\": {},\n\
             \x20 \"main_arch\": {},\n\
             \x20 \"main_total_imports\": {},\n\
             \x20 \"main_resolved_bundled\": {},\n\
             \x20 \"main_resolved_thunks\": {},\n\
             \x20 \"main_unresolved_count\": {},\n\
             \x20 \"plugins\": [{}],\n\
             \x20 \"recent_crashes\": [{}]\n\
             }}",
            json_escape(&audit.target_path.display().to_string()),
            audit
                .bundle_path
                .as_ref()
                .map(|b| json_escape(&b.display().to_string()))
                .unwrap_or_else(|| "null".to_string()),
            audit
                .bundle_id
                .as_deref()
                .map(json_escape)
                .unwrap_or_else(|| "null".to_string()),
            json_escape(&audit.main_arch),
            audit.main_total_imports,
            audit.main_resolved_bundled,
            audit.main_resolved_thunks,
            main_unresolved,
            plugins_json.join(", "),
            crashes_json.join(", "),
        );
        write_optional_out(out_file.as_deref(), &json);
        println!("{json}");
        return ExitCode::SUCCESS;
    }

    let mut out = String::new();
    out.push_str(&format!(
        "macrun deep analysis: {}\n",
        audit
            .bundle_name
            .as_deref()
            .unwrap_or_else(|| raw_target)
    ));
    if let Some(ref bp) = audit.bundle_path {
        out.push_str(&format!("  Bundle:           {}\n", bp.display()));
    }
    out.push_str(&format!(
        "  Bundle ID:        {}\n",
        audit.bundle_id.as_deref().unwrap_or("unknown")
    ));
    out.push_str(&format!("  Crash Dir:        {}\n", crash_dir.display()));

    append_host_and_prefix_section(&mut out, &prefix, macos_spec.as_deref());
    append_audit_section(&mut out, &audit);
    append_crash_records_section(&mut out, &matching_crashes);

    write_optional_out(out_file.as_deref(), &out);
    print!("{out}");
    ExitCode::SUCCESS
}

pub fn format_doctor_summary(prefix: Option<&PrefixLayout>, crash_dirs: &[PathBuf]) -> (String, bool, Vec<CrashRecord>) {
    let mut out = String::new();
    out.push_str("macrun host environment check:\n");
    out.push_str(&format!("  Host arch:      {}\n", env::consts::ARCH));
    out.push_str(&format!("  Host OS:        {}\n", env::consts::OS));

    let resolver = LibSystemResolver::new();
    out.push_str(&format!(
        "  Native thunks:  {} registered (libSystem, libobjc, CoreFoundation, libdispatch, C++ ABI)\n",
        resolver.symbol_count()
    ));
    out.push_str(&format!(
        "  Host libz:      {}\n",
        if resolver.has_host_libz() {
            "OK (libz.so.1 bridged)"
        } else {
            "not found"
        }
    ));
    out.push_str(&format!(
        "  Host libc++:    {}\n",
        if resolver.has_host_libcxx() {
            "OK (libc++.so.1 bridged)"
        } else {
            "not installed (optional: install libcxx/libc++ for native C++ std::__1 bridging)"
        }
    ));

    let targets = darwin_prefix::detect_runner_targets();
    if targets.is_empty() {
        out.push_str("  Runners found:  none detected (pass --target to `macrun integrate`)\n");
    } else {
        out.push_str("  Runner targets:\n");
        for (label, dir) in &targets {
            let installed = dir.join("bin").join("macrun-bin").is_file();
            out.push_str(&format!(
                "    - {:<18} {} [{}]\n",
                label,
                dir.display(),
                if installed { "installed" } else { "available" }
            ));
        }
    }

    if let Ok(versions) = darwin_prefix::MacOsVersionEnv::list(None) {
        if !versions.is_empty() {
            out.push_str(&format!(
                "  macOS versions ({}):\n",
                darwin_prefix::default_versions_dir().display()
            ));
            for v in &versions {
                out.push_str(&format!(
                    "    - {:<14} macOS {} ({}, Darwin {}, Build {})\n",
                    v.id,
                    v.profile.product_version(),
                    v.profile.marketing_name,
                    v.profile.darwin_release,
                    v.profile.build_version
                ));
            }
        }
    }

    if let Some(p) = prefix {
        if p.macos_root().is_dir() {
            let prof = p.read_version_profile();
            out.push_str(&format!(
                "  Active prefix:  {} (macOS {} {})\n",
                p.root.display(),
                prof.product_version(),
                prof.marketing_name
            ));
        }
    }

    let (sud_ok, sud_desc) = sud_status_summary();
    #[cfg(target_arch = "x86_64")]
    {
        if sud_ok {
            out.push_str(&format!("  Linux SUD:      {sud_desc}\n"));
            out.push_str("  x86_64 backend: READY\n");
            out.push_str("  arm64 backend:  seam ready (CPU translator not yet attached)\n");
        } else {
            out.push_str(&format!("  Linux SUD:      {sud_desc}\n"));
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        out.push_str("  x86_64 native backend requires an x86_64 Linux host.\n");
    }

    let mut crashes = Vec::new();
    for dir in crash_dirs {
        for c in find_recent_crashes(dir, 10) {
            if !crashes.iter().any(|existing: &CrashRecord| existing.file_path == c.file_path) {
                crashes.push(c);
            }
        }
    }

    if crashes.is_empty() {
        out.push_str("  Recent Crashes: none\n");
    } else {
        out.push_str(&format!("  Recent Crashes: {} file(s) found\n", crashes.len()));
        for c in crashes.iter().take(5) {
            let exe = c
                .executable
                .as_deref()
                .and_then(|p| Path::new(p).file_name().and_then(|n| n.to_str()))
                .unwrap_or("unknown");
            let detail = c
                .reason
                .as_deref()
                .or(c.signal.as_deref())
                .unwrap_or(&c.kind);
            out.push_str(&format!(
                "    - {} [{}] {} ({})\n",
                c.file_path.display(),
                c.kind,
                exe,
                detail
            ));
        }
    }

    (out, sud_ok, crashes)
}

pub fn run_doctor_extended(
    explicit_prefix: Option<PathBuf>,
    target: Option<String>,
    monitor: bool,
    latest: bool,
    timeout_secs: Option<u64>,
    out_file: Option<PathBuf>,
    json_mode: bool,
) -> ExitCode {
    if monitor {
        let Some(t) = target else {
            eprintln!("macrun doctor --monitor requires --target <app> (or a positional app target)");
            return ExitCode::FAILURE;
        };
        return run_monitored_session(MonitorOptions {
            explicit_prefix,
            macos_spec: None,
            target: t,
            target_args: Vec::new(),
            timeout_secs,
            out_file,
            json_mode,
            trace_syscalls: false,
            verbose: false,
        });
    }

    let prefix = PrefixLayout::resolve(explicit_prefix.as_deref());
    let crash_dirs = collect_candidate_crash_dirs(explicit_prefix.as_deref(), &prefix);

    if latest {
        if let Some(artifact) = find_latest_session_or_crash(&crash_dirs) {
            match artifact {
                LatestArtifact::SessionReport {
                    report_path,
                    report_text,
                    crash_count,
                } => {
                    if json_mode {
                        let json = format!(
                            "{{\n\
                             \x20 \"found\": true,\n\
                             \x20 \"source\": \"session_report\",\n\
                             \x20 \"report_file\": {},\n\
                             \x20 \"crash_count\": {},\n\
                             \x20 \"report_text\": {}\n\
                             }}",
                            json_escape(&report_path.display().to_string()),
                            crash_count,
                            json_escape(&report_text)
                        );
                        write_optional_out(out_file.as_deref(), &json);
                        println!("{json}");
                    } else {
                        write_optional_out(out_file.as_deref(), &report_text);
                        print!("{report_text}");
                    }
                    return ExitCode::SUCCESS;
                }
                LatestArtifact::RawCrash { crash } => {
                    let ts = format_utc_timestamp(unix_secs_now());
                    let verdict = if crash.kind == "UNRESOLVED_SYMBOL"
                        || crash
                            .reason
                            .as_deref()
                            .is_some_and(|r| r.contains("unimplemented macOS symbol"))
                    {
                        "UNIMPLEMENTED_SYMBOL"
                    } else if crash
                        .signal
                        .as_deref()
                        .is_some_and(|s| s.starts_with("SIGABRT"))
                    {
                        "ABORTED"
                    } else {
                        "CRASHED"
                    };

                    if json_mode {
                        let json = format!(
                            "{{\n\
                             \x20 \"found\": true,\n\
                             \x20 \"source\": \"crash_file\",\n\
                             \x20 \"verdict\": {},\n\
                             \x20 \"crash_file\": {},\n\
                             \x20 \"kind\": {},\n\
                             \x20 \"pid\": {},\n\
                             \x20 \"executable\": {},\n\
                             \x20 \"signal\": {},\n\
                             \x20 \"fault_address\": {},\n\
                             \x20 \"reason\": {},\n\
                             \x20 \"backtrace\": [{}]\n\
                             }}",
                            json_escape(verdict),
                            json_escape(&crash.file_path.display().to_string()),
                            json_escape(&crash.kind),
                            crash
                                .pid
                                .map(|p| p.to_string())
                                .unwrap_or_else(|| "null".to_string()),
                            crash
                                .executable
                                .as_deref()
                                .map(json_escape)
                                .unwrap_or_else(|| "null".to_string()),
                            crash
                                .signal
                                .as_deref()
                                .map(json_escape)
                                .unwrap_or_else(|| "null".to_string()),
                            crash
                                .fault_address
                                .as_deref()
                                .map(json_escape)
                                .unwrap_or_else(|| "null".to_string()),
                            crash
                                .reason
                                .as_deref()
                                .map(json_escape)
                                .unwrap_or_else(|| "null".to_string()),
                            crash
                                .backtrace
                                .iter()
                                .map(|b| json_escape(b))
                                .collect::<Vec<_>>()
                                .join(", ")
                        );
                        write_optional_out(out_file.as_deref(), &json);
                        println!("{json}");
                        return ExitCode::SUCCESS;
                    }

                    let mut report = String::new();
                    report.push_str("--- BEGIN MACRUN CRASH REPORT ---\n");
                    report.push_str(&format!("Timestamp:        {ts}\n"));
                    report.push_str(&format!("Verdict:          {verdict}\n"));
                    report.push_str(&format!(
                        "Target App:       {}\n",
                        crash.executable.as_deref().unwrap_or("unknown")
                    ));
                    report.push_str(&format!(
                        "Exit / Signal:    {}\n",
                        crash.signal.as_deref().unwrap_or(&crash.kind)
                    ));
                    append_host_and_prefix_section(&mut report, &prefix, None);
                    let records = vec![crash.clone()];
                    append_crash_records_section(&mut report, &records);
                    report.push_str(&format!(
                        "\nSaved Report:     {}\n",
                        crash.file_path.display()
                    ));
                    report.push_str("--- END MACRUN CRASH REPORT ---\n");
                    write_optional_out(out_file.as_deref(), &report);
                    print!("{report}");
                    return ExitCode::SUCCESS;
                }
            }
        }

        // 0 crash reports recorded
        let (mut summary, _, _) = format_doctor_summary(Some(&prefix), &crash_dirs);
        summary.push_str("\nNo crash reports recorded.\n");
        if json_mode {
            let resolver = LibSystemResolver::new();
            let (sud_ok, _) = sud_status_summary();
            let json = format!(
                "{{\n\
                 \x20 \"found\": false,\n\
                 \x20 \"arch\": {},\n\
                 \x20 \"os\": {},\n\
                 \x20 \"sud_supported\": {},\n\
                 \x20 \"native_thunks\": {},\n\
                 \x20 \"crash_reports\": [],\n\
                 \x20 \"message\": \"No crash reports recorded.\"\n\
                 }}",
                json_escape(env::consts::ARCH),
                json_escape(env::consts::OS),
                sud_ok,
                resolver.symbol_count()
            );
            write_optional_out(out_file.as_deref(), &json);
            println!("{json}");
        } else {
            write_optional_out(out_file.as_deref(), &summary);
            print!("{summary}");
        }
        return ExitCode::SUCCESS;
    }

    let (summary, sud_ok, crashes) = format_doctor_summary(Some(&prefix), &crash_dirs);
    if json_mode {
        let resolver = LibSystemResolver::new();
        let crashes_json: Vec<String> = crashes
            .iter()
            .map(|c| {
                format!(
                    "{{\"file\":{},\"kind\":{},\"pid\":{},\"executable\":{},\"reason\":{}}}",
                    json_escape(&c.file_path.display().to_string()),
                    json_escape(&c.kind),
                    c.pid.map(|p| p.to_string()).unwrap_or_else(|| "null".to_string()),
                    c.executable.as_deref().map(json_escape).unwrap_or_else(|| "null".to_string()),
                    c.reason.as_deref().map(json_escape).unwrap_or_else(|| "null".to_string()),
                )
            })
            .collect();
        let json = format!(
            "{{\n\
             \x20 \"arch\": {},\n\
             \x20 \"os\": {},\n\
             \x20 \"sud_supported\": {},\n\
             \x20 \"host_libz\": {},\n\
             \x20 \"host_libcxx\": {},\n\
             \x20 \"native_thunks\": {},\n\
             \x20 \"recent_crashes\": [{}]\n\
             }}",
            json_escape(env::consts::ARCH),
            json_escape(env::consts::OS),
            sud_ok,
            resolver.has_host_libz(),
            resolver.has_host_libcxx(),
            resolver.symbol_count(),
            crashes_json.join(", ")
        );
        write_optional_out(out_file.as_deref(), &json);
        println!("{json}");
    } else {
        write_optional_out(out_file.as_deref(), &summary);
        print!("{summary}");
    }

    if sud_ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}

#[cfg(test)]
mod tests {
    use super::describe_display_backend;
    use darwin_prefix::DisplayBackendMode;

    #[test]
    fn display_backend_description_follows_env_then_prefix_then_auto() {
        let auto_wl = describe_display_backend(DisplayBackendMode::Auto, None, Some("wayland-1"), Some(":0"));
        assert!(auto_wl.starts_with("wayland (requested=auto, source=prefix, prefix=auto;"), "{auto_wl}");

        let auto_x11 = describe_display_backend(DisplayBackendMode::Auto, None, None, Some(":0"));
        assert!(auto_x11.starts_with("x11 (requested=auto"), "{auto_x11}");

        let prefix_x11 = describe_display_backend(DisplayBackendMode::X11, None, Some("wayland-1"), Some(":0"));
        assert!(prefix_x11.starts_with("x11 (requested=x11, source=prefix, prefix=x11;"), "{prefix_x11}");

        let env_wl = describe_display_backend(DisplayBackendMode::X11, Some(("MACRUN_BACKEND", "Wayland")), Some("wayland-1"), Some(":0"));
        assert!(env_wl.starts_with("wayland (requested=wayland, source=MACRUN_BACKEND, prefix=x11;"), "{env_wl}");

        let missing = describe_display_backend(DisplayBackendMode::Wayland, None, None, Some(":0"));
        assert!(missing.starts_with("headless (no WAYLAND_DISPLAY)"), "{missing}");

        let none = describe_display_backend(DisplayBackendMode::Auto, None, Some(""), None);
        assert!(none.starts_with("headless (requested=auto") && none.contains("WAYLAND_DISPLAY=unset, DISPLAY=unset"), "{none}");
    }
}
