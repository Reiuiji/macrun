use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::fs;
use std::io::{ErrorKind, Read};
use std::net::{Ipv4Addr, Ipv6Addr};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_FDS_PER_PID: usize = 256;
const MAX_CRASH_FILES: usize = 3;
const MAX_CRASH_FILE_BYTES: usize = 16 * 1024;
const MAX_ENVIRON_BYTES: usize = 128 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SessionMetadata {
    pub session_id: u64,
    pub pid: u32,
    pub app_name: String,
    pub prefix_name: String,
    pub prefix_root: PathBuf,
    pub command: String,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub exit_status: Option<String>,
    pub elapsed_secs: Option<u64>,
}

#[derive(Debug, Clone, Default)]
pub struct CaptureInput {
    pub app_name: Option<String>,
    pub prefix_name: Option<String>,
    pub prefix_root: Option<PathBuf>,
    pub active_session: Option<SessionMetadata>,
    pub last_session: Option<SessionMetadata>,
    pub session_logs: Vec<String>,
    pub last_report: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcStat {
    pub pid: u32,
    pub comm: String,
    pub state: char,
    pub ppid: u32,
    pub pgid: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadSnapshot {
    pub tid: u32,
    pub comm: String,
    pub state: Option<char>,
    pub wchan: String,
    pub syscall: String,
    pub stack: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FdEntry {
    pub fd: u32,
    pub target: String,
    pub socket_inode: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProcessSnapshot {
    pub pid: u32,
    pub ppid: u32,
    pub pgid: u32,
    pub state: char,
    pub comm: String,
    pub vm_rss: Option<String>,
    pub cmdline: String,
    pub threads: Vec<ThreadSnapshot>,
    pub fds: Vec<FdEntry>,
    pub total_fd_count: usize,
    pub fds_truncated: bool,
    pub environ: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetSocketEntry {
    pub proto: String,
    pub local_addr: String,
    pub remote_addr: String,
    pub state_code: u8,
    pub state_name: String,
    pub uid: u32,
    pub inode: u64,
    pub owned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnixSocketEntry {
    pub sock_type: String,
    pub state: String,
    pub inode: u64,
    pub path: String,
    pub owned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashFileEntry {
    pub path: PathBuf,
    pub modified_utc: String,
    pub size_bytes: u64,
    pub content: String,
    pub truncated: bool,
}

/// Format a `SystemTime` as `YYYY-MM-DDTHH:MM:SSZ` in UTC without external crates.
pub fn format_system_time_utc(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format_unix_secs_utc(secs)
}

pub fn format_unix_secs_utc(secs: u64) -> String {
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let hour = rem / 3_600;
    let minute = (rem % 3_600) / 60;
    let second = rem % 60;

    // Howard Hinnant's civil_from_days algorithm (days since 1970-01-01).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = mp + if mp < 10 { 3 } else { -9 };
    let year = y + if m <= 2 { 1 } else { 0 };

    format!("{year:04}-{m:02}-{d:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// Parse `/proc/<pid>/stat` safely using `rfind(')')` so process names containing
/// spaces or parentheses do not misalign fields.
pub fn parse_proc_stat_line(line: &str) -> Option<ProcStat> {
    let trimmed = line.trim();
    let lparen = trimmed.find('(')?;
    let rparen = trimmed.rfind(')')?;
    if lparen >= rparen {
        return None;
    }
    let pid = trimmed[..lparen].trim().parse::<u32>().ok()?;
    let comm = trimmed[lparen + 1..rparen].to_string();
    let rest: Vec<&str> = trimmed[rparen + 1..].split_whitespace().collect();
    let state = rest.first()?.chars().next()?;
    let ppid = rest.get(1)?.parse::<u32>().ok()?;
    let pgid = rest.get(2)?.parse::<u32>().ok()?;
    Some(ProcStat {
        pid,
        comm,
        state,
        ppid,
        pgid,
    })
}

pub fn tcp_state_name(code: u8) -> &'static str {
    match code {
        0x01 => "ESTABLISHED",
        0x02 => "SYN_SENT",
        0x03 => "SYN_RECV",
        0x04 => "FIN_WAIT1",
        0x05 => "FIN_WAIT2",
        0x06 => "TIME_WAIT",
        0x07 => "CLOSE",
        0x08 => "CLOSE_WAIT",
        0x09 => "LAST_ACK",
        0x0A => "LISTEN",
        0x0B => "CLOSING",
        0x0C => "NEW_SYN_RECV",
        _ => "UNKNOWN",
    }
}

fn decode_proc_ipv4_port(token: &str) -> Option<String> {
    let (ip_hex, port_hex) = token.split_once(':')?;
    if ip_hex.len() != 8
        || !ip_hex.is_ascii()
        || !ip_hex.bytes().all(|b| b.is_ascii_hexdigit())
        || port_hex.is_empty()
        || port_hex.len() > 4
        || !port_hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let raw_ip = u32::from_str_radix(ip_hex, 16).ok()?;
    let ip = Ipv4Addr::from(raw_ip.to_le_bytes());
    let port = u16::from_str_radix(port_hex, 16).ok()?;
    Some(format!("{ip}:{port}"))
}

fn decode_proc_ipv6_port(token: &str) -> Option<String> {
    let (ip_hex, port_hex) = token.split_once(':')?;
    if ip_hex.len() != 32
        || !ip_hex.is_ascii()
        || !ip_hex.bytes().all(|b| b.is_ascii_hexdigit())
        || port_hex.is_empty()
        || port_hex.len() > 4
        || !port_hex.bytes().all(|b| b.is_ascii_hexdigit())
    {
        return None;
    }
    let mut bytes = [0u8; 16];
    for (idx, chunk_bytes) in bytes.chunks_exact_mut(4).enumerate() {
        let start = idx * 8;
        let word = u32::from_str_radix(&ip_hex[start..start + 8], 16).ok()?;
        chunk_bytes.copy_from_slice(&word.to_le_bytes());
    }
    let ip = Ipv6Addr::from(bytes);
    let port = u16::from_str_radix(port_hex, 16).ok()?;
    Some(format!("[{ip}]:{port}"))
}

/// Parse `/proc/<pid>/net/{tcp,tcp6,udp,udp6}` table contents into structured socket entries.
pub fn parse_proc_net_table(
    content: &str,
    proto: &str,
    is_v6: bool,
    owned_inodes: &HashSet<u64>,
) -> Vec<NetSocketEntry> {
    let mut entries = Vec::new();
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("sl") {
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 10 || !fields[0].ends_with(':') {
            continue;
        }
        let local_addr = if is_v6 {
            decode_proc_ipv6_port(fields[1])
        } else {
            decode_proc_ipv4_port(fields[1])
        };
        let remote_addr = if is_v6 {
            decode_proc_ipv6_port(fields[2])
        } else {
            decode_proc_ipv4_port(fields[2])
        };
        let (Some(local_addr), Some(remote_addr)) = (local_addr, remote_addr) else {
            continue;
        };
        let Ok(state_code) = u8::from_str_radix(fields[3], 16) else {
            continue;
        };
        let uid = fields[7].parse::<u32>().unwrap_or(0);
        let inode = fields[9].parse::<u64>().unwrap_or(0);
        let owned = inode != 0 && owned_inodes.contains(&inode);
        let state_name = if proto.starts_with("udp") && state_code == 0x07 {
            "UNCONNECTED".to_string()
        } else {
            tcp_state_name(state_code).to_string()
        };
        entries.push(NetSocketEntry {
            proto: proto.to_string(),
            local_addr,
            remote_addr,
            state_code,
            state_name,
            uid,
            inode,
            owned,
        });
    }
    entries
}

fn unix_type_name(hex: &str) -> &'static str {
    match u16::from_str_radix(hex, 16).unwrap_or(0) {
        1 => "STREAM",
        2 => "DGRAM",
        3 => "RAW",
        4 => "RDM",
        5 => "SEQPACKET",
        _ => "OTHER",
    }
}

fn unix_state_name(hex: &str) -> &'static str {
    match u16::from_str_radix(hex, 16).unwrap_or(0) {
        1 => "UNCONNECTED",
        2 => "CONNECTING",
        3 => "CONNECTED",
        4 => "DISCONNECTING",
        _ => "UNKNOWN",
    }
}

/// Parse `/proc/<pid>/net/unix` table contents.
pub fn parse_proc_unix_table(
    content: &str,
    owned_inodes: &HashSet<u64>,
) -> Vec<UnixSocketEntry> {
    let mut entries = Vec::new();
    for raw_line in content.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with("Num") {
            continue;
        }
        let mut iter = line.split_whitespace();
        let Some(num) = iter.next() else { continue };
        if !num.ends_with(':') {
            continue;
        }
        let Some(_refcnt) = iter.next() else { continue };
        let Some(_proto) = iter.next() else { continue };
        let Some(_flags) = iter.next() else { continue };
        let Some(sock_type_hex) = iter.next() else { continue };
        let Some(st_hex) = iter.next() else { continue };
        let Some(inode_str) = iter.next() else { continue };
        let Ok(inode) = inode_str.parse::<u64>() else {
            continue;
        };
        let path_parts: Vec<&str> = iter.collect();
        let path = path_parts.join(" ");
        let owned = inode != 0 && owned_inodes.contains(&inode);
        entries.push(UnixSocketEntry {
            sock_type: unix_type_name(sock_type_hex).to_string(),
            state: unix_state_name(st_hex).to_string(),
            inode,
            path,
            owned,
        });
    }
    entries
}

pub fn is_sensitive_env_key(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    const SENSITIVE_MARKERS: &[&str] = &[
        "TOKEN",
        "SECRET",
        "PASSWORD",
        "PASSWD",
        "API_KEY",
        "AUTH",
        "CREDENTIAL",
        "PRIVATE_KEY",
    ];
    SENSITIVE_MARKERS.iter().any(|m| upper.contains(m))
}

pub fn redact_env_pair(key: &str, val: &str) -> (String, String) {
    if is_sensitive_env_key(key) {
        (key.to_string(), "<REDACTED>".to_string())
    } else {
        (key.to_string(), val.to_string())
    }
}

pub fn parse_proc_environ(bytes: &[u8]) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    for chunk in bytes.split(|&b| b == 0) {
        if chunk.is_empty() {
            continue;
        }
        let text = String::from_utf8_lossy(chunk);
        if let Some((k, v)) = text.split_once('=') {
            pairs.push(redact_env_pair(k, v));
        }
    }
    pairs.sort_by(|a, b| a.0.cmp(&b.0));
    pairs
}

fn parse_socket_inode(target: &str) -> Option<u64> {
    let rest = target.strip_prefix("socket:[")?.strip_suffix(']')?;
    rest.parse::<u64>().ok()
}

fn read_text_lossy(path: &Path) -> Result<String, std::io::Error> {
    let bytes = fs::read(path)?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

fn format_read_err(err: &std::io::Error, kind: &str) -> String {
    if err.kind() == ErrorKind::PermissionDenied {
        format!("({kind} unreadable: EACCES)")
    } else {
        format!("({kind} unreadable: {err})")
    }
}

fn read_bounded_bytes(path: &Path, max_bytes: usize) -> Result<(Vec<u8>, bool), std::io::Error> {
    let file = fs::File::open(path)?;
    let mut buf = Vec::new();
    let mut handle = file.take((max_bytes + 1) as u64);
    handle.read_to_end(&mut buf)?;
    let truncated = buf.len() > max_bytes;
    if truncated {
        buf.truncate(max_bytes);
    }
    Ok((buf, truncated))
}

fn read_vm_rss(proc_pid: &Path) -> Option<String> {
    let status = read_text_lossy(&proc_pid.join("status")).ok()?;
    for line in status.lines() {
        if let Some(rest) = line.strip_prefix("VmRSS:") {
            return Some(rest.trim().to_string());
        }
    }
    None
}

fn read_cmdline(proc_pid: &Path) -> String {
    match fs::read(proc_pid.join("cmdline")) {
        Ok(bytes) if !bytes.is_empty() => {
            let parts: Vec<String> = bytes
                .split(|&b| b == 0)
                .filter(|p| !p.is_empty())
                .map(|p| String::from_utf8_lossy(p).into_owned())
                .collect();
            if parts.is_empty() {
                "(empty)".to_string()
            } else {
                parts.join(" ")
            }
        }
        Ok(_) => "(kernel/zombie or empty cmdline)".to_string(),
        Err(e) => format_read_err(&e, "cmdline"),
    }
}

fn read_threads(proc_pid: &Path) -> Vec<ThreadSnapshot> {
    let task_dir = proc_pid.join("task");
    let Ok(entries) = fs::read_dir(&task_dir) else {
        return Vec::new();
    };
    let mut tids: Vec<u32> = entries
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .collect();
    tids.sort_unstable();

    let mut threads = Vec::with_capacity(tids.len());
    for tid in tids {
        let tdir = task_dir.join(tid.to_string());
        let comm = read_text_lossy(&tdir.join("comm"))
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|e| format_read_err(&e, "comm"));
        let state = read_text_lossy(&tdir.join("stat"))
            .ok()
            .and_then(|s| parse_proc_stat_line(&s))
            .map(|st| st.state);
        let wchan = read_text_lossy(&tdir.join("wchan"))
            .map(|s| {
                let t = s.trim();
                if t.is_empty() { "0".to_string() } else { t.to_string() }
            })
            .unwrap_or_else(|e| format_read_err(&e, "wchan"));
        let syscall = read_text_lossy(&tdir.join("syscall"))
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|e| format_read_err(&e, "syscall"));
        let stack = read_text_lossy(&tdir.join("stack"))
            .map(|s| {
                let t = s.trim();
                if t.is_empty() {
                    "(empty kernel stack)".to_string()
                } else {
                    t.lines().map(|l| l.trim()).collect::<Vec<_>>().join(" <- ")
                }
            })
            .unwrap_or_else(|e| format_read_err(&e, "kernel stack"));

        threads.push(ThreadSnapshot {
            tid,
            comm,
            state,
            wchan,
            syscall,
            stack,
        });
    }
    threads
}

fn read_fds(proc_pid: &Path) -> (Vec<FdEntry>, usize, bool, HashSet<u64>) {
    let fd_dir = proc_pid.join("fd");
    let Ok(entries) = fs::read_dir(&fd_dir) else {
        return (Vec::new(), 0, false, HashSet::new());
    };
    let mut fd_nums: Vec<u32> = entries
        .flatten()
        .filter_map(|e| e.file_name().to_str()?.parse::<u32>().ok())
        .collect();
    fd_nums.sort_unstable();

    let total_fd_count = fd_nums.len();
    let truncated = total_fd_count > MAX_FDS_PER_PID;
    let mut owned_inodes = HashSet::new();
    let mut parsed = Vec::with_capacity(fd_nums.len().min(MAX_FDS_PER_PID));

    for (idx, fd) in fd_nums.into_iter().enumerate() {
        let link_path = fd_dir.join(fd.to_string());
        let target = match fs::read_link(&link_path) {
            Ok(t) => t.display().to_string(),
            Err(e) => format_read_err(&e, "fd"),
        };
        let socket_inode = parse_socket_inode(&target);
        if let Some(inode) = socket_inode {
            owned_inodes.insert(inode);
        }
        if idx < MAX_FDS_PER_PID {
            parsed.push(FdEntry {
                fd,
                target,
                socket_inode,
            });
        }
    }

    (parsed, total_fd_count, truncated, owned_inodes)
}

fn scan_proc_stats(proc_root: &Path) -> HashMap<u32, ProcStat> {
    let mut map = HashMap::new();
    let Ok(entries) = fs::read_dir(proc_root) else {
        return map;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        if let Ok(stat_str) = read_text_lossy(&entry.path().join("stat")) {
            if let Some(st) = parse_proc_stat_line(&stat_str) {
                map.insert(pid, st);
            }
        }
    }
    map
}

fn read_task_children(proc_pid: &Path) -> Vec<u32> {
    let mut out = Vec::new();
    let task_dir = proc_pid.join("task");
    let Ok(entries) = fs::read_dir(task_dir) else {
        return out;
    };
    for entry in entries.flatten() {
        if let Ok(children_str) = read_text_lossy(&entry.path().join("children")) {
            for tok in children_str.split_whitespace() {
                if let Ok(cpid) = tok.parse::<u32>() {
                    out.push(cpid);
                }
            }
        }
    }
    out
}

/// Collect a recursive process tree from `proc_root` starting from `root_pids`,
/// combining `/proc/<pid>/task/*/children` AND a `/proc/*/stat` PPID scan.
pub fn collect_process_tree_from_proc(
    proc_root: &Path,
    root_pids: &[u32],
) -> (Vec<ProcessSnapshot>, HashSet<u64>) {
    let all_stats = scan_proc_stats(proc_root);
    let mut ppid_children: HashMap<u32, Vec<u32>> = HashMap::new();
    for st in all_stats.values() {
        ppid_children.entry(st.ppid).or_default().push(st.pid);
    }

    let mut visited = HashSet::new();
    let mut ordered_pids = Vec::new();
    let mut queue = VecDeque::new();
    for &pid in root_pids {
        if visited.insert(pid) {
            queue.push_back(pid);
        }
    }

    while let Some(pid) = queue.pop_front() {
        let proc_pid = proc_root.join(pid.to_string());
        if !proc_pid.exists() {
            continue;
        }
        ordered_pids.push(pid);

        let mut children = BTreeSet::new();
        for c in read_task_children(&proc_pid) {
            children.insert(c);
        }
        if let Some(pp_kids) = ppid_children.get(&pid) {
            for &c in pp_kids {
                children.insert(c);
            }
        }
        for c in children {
            if visited.insert(c) {
                queue.push_back(c);
            }
        }
    }

    let mut processes = Vec::with_capacity(ordered_pids.len());
    let mut owned_inodes = HashSet::new();

    for pid in ordered_pids {
        let proc_pid = proc_root.join(pid.to_string());
        let stat = all_stats.get(&pid).cloned().or_else(|| {
            read_text_lossy(&proc_pid.join("stat"))
                .ok()
                .and_then(|s| parse_proc_stat_line(&s))
        });
        let Some(st) = stat else {
            continue;
        };
        let vm_rss = read_vm_rss(&proc_pid);
        let cmdline = read_cmdline(&proc_pid);
        let threads = read_threads(&proc_pid);
        let (fds, total_fd_count, fds_truncated, pid_inodes) = read_fds(&proc_pid);
        owned_inodes.extend(pid_inodes);

        let environ = match read_bounded_bytes(&proc_pid.join("environ"), MAX_ENVIRON_BYTES) {
            Ok((bytes, _)) => parse_proc_environ(&bytes),
            Err(_) => Vec::new(),
        };

        processes.push(ProcessSnapshot {
            pid,
            ppid: st.ppid,
            pgid: st.pgid,
            state: st.state,
            comm: st.comm,
            vm_rss,
            cmdline,
            threads,
            fds,
            total_fd_count,
            fds_truncated,
            environ,
        });
    }

    (processes, owned_inodes)
}

/// Fallback scan for orphaned/external `macrun` or prefix processes in `proc_root`,
/// excluding `self_pid` (typically `std::process::id()`).
pub fn find_matching_pids_in_proc(
    proc_root: &Path,
    prefix_root: &Path,
    self_pid: u32,
) -> Vec<u32> {
    let prefix_str = prefix_root.to_string_lossy();
    let expected_crash_dir = format!("MACRUN_CRASH_DIR={}", prefix_root.join("crashes").display());
    let mut pids = Vec::new();

    let Ok(entries) = fs::read_dir(proc_root) else {
        return pids;
    };
    for entry in entries.flatten() {
        let Some(name) = entry.file_name().to_str().map(str::to_string) else {
            continue;
        };
        let Ok(pid) = name.parse::<u32>() else {
            continue;
        };
        if pid == self_pid {
            continue;
        }
        let proc_pid = entry.path();
        let cmdline_matched = fs::read(proc_pid.join("cmdline"))
            .map(|b| {
                let s = String::from_utf8_lossy(&b);
                !prefix_str.is_empty() && s.contains(prefix_str.as_ref())
            })
            .unwrap_or(false);
        if cmdline_matched {
            pids.push(pid);
            continue;
        }
        let env_matched = read_bounded_bytes(&proc_pid.join("environ"), MAX_ENVIRON_BYTES)
            .map(|(b, _)| {
                b.split(|&c| c == 0)
                    .any(|entry_bytes| String::from_utf8_lossy(entry_bytes) == expected_crash_dir)
            })
            .unwrap_or(false);
        if env_matched {
            pids.push(pid);
        }
    }
    pids.sort_unstable();
    pids
}

pub fn default_global_crash_dir() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
        let trimmed = xdg.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed).join("macrun").join("crashes"));
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        let trimmed = home.trim();
        if !trimmed.is_empty() {
            return Some(
                PathBuf::from(trimmed)
                    .join(".local")
                    .join("share")
                    .join("macrun")
                    .join("crashes"),
            );
        }
    }
    None
}

/// Scan crash directories ordered newest-first, returning up to `max_files` entries,
/// each bounded at `max_bytes_per_file`.
pub fn scan_crash_reports(
    dirs: &[PathBuf],
    max_files: usize,
    max_bytes_per_file: usize,
) -> Vec<CrashFileEntry> {
    let mut seen_dirs = HashSet::new();
    let mut seen_files = HashSet::new();
    let mut candidates: Vec<(SystemTime, PathBuf, u64)> = Vec::new();

    for dir in dirs {
        let canon_dir = fs::canonicalize(dir).unwrap_or_else(|_| dir.clone());
        if !seen_dirs.insert(canon_dir) {
            continue;
        }
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let canon_file = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
            if !seen_files.insert(canon_file) {
                continue;
            }
            let Ok(meta) = entry.metadata() else {
                continue;
            };
            let mtime = meta.modified().unwrap_or(UNIX_EPOCH);
            candidates.push((mtime, path, meta.len()));
        }
    }

    candidates.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    let mut out = Vec::new();
    for (mtime, path, size_bytes) in candidates.into_iter().take(max_files) {
        let (content, truncated) = match read_bounded_bytes(&path, max_bytes_per_file) {
            Ok((bytes, trunc)) => (String::from_utf8_lossy(&bytes).into_owned(), trunc),
            Err(e) => (format_read_err(&e, "crash report"), false),
        };
        out.push(CrashFileEntry {
            path,
            modified_utc: format_system_time_utc(mtime),
            size_bytes,
            content,
            truncated,
        });
    }
    out
}

fn collect_host_env_summary() -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let exact_keys = [
        "DISPLAY",
        "WAYLAND_DISPLAY",
        "XDG_SESSION_TYPE",
        "XDG_RUNTIME_DIR",
        "RUST_LOG",
    ];
    for (k, v) in std::env::vars() {
        let include = exact_keys.contains(&k.as_str())
            || k.starts_with("QT")
            || k.starts_with("MACRUN_");
        if include {
            let (rk, rv) = redact_env_pair(&k, &v);
            out.insert(rk, rv);
        }
    }
    out
}

fn read_network_tables_for_pids(
    proc_root: &Path,
    processes: &[ProcessSnapshot],
    owned_inodes: &HashSet<u64>,
) -> (Vec<NetSocketEntry>, Vec<UnixSocketEntry>) {
    let mut seen_net_ns = HashSet::new();
    let mut net_entries = Vec::new();
    let mut unix_entries = Vec::new();

    let net_files = [
        ("tcp", false),
        ("tcp6", true),
        ("udp", false),
        ("udp6", true),
    ];

    for proc in processes {
        let proc_pid = proc_root.join(proc.pid.to_string());
        if !proc_pid.join("net").is_dir() {
            continue;
        }
        let ns_key = fs::read_link(proc_pid.join("ns/net"))
            .map(|p| p.display().to_string())
            .unwrap_or_else(|_| "default".to_string());
        if !seen_net_ns.insert(ns_key) {
            continue;
        }
        for (proto, is_v6) in net_files {
            if let Ok(content) = read_text_lossy(&proc_pid.join("net").join(proto)) {
                net_entries.extend(parse_proc_net_table(&content, proto, is_v6, owned_inodes));
            }
        }
        if let Ok(content) = read_text_lossy(&proc_pid.join("net/unix")) {
            for entry in parse_proc_unix_table(&content, owned_inodes) {
                let lower = entry.path.to_ascii_lowercase();
                let interesting = entry.owned
                    || lower.contains("macrun")
                    || lower.contains("x11")
                    || lower.contains("chromium")
                    || lower.contains("wayland")
                    || lower.contains("seatbelt");
                if interesting {
                    unix_entries.push(entry);
                }
            }
        }
    }

    // Sort owned entries first so guest sockets immediately stand out.
    net_entries.sort_by(|a, b| {
        b.owned
            .cmp(&a.owned)
            .then_with(|| a.proto.cmp(&b.proto))
            .then_with(|| a.local_addr.cmp(&b.local_addr))
            .then_with(|| a.inode.cmp(&b.inode))
    });
    unix_entries.sort_by(|a, b| {
        b.owned
            .cmp(&a.owned)
            .then_with(|| a.inode.cmp(&b.inode))
            .then_with(|| a.path.cmp(&b.path))
    });

    (net_entries, unix_entries)
}

pub fn collect_debug_snapshot(input: &CaptureInput) -> String {
    collect_debug_snapshot_with_proc(input, Path::new("/proc"))
}

pub fn collect_debug_snapshot_with_proc(input: &CaptureInput, proc_root: &Path) -> String {
    let mut out = String::new();
    let now_utc = format_system_time_utc(SystemTime::now());
    let kernel_version = read_text_lossy(&proc_root.join("version"))
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| format!("{} {}", std::env::consts::OS, std::env::consts::ARCH));

    let eff_prefix_name = input
        .active_session
        .as_ref()
        .map(|s| s.prefix_name.as_str())
        .or_else(|| input.last_session.as_ref().map(|s| s.prefix_name.as_str()))
        .or(input.prefix_name.as_deref())
        .unwrap_or("(none)");
    let eff_prefix_root = input
        .active_session
        .as_ref()
        .map(|s| s.prefix_root.clone())
        .or_else(|| input.last_session.as_ref().map(|s| s.prefix_root.clone()))
        .or_else(|| input.prefix_root.clone());
    let eff_app_name = input
        .active_session
        .as_ref()
        .map(|s| s.app_name.as_str())
        .or_else(|| input.last_session.as_ref().map(|s| s.app_name.as_str()))
        .or(input.app_name.as_deref())
        .unwrap_or("(none)");
    let eff_command = input
        .active_session
        .as_ref()
        .map(|s| s.command.as_str())
        .or_else(|| input.last_session.as_ref().map(|s| s.command.as_str()))
        .unwrap_or("(none)");

    // Determine live root PIDs (active session first, else orphaned/external prefix scan).
    let mut root_pids = Vec::new();
    let mut discovery_note = String::new();
    if let Some(ref active) = input.active_session {
        root_pids.push(active.pid);
    } else if let Some(ref root) = eff_prefix_root {
        let matched = find_matching_pids_in_proc(proc_root, root, std::process::id());
        if !matched.is_empty() {
            discovery_note = format!(
                "Discovered {} matching external/orphaned process(es) via /proc fallback: {:?}",
                matched.len(),
                matched
            );
            root_pids = matched;
        }
    }

    let (processes, owned_inodes) = if root_pids.is_empty() {
        (Vec::new(), HashSet::new())
    } else {
        collect_process_tree_from_proc(proc_root, &root_pids)
    };

    let session_status = if let Some(ref active) = input.active_session {
        let elapsed = active
            .elapsed_secs
            .map(|e| format!("{e}s"))
            .unwrap_or_else(|| "unknown".to_string());
        if processes.iter().any(|p| p.pid == active.pid) {
            format!("RUNNING (pid={}, elapsed={}, session_id={})", active.pid, elapsed, active.session_id)
        } else {
            format!(
                "RUNNING_WAIT_PENDING (pid={} no longer in {}, elapsed={}, session_id={})",
                active.pid,
                proc_root.display(),
                elapsed,
                active.session_id
            )
        }
    } else if !processes.is_empty() {
        format!(
            "LIVE_EXTERNAL (discovered root pids={:?})",
            root_pids
        )
    } else if let Some(ref last) = input.last_session {
        format!(
            "EXITED (pid={}, exit={}, started={}, ended={})",
            last.pid,
            last.exit_status.as_deref().unwrap_or("unknown"),
            last.started_at,
            last.ended_at.as_deref().unwrap_or("unknown")
        )
    } else {
        "IDLE (no active or previous app session)".to_string()
    };

    // Section 1: Header & Session Summary
    out.push_str("=== BEGIN MACRUN DEBUG SNAPSHOT ===\n");
    out.push_str("\n--- 1. HEADER & SESSION SUMMARY ---\n");
    out.push_str(&format!("Captured At (UTC): {now_utc}\n"));
    out.push_str(&format!("macrun-ui Version: {}\n", env!("CARGO_PKG_VERSION")));
    out.push_str(&format!(
        "Host OS/Arch:      {}/{}\n",
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    out.push_str(&format!("Kernel:            {kernel_version}\n"));
    out.push_str(&format!("Prefix Name:       {eff_prefix_name}\n"));
    out.push_str(&format!(
        "Prefix Root:       {}\n",
        eff_prefix_root
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "(none)".to_string())
    ));
    out.push_str(&format!("Target App:        {eff_app_name}\n"));
    out.push_str(&format!("Command:           {eff_command}\n"));
    out.push_str(&format!("Session Status:    {session_status}\n"));
    if let Some(ref last) = input.last_session {
        if input.active_session.is_some() {
            out.push_str(&format!(
                "Previous Session:  pid={}, app={}, exit={}, ended={}\n",
                last.pid,
                last.app_name,
                last.exit_status.as_deref().unwrap_or("unknown"),
                last.ended_at.as_deref().unwrap_or("unknown")
            ));
        }
    }
    if !discovery_note.is_empty() {
        out.push_str(&format!("Discovery Note:    {discovery_note}\n"));
    }

    // Section 2: Process Tree & Threads
    out.push_str("\n--- 2. PROCESS TREE & THREADS ---\n");
    if processes.is_empty() {
        out.push_str("(No live target processes found in /proc.)\n");
    } else {
        out.push_str(&format!("Live Process Count: {}\n", processes.len()));
        for p in &processes {
            out.push_str(&format!(
                "\n[PID {}] ppid={} pgid={} state={} comm=\"{}\" VmRSS={}\n",
                p.pid,
                p.ppid,
                p.pgid,
                p.state,
                p.comm,
                p.vm_rss.as_deref().unwrap_or("unknown")
            ));
            out.push_str(&format!("  Cmdline: {}\n", p.cmdline));
            out.push_str(&format!("  Threads ({}):\n", p.threads.len()));
            for t in &p.threads {
                let st = t
                    .state
                    .map(|c| c.to_string())
                    .unwrap_or_else(|| "?".to_string());
                out.push_str(&format!(
                    "    TID {:<7} state={} comm=\"{}\" wchan={} syscall={}\n",
                    t.tid, st, t.comm, t.wchan, t.syscall
                ));
                out.push_str(&format!("      stack: {}\n", t.stack));
            }
        }
    }

    // Section 3: Open File Descriptors
    out.push_str("\n--- 3. OPEN FILE DESCRIPTORS ---\n");
    if processes.is_empty() {
        out.push_str("(No live processes to inspect FDs.)\n");
    } else {
        for p in &processes {
            out.push_str(&format!(
                "\n[PID {} ({})] Open FDs: {} total",
                p.pid, p.comm, p.total_fd_count
            ));
            if p.fds_truncated {
                out.push_str(&format!(" (showing first {MAX_FDS_PER_PID})"));
            }
            out.push('\n');
            if p.fds.is_empty() {
                out.push_str("  (none or unreadable)\n");
            } else {
                for fd in &p.fds {
                    if let Some(inode) = fd.socket_inode {
                        out.push_str(&format!(
                            "  fd {:<4} -> {} [socket inode={}]\n",
                            fd.fd, fd.target, inode
                        ));
                    } else {
                        out.push_str(&format!("  fd {:<4} -> {}\n", fd.fd, fd.target));
                    }
                }
            }
        }
    }

    // Section 4: Network Connections, Listening Ports & Unix Sockets
    out.push_str("\n--- 4. NETWORK CONNECTIONS, LISTENING PORTS & UNIX SOCKETS ---\n");
    if processes.is_empty() {
        out.push_str("(No live processes to inspect network tables.)\n");
    } else {
        let (net_entries, unix_entries) =
            read_network_tables_for_pids(proc_root, &processes, &owned_inodes);
        let owned_net_count = net_entries.iter().filter(|e| e.owned).count();
        out.push_str(&format!(
            "IPv4/IPv6 Sockets: {} total ({} owned by target process tree)\n",
            net_entries.len(),
            owned_net_count
        ));
        for e in &net_entries {
            let tag = if e.owned { "[GUEST]" } else { "[host-ns]" };
            out.push_str(&format!(
                "  {:<9} {:<4} {:<24} -> {:<24} {:<12} uid={} inode={}\n",
                tag, e.proto, e.local_addr, e.remote_addr, e.state_name, e.uid, e.inode
            ));
        }

        let owned_unix_count = unix_entries.iter().filter(|e| e.owned).count();
        out.push_str(&format!(
            "\nUnix Sockets (guest-owned or macrun/X11/Chromium/Wayland/Seatbelt): {} shown ({} guest-owned)\n",
            unix_entries.len(),
            owned_unix_count
        ));
        for u in &unix_entries {
            let tag = if u.owned { "[GUEST]" } else { "[path]" };
            let path_display = if u.path.is_empty() {
                "(unnamed)"
            } else {
                u.path.as_str()
            };
            out.push_str(&format!(
                "  {:<7} {:<9} {:<13} inode={:<10} {}\n",
                tag, u.sock_type, u.state, u.inode, path_display
            ));
        }
    }

    // Section 5: Environment & Display Context
    out.push_str("\n--- 5. ENVIRONMENT & DISPLAY CONTEXT ---\n");
    let host_env = collect_host_env_summary();
    out.push_str("Host Display / Qt / macrun Environment:\n");
    if host_env.is_empty() {
        out.push_str("  (none set)\n");
    } else {
        for (k, v) in &host_env {
            out.push_str(&format!("  {k}={v}\n"));
        }
    }
    if let Some(root_proc) = processes.first() {
        out.push_str(&format!(
            "\nTarget Process Environ (PID {}, {} vars):\n",
            root_proc.pid,
            root_proc.environ.len()
        ));
        if root_proc.environ.is_empty() {
            out.push_str("  (empty or unreadable)\n");
        } else {
            for (k, v) in &root_proc.environ {
                out.push_str(&format!("  {k}={v}\n"));
            }
        }
    }

    // Section 6: Captured Logs & Analysis Reports
    out.push_str("\n--- 6. CAPTURED LOGS & ANALYSIS REPORTS ---\n");
    out.push_str(&format!("Session Log Lines: {}\n", input.session_logs.len()));
    if input.session_logs.is_empty() {
        out.push_str("  (No session logs captured.)\n");
    } else {
        for line in &input.session_logs {
            out.push_str(line);
            out.push('\n');
        }
    }
    out.push_str("\nLast Analysis / Doctor / Crash Report:\n");
    if let Some(ref report) = input.last_report {
        if report.trim().is_empty() {
            out.push_str("  (empty)\n");
        } else {
            out.push_str(report);
            if !report.ends_with('\n') {
                out.push('\n');
            }
        }
    } else {
        out.push_str("  (None)\n");
    }

    // Section 7: Recent Crash Reports & Monitor Logs
    out.push_str("\n--- 7. RECENT CRASH REPORTS & MONITOR LOGS ---\n");
    let mut crash_dirs = Vec::new();
    if let Some(ref root) = eff_prefix_root {
        crash_dirs.push(root.join("crashes"));
    }
    if let Some(global_dir) = default_global_crash_dir() {
        crash_dirs.push(global_dir);
    }
    let crash_entries = scan_crash_reports(&crash_dirs, MAX_CRASH_FILES, MAX_CRASH_FILE_BYTES);
    if crash_entries.is_empty() {
        out.push_str("(No recent crash reports found.)\n");
    } else {
        for (idx, c) in crash_entries.iter().enumerate() {
            out.push_str(&format!(
                "\n[Crash #{}: {}] modified={} size={} bytes{}\n",
                idx + 1,
                c.path.display(),
                c.modified_utc,
                c.size_bytes,
                if c.truncated {
                    " (truncated to 16 KiB)"
                } else {
                    ""
                }
            ));
            out.push_str(&c.content);
            if !c.content.ends_with('\n') {
                out.push('\n');
            }
        }
    }

    out.push_str("\n=== END MACRUN DEBUG SNAPSHOT ===\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    fn temp_test_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "macrun_ui_capture_test_{name}_{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn parse_proc_stat_handles_spaces_and_parens() {
        let line = "42153 (Web Content (Qt6) Helper) S 42000 42000 1000 0 -1 4194304 123 0 0 0 1 2 0 0 20 0 12 0 999";
        let st = parse_proc_stat_line(line).expect("should parse stat line");
        assert_eq!(st.pid, 42153);
        assert_eq!(st.comm, "Web Content (Qt6) Helper");
        assert_eq!(st.state, 'S');
        assert_eq!(st.ppid, 42000);
        assert_eq!(st.pgid, 42000);
    }

    #[test]
    fn parse_proc_net_tables_decodes_le_ips_be_ports_and_owned_inodes() {
        let tcp_table = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:C418 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 55501 1 0000000000000000 100 0 0 10 0
   1: 0A00020F:9E12 9D0DA50A:0050 01 00000000:00000000 00:00000000 00000000  1000        0 55502 1 0000000000000000 20 4 30 10 -1
";
        let tcp6_table = "\
  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000000000000000000001000000:2406 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 77701 1 0000000000000000 100 0 0 10 0
";
        let udp_table = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000:14E9 00000000:0000 07 00000000:00000000 00:00000000 00000000  1000        0 88801 2 0000000000000000 0
";
        let mut owned = HashSet::new();
        owned.insert(55502);
        owned.insert(77701);

        let tcp = parse_proc_net_table(tcp_table, "tcp", false, &owned);
        assert_eq!(tcp.len(), 2);
        assert_eq!(tcp[0].local_addr, "127.0.0.1:50200");
        assert_eq!(tcp[0].remote_addr, "0.0.0.0:0");
        assert_eq!(tcp[0].state_name, "LISTEN");
        assert!(!tcp[0].owned);
        assert_eq!(tcp[1].local_addr, "15.2.0.10:40466");
        assert_eq!(tcp[1].remote_addr, "10.165.13.157:80");
        assert_eq!(tcp[1].state_name, "ESTABLISHED");
        assert!(tcp[1].owned);

        let tcp6 = parse_proc_net_table(tcp6_table, "tcp6", true, &owned);
        assert_eq!(tcp6.len(), 1);
        assert_eq!(tcp6[0].local_addr, "[::1]:9222");
        assert_eq!(tcp6[0].state_name, "LISTEN");
        assert!(tcp6[0].owned);

        let udp = parse_proc_net_table(udp_table, "udp", false, &owned);
        assert_eq!(udp.len(), 1);
        assert_eq!(udp[0].local_addr, "0.0.0.0:5353");
        assert_eq!(udp[0].state_name, "UNCONNECTED");
        assert!(!udp[0].owned);

        // Non-ASCII 32-byte UTF-8 input must be rejected cleanly without panicking.
        let non_ascii_32b = "é".repeat(16); // 16 * 2 bytes = 32 bytes
        assert_eq!(non_ascii_32b.len(), 32);
        let malformed_v6 = format!(
            "  0: {non_ascii_32b}:0050 {non_ascii_32b}:0050 01 0:0 0:0 0 1000 0 99\n"
        );
        assert!(parse_proc_net_table(&malformed_v6, "tcp6", true, &owned).is_empty());
    }

    #[test]
    fn env_redaction_redacts_secrets_and_preserves_display_qt_macrun() {
        let raw = b"DISPLAY=:98\0QT_PLUGIN_PATH=/opt/qt\0MACRUN_PREFIX=/tmp/p\0GITHUB_TOKEN=ghp_123\0MY_SECRET=abc\0DB_PASSWORD=pw\0STRIPE_API_KEY=sk_live\0OAUTH_HEADER=xyz\0PRIVATE_KEY=pem\0";
        let parsed = parse_proc_environ(raw);
        let map: HashMap<_, _> = parsed.into_iter().collect();
        assert_eq!(map.get("DISPLAY").map(String::as_str), Some(":98"));
        assert_eq!(map.get("QT_PLUGIN_PATH").map(String::as_str), Some("/opt/qt"));
        assert_eq!(map.get("MACRUN_PREFIX").map(String::as_str), Some("/tmp/p"));
        for secret_key in [
            "GITHUB_TOKEN",
            "MY_SECRET",
            "DB_PASSWORD",
            "STRIPE_API_KEY",
            "OAUTH_HEADER",
            "PRIVATE_KEY",
        ] {
            assert_eq!(
                map.get(secret_key).map(String::as_str),
                Some("<REDACTED>"),
                "key {secret_key} must be redacted"
            );
        }
    }

    #[test]
    fn scan_crash_reports_orders_newest_first_and_caps_at_three() {
        let dir = temp_test_dir("crashes");
        let names = ["old1.txt", "old2.txt", "mid.txt", "newest.txt"];
        for (i, n) in names.iter().enumerate() {
            let p = dir.join(n);
            fs::write(&p, format!("report {n}\n")).unwrap();
            let file = fs::OpenOptions::new().write(true).open(&p).unwrap();
            let ts = UNIX_EPOCH + Duration::from_secs(1_700_000_000 + (i as u64) * 100);
            file.set_modified(ts).unwrap();
        }
        let reports = scan_crash_reports(&[dir.clone()], 3, 16 * 1024);
        assert_eq!(reports.len(), 3);
        assert!(reports[0].path.ends_with("newest.txt"));
        assert!(reports[1].path.ends_with("mid.txt"));
        assert!(reports[2].path.ends_with("old2.txt"));
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn collect_snapshot_live_self_and_child_sleep() {
        let child = std::process::Command::new("sleep")
            .arg("2")
            .spawn()
            .expect("spawn sleep");
        let child_pid = child.id();
        let input = CaptureInput {
            app_name: Some("SleepTest".into()),
            prefix_name: Some("TestMac".into()),
            prefix_root: Some(PathBuf::from("/tmp/nonexistent_prefix")),
            active_session: Some(SessionMetadata {
                session_id: 1,
                pid: child_pid,
                app_name: "SleepTest".into(),
                prefix_name: "TestMac".into(),
                prefix_root: PathBuf::from("/tmp/nonexistent_prefix"),
                command: "sleep 2".into(),
                started_at: "2026-12-11T00:00:00Z".into(),
                ended_at: None,
                exit_status: None,
                elapsed_secs: Some(0),
            }),
            last_session: None,
            session_logs: vec!["[stdout] booting test".into()],
            last_report: Some("Sample Report Line".into()),
        };
        let snap = collect_debug_snapshot(&input);
        assert!(snap.contains("=== BEGIN MACRUN DEBUG SNAPSHOT ==="));
        assert!(snap.contains(&format!("[PID {child_pid}]")));
        assert!(snap.contains("RUNNING (pid="));
        assert!(snap.contains("[stdout] booting test"));
        assert!(snap.contains("Sample Report Line"));
        assert!(snap.contains("=== END MACRUN DEBUG SNAPSHOT ==="));

        let mut child = child;
        let _ = child.kill();
        let _ = child.wait();
    }

    #[test]
    fn collect_snapshot_post_exit_preserves_last_session_logs_and_report() {
        let input = CaptureInput {
            app_name: Some("ExitedApp".into()),
            prefix_name: Some("TestMac".into()),
            prefix_root: Some(PathBuf::from("/tmp/nonexistent_prefix_exited")),
            active_session: None,
            last_session: Some(SessionMetadata {
                session_id: 7,
                pid: 999_999,
                app_name: "ExitedApp".into(),
                prefix_name: "TestMac".into(),
                prefix_root: PathBuf::from("/tmp/nonexistent_prefix_exited"),
                command: "macrun run ExitedApp.app".into(),
                started_at: "2026-12-11T00:00:00Z".into(),
                ended_at: Some("2026-12-11T00:00:10Z".into()),
                exit_status: Some("exit code 1".into()),
                elapsed_secs: Some(10),
            }),
            session_logs: vec!["line A".into(), "line B".into()],
            last_report: Some("--- BEGIN MACRUN CRASH REPORT ---\nVerdict: CRASHED".into()),
        };
        let snap = collect_debug_snapshot(&input);
        assert!(snap.contains("EXITED (pid=999999, exit=exit code 1"));
        assert!(snap.contains("line A"));
        assert!(snap.contains("line B"));
        assert!(snap.contains("Verdict: CRASHED"));
    }
}
