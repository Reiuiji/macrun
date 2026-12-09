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

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MacFilesystemSettings {
    pub user_dirs: UserDirsMode,
    pub host_home: Option<String>,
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
            Mount,
            Other,
        }
        let mut sec = Section::Root;
        let mut cur_name: Option<String> = None;
        let mut cur_path: Option<String> = None;
        let mut cur_ro = false;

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
            if line == "[[mounts]]" {
                commit_mount(&mut out, &mut cur_name, &mut cur_path, &mut cur_ro);
                sec = Section::Mount;
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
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
                } else {
                    MountEntry::normalize_host_path(trimmed)
                };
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
}
