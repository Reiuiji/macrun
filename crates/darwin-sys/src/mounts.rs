//! Wine-style user directory mapping and `/Volumes/<Name>` host mounts
//! (`[filesystem]` and `[[mounts]]` in `macrun.toml`) with optional read-only (`EROFS`) enforcement.

use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserDirsMode {
    Isolated,
    Host,
    HostRo,
}

impl Default for UserDirsMode {
    fn default() -> Self {
        Self::Isolated
    }
}

impl UserDirsMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Isolated => "isolated",
            Self::Host => "host",
            Self::HostRo => "host-ro",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "isolated" | "prefix" | "sandbox" | "none" => Some(Self::Isolated),
            "host" | "rw" | "host-rw" => Some(Self::Host),
            "host-ro" | "ro" | "readonly" | "read-only" => Some(Self::HostRo),
            _ => None,
        }
    }
}

impl fmt::Display for UserDirsMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountEntry {
    pub name: String,
    pub host_path: String,
    pub read_only: bool,
}

impl MountEntry {
    /// Validate and clean a macOS volume name (`/Volumes/<Name>`).
    /// Rejects empty names, `/`, NUL, `.`, `..`, and `"Macintosh HD"`.
    pub fn sanitize_name(raw: &str) -> Option<String> {
        let trimmed = raw.trim();
        if trimmed.is_empty()
            || trimmed == "."
            || trimmed == ".."
            || trimmed.contains('/')
            || trimmed.contains('\0')
            || trimmed.eq_ignore_ascii_case("Macintosh HD")
        {
            return None;
        }
        Some(trimmed.to_string())
    }

    /// Normalize an absolute Linux host path (`/` stays `/`; others strip trailing `/`).
    pub fn normalize_host_path(raw: &str) -> Option<String> {
        let trimmed = raw.trim();
        if !trimmed.starts_with('/') || trimmed.contains('\0') {
            return None;
        }
        if trimmed == "/" {
            return Some("/".to_string());
        }
        let no_trail = trimmed.trim_end_matches('/');
        if no_trail.is_empty() {
            Some("/".to_string())
        } else {
            Some(no_trail.to_string())
        }
    }

    pub fn virtual_path(&self) -> String {
        format!("/Volumes/{}", self.name)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum UserDirKind {
    Desktop,
    Documents,
    Downloads,
    Pictures,
    Movies,
    Music,
}

impl UserDirKind {
    pub const ALL: [UserDirKind; 6] = [
        Self::Desktop,
        Self::Documents,
        Self::Downloads,
        Self::Pictures,
        Self::Movies,
        Self::Music,
    ];

    pub fn key(&self) -> &'static str {
        match self {
            Self::Desktop => "desktop",
            Self::Documents => "documents",
            Self::Downloads => "downloads",
            Self::Pictures => "pictures",
            Self::Movies => "movies",
            Self::Music => "music",
        }
    }

    pub fn macos_name(&self) -> &'static str {
        match self {
            Self::Desktop => "Desktop",
            Self::Documents => "Documents",
            Self::Downloads => "Downloads",
            Self::Pictures => "Pictures",
            Self::Movies => "Movies",
            Self::Music => "Music",
        }
    }

    pub fn virtual_path(&self) -> &'static str {
        match self {
            Self::Desktop => "/Users/user/Desktop",
            Self::Documents => "/Users/user/Documents",
            Self::Downloads => "/Users/user/Downloads",
            Self::Pictures => "/Users/user/Pictures",
            Self::Movies => "/Users/user/Movies",
            Self::Music => "/Users/user/Music",
        }
    }

    pub fn xdg_var(&self) -> &'static str {
        match self {
            Self::Desktop => "XDG_DESKTOP_DIR",
            Self::Documents => "XDG_DOCUMENTS_DIR",
            Self::Downloads => "XDG_DOWNLOAD_DIR",
            Self::Pictures => "XDG_PICTURES_DIR",
            Self::Movies => "XDG_VIDEOS_DIR",
            Self::Music => "XDG_MUSIC_DIR",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "desktop" => Some(Self::Desktop),
            "documents" | "document" | "docs" | "doc" => Some(Self::Documents),
            "downloads" | "download" => Some(Self::Downloads),
            "pictures" | "picture" | "photos" => Some(Self::Pictures),
            "movies" | "movie" | "videos" | "video" => Some(Self::Movies),
            "music" | "audio" => Some(Self::Music),
            _ => None,
        }
    }
}

impl fmt::Display for UserDirKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.key())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserDirOverride {
    pub dir: UserDirKind,
    pub mode: UserDirsMode,
    pub host_path: Option<String>,
}

/// Detect the active Linux desktop user's home directory, handling nested container
/// homes such as DistroShelf/Distrobox (`/home/<user>/distroshelf/<box>`).
pub fn detect_active_host_home() -> Option<String> {
    for var in ["HOST_HOME", "DISTROBOX_HOST_HOME"] {
        if let Ok(v) = std::env::var(var) {
            if let Some(norm) = MountEntry::normalize_host_path(&v) {
                if std::path::Path::new(&norm).is_dir() {
                    return Some(norm);
                }
            }
        }
    }
    let env_home = std::env::var("HOME")
        .ok()
        .and_then(|h| MountEntry::normalize_host_path(&h));
    if let Some(ref h) = env_home {
        let hp = std::path::Path::new(h);
        if hp.join("Documents").is_dir() || hp.join(".config/user-dirs.dirs").is_file() {
            return Some(h.clone());
        }
        // Check ancestor desktop home if `$HOME` is nested under `/home/<user>/...` or `/var/home/<user>/...`.
        let parts: Vec<&str> = h.split('/').filter(|s| !s.is_empty()).collect();
        let ancestor = if parts.len() > 2 && parts[0] == "home" {
            Some(format!("/home/{}", parts[1]))
        } else if parts.len() > 3 && parts[0] == "var" && parts[1] == "home" {
            Some(format!("/var/home/{}", parts[2]))
        } else {
            None
        };
        if let Some(anc) = ancestor {
            let ap = std::path::Path::new(&anc);
            if ap.join("Documents").is_dir() || ap.join(".config/user-dirs.dirs").is_file() {
                return Some(anc);
            }
        }
    }
    env_home
}

/// Resolve the active Linux host path for a user directory, honoring
/// `{host_home}/.config/user-dirs.dirs` when present.
pub fn resolve_active_host_user_dir(kind: UserDirKind, host_home: &str) -> String {
    let base = MountEntry::normalize_host_path(host_home).unwrap_or_else(|| host_home.to_string());
    let xdg_path = std::path::Path::new(&base).join(".config/user-dirs.dirs");
    if let Ok(text) = std::fs::read_to_string(xdg_path) {
        let want = kind.xdg_var();
        for raw in text.lines() {
            let line = raw.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            if k.trim() != want {
                continue;
            }
            let val = v.trim().trim_matches('"').trim_matches('\'');
            let expanded = if val == "$HOME" {
                base.clone()
            } else if let Some(rest) = val.strip_prefix("$HOME/") {
                format!("{base}/{rest}")
            } else {
                val.to_string()
            };
            if let Some(norm) = MountEntry::normalize_host_path(&expanded) {
                return norm;
            }
        }
    }
    if kind == UserDirKind::Movies {
        let home_p = std::path::Path::new(&base);
        if home_p.join("Videos").is_dir() && !home_p.join("Movies").is_dir() {
            return format!("{base}/Videos");
        }
    }
    format!("{base}/{}", kind.macos_name())
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MacFilesystemSettings {
    pub user_dirs: UserDirsMode,
    pub host_home: Option<String>,
    pub user_dir_overrides: Vec<UserDirOverride>,
    pub mounts: Vec<MountEntry>,
}

impl MacFilesystemSettings {
    pub fn effective_host_home(&self) -> Option<String> {
        if let Some(ref custom) = self.host_home {
            if let Some(norm) = MountEntry::normalize_host_path(custom) {
                return Some(norm);
            }
        }
        std::env::var("HOME")
            .ok()
            .and_then(|h| MountEntry::normalize_host_path(&h))
    }

    pub fn upsert_user_dir_override(&mut self, ov: UserDirOverride) -> Result<(), String> {
        let clean_path = match ov.host_path {
            Some(ref raw) if !raw.trim().is_empty() => Some(
                MountEntry::normalize_host_path(raw)
                    .ok_or_else(|| format!("user dir host path '{raw}' must be an absolute path"))?,
            ),
            _ => None,
        };
        let clean = UserDirOverride {
            dir: ov.dir,
            mode: ov.mode,
            host_path: clean_path,
        };
        if let Some(existing) = self.user_dir_overrides.iter_mut().find(|o| o.dir == clean.dir) {
            *existing = clean;
        } else {
            self.user_dir_overrides.push(clean);
        }
        Ok(())
    }

    pub fn remove_user_dir_override(&mut self, dir: UserDirKind) -> bool {
        let before = self.user_dir_overrides.len();
        self.user_dir_overrides.retain(|o| o.dir != dir);
        self.user_dir_overrides.len() != before
    }

    pub fn resolved_user_dirs(&self) -> Vec<(UserDirKind, UserDirsMode, Option<String>)> {
        let home = self.effective_host_home();
        UserDirKind::ALL
            .iter()
            .copied()
            .map(|kind| {
                if let Some(ov) = self.user_dir_overrides.iter().find(|o| o.dir == kind) {
                    let path = if ov.mode == UserDirsMode::Isolated {
                        None
                    } else {
                        ov.host_path
                            .clone()
                            .or_else(|| home.as_deref().map(|h| resolve_active_host_user_dir(kind, h)))
                    };
                    (kind, ov.mode, path)
                } else {
                    let path = if self.user_dirs == UserDirsMode::Isolated {
                        None
                    } else {
                        home.as_deref()
                            .map(|h| resolve_active_host_user_dir(kind, h))
                    };
                    (kind, self.user_dirs, path)
                }
            })
            .collect()
    }

    pub fn upsert_mount(&mut self, entry: MountEntry) -> Result<(), String> {
        let name = MountEntry::sanitize_name(&entry.name)
            .ok_or_else(|| format!("invalid mount name '{}'", entry.name))?;
        let host_path = MountEntry::normalize_host_path(&entry.host_path)
            .ok_or_else(|| format!("mount host path '{}' must be an absolute path", entry.host_path))?;
        let clean = MountEntry {
            name,
            host_path,
            read_only: entry.read_only,
        };
        if let Some(existing) = self
            .mounts
            .iter_mut()
            .find(|m| m.name.eq_ignore_ascii_case(&clean.name))
        {
            *existing = clean;
        } else {
            self.mounts.push(clean);
        }
        Ok(())
    }

    pub fn remove_mount(&mut self, name: &str) -> bool {
        let before = self.mounts.len();
        self.mounts.retain(|m| !m.name.eq_ignore_ascii_case(name.trim()));
        self.mounts.len() != before
    }

    pub fn to_toml_section(&self) -> String {
        let mut out = format!(
            "[filesystem]\nuser_dirs = \"{}\"\n",
            self.user_dirs.as_str()
        );
        if let Some(ref home) = self.host_home {
            if !home.is_empty() {
                out.push_str(&format!("host_home = \"{}\"\n", escape_toml(home)));
            }
        }
        for ov in &self.user_dir_overrides {
            out.push_str(&format!(
                "\n[[user_dir_overrides]]\ndir = \"{}\"\nmode = \"{}\"\n",
                ov.dir.key(),
                ov.mode.as_str()
            ));
            if let Some(ref p) = ov.host_path {
                if !p.is_empty() {
                    out.push_str(&format!("host_path = \"{}\"\n", escape_toml(p)));
                }
            }
        }
        for m in &self.mounts {
            out.push_str(&format!(
                "\n[[mounts]]\nname = \"{}\"\nhost_path = \"{}\"\nread_only = {}\n",
                escape_toml(&m.name),
                escape_toml(&m.host_path),
                m.read_only
            ));
        }
        out
    }

    pub fn from_toml(text: &str) -> Self {
        let mut out = Self::default();
        #[derive(Clone, Copy, PartialEq, Eq)]
        enum Section {
            Root,
            Filesystem,
            UserDirOverride,
            Mount,
            Other,
        }
        let mut sec = Section::Root;
        let mut cur_name: Option<String> = None;
        let mut cur_path: Option<String> = None;
        let mut cur_ro = false;
        let mut cur_ov_dir: Option<UserDirKind> = None;
        let mut cur_ov_mode: Option<UserDirsMode> = None;
        let mut cur_ov_path: Option<String> = None;

        let commit_ov = |out: &mut Self,
                         dir: &mut Option<UserDirKind>,
                         mode: &mut Option<UserDirsMode>,
                         path: &mut Option<String>| {
            if let (Some(d), Some(m)) = (dir.take(), mode.take()) {
                let _ = out.upsert_user_dir_override(UserDirOverride {
                    dir: d,
                    mode: m,
                    host_path: path.take(),
                });
            } else {
                *path = None;
            }
        };

        let commit_mount = |out: &mut Self,
                            name: &mut Option<String>,
                            path: &mut Option<String>,
                            ro: &mut bool| {
            if let (Some(n), Some(p)) = (name.take(), path.take()) {
                let _ = out.upsert_mount(MountEntry {
                    name: n,
                    host_path: p,
                    read_only: *ro,
                });
            }
            *ro = false;
        };

        for raw in text.lines() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if line == "[[user_dir_overrides]]" {
                commit_ov(&mut out, &mut cur_ov_dir, &mut cur_ov_mode, &mut cur_ov_path);
                commit_mount(&mut out, &mut cur_name, &mut cur_path, &mut cur_ro);
                sec = Section::UserDirOverride;
                continue;
            }
            if line == "[[mounts]]" {
                commit_ov(&mut out, &mut cur_ov_dir, &mut cur_ov_mode, &mut cur_ov_path);
                commit_mount(&mut out, &mut cur_name, &mut cur_path, &mut cur_ro);
                sec = Section::Mount;
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                commit_ov(&mut out, &mut cur_ov_dir, &mut cur_ov_mode, &mut cur_ov_path);
                commit_mount(&mut out, &mut cur_name, &mut cur_path, &mut cur_ro);
                let hdr = line[1..line.len() - 1].trim().to_ascii_lowercase();
                sec = match hdr.as_str() {
                    "filesystem" => Section::Filesystem,
                    _ => Section::Other,
                };
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim().trim_matches('"').trim();

            match sec {
                Section::Filesystem => match key {
                    "user_dirs" => {
                        if let Some(m) = UserDirsMode::parse(val) {
                            out.user_dirs = m;
                        }
                    }
                    "host_home" => {
                        out.host_home = if val.is_empty() {
                            None
                        } else {
                            MountEntry::normalize_host_path(val)
                        };
                    }
                    _ => {}
                },
                Section::UserDirOverride => match key {
                    "dir" | "name" => cur_ov_dir = UserDirKind::parse(val),
                    "mode" => cur_ov_mode = UserDirsMode::parse(val),
                    "host_path" | "path" => {
                        cur_ov_path = if val.is_empty() {
                            None
                        } else {
                            MountEntry::normalize_host_path(val)
                        };
                    }
                    _ => {}
                },
                Section::Mount => match key {
                    "name" => cur_name = Some(val.to_string()),
                    "host_path" | "path" => cur_path = Some(val.to_string()),
                    "read_only" | "ro" => {
                        cur_ro = matches!(val.to_ascii_lowercase().as_str(), "true" | "1" | "yes");
                    }
                    _ => {}
                },
                Section::Root | Section::Other => {}
            }
        }
        commit_ov(&mut out, &mut cur_ov_dir, &mut cur_ov_mode, &mut cur_ov_path);
        commit_mount(&mut out, &mut cur_name, &mut cur_path, &mut cur_ro);
        out
    }

    /// Apply env overrides (`MACRUN_USER_DIRS`, `MACRUN_HOST_HOME`, `MACRUN_MOUNTS`).
    /// `MACRUN_MOUNTS` format: `"Name:/host/path[:ro|:rw],..."`
    pub fn apply_env_overrides(&mut self) {
        if let Ok(v) = std::env::var("MACRUN_USER_DIRS") {
            if !v.trim().is_empty() {
                if let Some(m) = UserDirsMode::parse(&v) {
                    self.user_dirs = m;
                }
            }
        }
        if let Ok(v) = std::env::var("MACRUN_HOST_HOME") {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                self.host_home = if trimmed.eq_ignore_ascii_case("none")
                    || trimmed.eq_ignore_ascii_case("auto")
                {
                    None
                } else if trimmed.eq_ignore_ascii_case("active") {
                    detect_active_host_home()
                } else {
                    MountEntry::normalize_host_path(trimmed)
                };
            }
        }
        if let Ok(raw) = std::env::var("MACRUN_USER_DIR_OVERRIDES") {
            for item in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                let Some((dir_raw, rest)) = item.split_once(':') else {
                    continue;
                };
                let Some(dir) = UserDirKind::parse(dir_raw) else {
                    continue;
                };
                let rest = rest.trim();
                if rest.eq_ignore_ascii_case("reset") || rest.eq_ignore_ascii_case("default") {
                    self.remove_user_dir_override(dir);
                } else if let Some(mode) = UserDirsMode::parse(rest) {
                    let _ = self.upsert_user_dir_override(UserDirOverride {
                        dir,
                        mode,
                        host_path: None,
                    });
                } else {
                    let (path_str, mode) = if let Some((head, tail)) = rest.rsplit_once(':') {
                        if tail.eq_ignore_ascii_case("ro") || tail.eq_ignore_ascii_case("readonly") {
                            (head, UserDirsMode::HostRo)
                        } else if tail.eq_ignore_ascii_case("rw")
                            || tail.eq_ignore_ascii_case("readwrite")
                        {
                            (head, UserDirsMode::Host)
                        } else {
                            (rest, UserDirsMode::Host)
                        }
                    } else {
                        (rest, UserDirsMode::Host)
                    };
                    if let Some(norm) = MountEntry::normalize_host_path(path_str) {
                        let _ = self.upsert_user_dir_override(UserDirOverride {
                            dir,
                            mode,
                            host_path: Some(norm),
                        });
                    }
                }
            }
        }
        if let Ok(raw) = std::env::var("MACRUN_DOCUMENTS_DIR") {
            let trimmed = raw.trim();
            if !trimmed.is_empty() {
                if trimmed.eq_ignore_ascii_case("reset") || trimmed.eq_ignore_ascii_case("default") {
                    self.remove_user_dir_override(UserDirKind::Documents);
                } else if let Some(mode) = UserDirsMode::parse(trimmed) {
                    let _ = self.upsert_user_dir_override(UserDirOverride {
                        dir: UserDirKind::Documents,
                        mode,
                        host_path: None,
                    });
                } else if let Some(norm) = MountEntry::normalize_host_path(trimmed) {
                    let _ = self.upsert_user_dir_override(UserDirOverride {
                        dir: UserDirKind::Documents,
                        mode: UserDirsMode::Host,
                        host_path: Some(norm),
                    });
                }
            }
        }
        if let Ok(raw) = std::env::var("MACRUN_MOUNTS") {
            for item in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                let (spec, read_only) = if let Some((head, tail)) = item.rsplit_once(':') {
                    if tail.eq_ignore_ascii_case("ro") || tail.eq_ignore_ascii_case("readonly") {
                        (head, true)
                    } else if tail.eq_ignore_ascii_case("rw") || tail.eq_ignore_ascii_case("readwrite") {
                        (head, false)
                    } else {
                        (item, false)
                    }
                } else {
                    (item, false)
                };
                if let Some((name, host_path)) = spec.split_once(':') {
                    let _ = self.upsert_mount(MountEntry {
                        name: name.to_string(),
                        host_path: host_path.to_string(),
                        read_only,
                    });
                }
            }
        }
    }
}

fn escape_toml(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os_version::MacOsVersionProfile;
    use crate::security::MacSecuritySettings;

    #[test]
    fn filesystem_settings_toml_roundtrip_and_env() {
        assert_eq!(MountEntry::sanitize_name(""), None);
        assert_eq!(MountEntry::sanitize_name(".."), None);
        assert_eq!(MountEntry::sanitize_name("foo/bar"), None);
        assert_eq!(MountEntry::sanitize_name("Macintosh HD"), None);
        assert_eq!(MountEntry::sanitize_name("Home"), Some("Home".to_string()));

        let mut cfg = MacFilesystemSettings {
            user_dirs: UserDirsMode::HostRo,
            host_home: Some("/var/home/okuu/".to_string()),
            ..Default::default()
        };
        cfg.host_home = cfg.host_home.as_deref().and_then(MountEntry::normalize_host_path);
        cfg.upsert_mount(MountEntry {
            name: "Home".to_string(),
            host_path: "/var/home/okuu/".to_string(),
            read_only: false,
        })
        .unwrap();
        cfg.upsert_mount(MountEntry {
            name: "Host".to_string(),
            host_path: "/".to_string(),
            read_only: true,
        })
        .unwrap();
        // Upsert replaces existing case-insensitively
        cfg.upsert_mount(MountEntry {
            name: "home".to_string(),
            host_path: "/var/home/okuu".to_string(),
            read_only: true,
        })
        .unwrap();
        assert_eq!(cfg.mounts.len(), 2);

        let full_toml = format!(
            "{}\n{}\n{}",
            MacOsVersionProfile::sonoma().to_toml(),
            MacSecuritySettings::default().to_toml_section(),
            cfg.to_toml_section()
        );
        let parsed = MacFilesystemSettings::from_toml(&full_toml);
        assert_eq!(parsed, cfg);
        assert_eq!(MacOsVersionProfile::from_toml(&full_toml).unwrap(), MacOsVersionProfile::sonoma());
        assert_eq!(MacSecuritySettings::from_toml(&full_toml), MacSecuritySettings::default());

        let mut mod_cfg = parsed;
        assert!(mod_cfg.remove_mount("Home"));
        assert!(!mod_cfg.remove_mount("Home"));
        assert_eq!(mod_cfg.mounts.len(), 1);
        assert_eq!(mod_cfg.mounts[0].virtual_path(), "/Volumes/Host");
    }

    #[test]
    fn user_dir_overrides_xdg_and_env_roundtrip() {
        let mut cfg = MacFilesystemSettings {
            user_dirs: UserDirsMode::HostRo,
            host_home: Some("/var/home/okuu".to_string()),
            ..Default::default()
        };
        cfg.upsert_user_dir_override(UserDirOverride {
            dir: UserDirKind::Documents,
            mode: UserDirsMode::Host,
            host_path: Some("/tmp/my_docs/".to_string()),
        })
        .unwrap();
        cfg.upsert_user_dir_override(UserDirOverride {
            dir: UserDirKind::Downloads,
            mode: UserDirsMode::Isolated,
            host_path: None,
        })
        .unwrap();
        assert_eq!(cfg.user_dir_overrides.len(), 2);

        let toml = cfg.to_toml_section();
        let parsed = MacFilesystemSettings::from_toml(&toml);
        assert_eq!(parsed, cfg);

        let resolved = parsed.resolved_user_dirs();
        let docs = resolved.iter().find(|(k, _, _)| *k == UserDirKind::Documents).unwrap();
        assert_eq!(docs.1, UserDirsMode::Host);
        assert_eq!(docs.2.as_deref(), Some("/tmp/my_docs"));
        let dl = resolved.iter().find(|(k, _, _)| *k == UserDirKind::Downloads).unwrap();
        assert_eq!(dl.1, UserDirsMode::Isolated);
        assert_eq!(dl.2, None);

        // XDG user-dirs.dirs parsing
        let tmp = std::env::temp_dir().join(format!("macrun_xdg_test_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(tmp.join(".config")).unwrap();
        std::fs::write(
            tmp.join(".config/user-dirs.dirs"),
            "XDG_DOCUMENTS_DIR=\"$HOME/MyDocs\"\nXDG_VIDEOS_DIR=\"/mnt/media/Clips\"\n",
        )
        .unwrap();
        let base = tmp.to_string_lossy().into_owned();
        assert_eq!(
            resolve_active_host_user_dir(UserDirKind::Documents, &base),
            format!("{base}/MyDocs")
        );
        assert_eq!(
            resolve_active_host_user_dir(UserDirKind::Movies, &base),
            "/mnt/media/Clips"
        );
        let _ = std::fs::remove_dir_all(&tmp);

        assert!(parsed.clone().remove_user_dir_override(UserDirKind::Documents));
        assert_eq!(UserDirKind::parse("docs"), Some(UserDirKind::Documents));
        assert_eq!(UserDirKind::parse("videos"), Some(UserDirKind::Movies));
    }
}
