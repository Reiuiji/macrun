//! Versioned macOS OS identity & lock-free runtime metadata for `sysctl`, `uname`,
//! `NSProcessInfo`, `__availability_version_check`, and `SystemVersion.plist`.

use std::sync::Mutex;
use std::sync::atomic::{AtomicPtr, Ordering};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacOsVersionProfile {
    pub id: String,
    pub marketing_name: String,
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub build_version: String,
    pub darwin_release: String,
    pub xnu_version: String,
    pub arch: String,
}

impl Default for MacOsVersionProfile {
    fn default() -> Self {
        Self::sonoma()
    }
}

impl MacOsVersionProfile {
    pub fn big_sur() -> Self {
        Self {
            id: "macos-11.7".to_string(),
            marketing_name: "Big Sur".to_string(),
            major: 11,
            minor: 7,
            patch: 10,
            build_version: "20G1427".to_string(),
            darwin_release: "20.6.0".to_string(),
            xnu_version: "xnu-7195.141.49.702.12".to_string(),
            arch: "x86_64".to_string(),
        }
    }

    pub fn monterey() -> Self {
        Self {
            id: "macos-12.7".to_string(),
            marketing_name: "Monterey".to_string(),
            major: 12,
            minor: 7,
            patch: 6,
            build_version: "21H1320".to_string(),
            darwin_release: "21.6.0".to_string(),
            xnu_version: "xnu-8020.240.18.709.2".to_string(),
            arch: "x86_64".to_string(),
        }
    }

    pub fn ventura() -> Self {
        Self {
            id: "macos-13.6".to_string(),
            marketing_name: "Ventura".to_string(),
            major: 13,
            minor: 6,
            patch: 9,
            build_version: "22G830".to_string(),
            darwin_release: "22.6.0".to_string(),
            xnu_version: "xnu-8796.141.3.707.4".to_string(),
            arch: "x86_64".to_string(),
        }
    }

    pub fn sonoma() -> Self {
        Self {
            id: "macos-14.6".to_string(),
            marketing_name: "Sonoma".to_string(),
            major: 14,
            minor: 6,
            patch: 1,
            build_version: "23G93".to_string(),
            darwin_release: "23.6.0".to_string(),
            xnu_version: "xnu-10063.141.2".to_string(),
            arch: "x86_64".to_string(),
        }
    }

    pub fn sequoia() -> Self {
        Self {
            id: "macos-15.2".to_string(),
            marketing_name: "Sequoia".to_string(),
            major: 15,
            minor: 2,
            patch: 0,
            build_version: "24C101".to_string(),
            darwin_release: "24.2.0".to_string(),
            xnu_version: "xnu-11215.61.5".to_string(),
            arch: "x86_64".to_string(),
        }
    }

    pub fn presets() -> Vec<Self> {
        vec![
            Self::big_sur(),
            Self::monterey(),
            Self::ventura(),
            Self::sonoma(),
            Self::sequoia(),
        ]
    }

    pub fn from_preset(spec: &str) -> Option<Self> {
        let s = spec.trim().to_ascii_lowercase();
        let normalized = s.strip_prefix("macrun-").unwrap_or(&s);
        match normalized {
            "big-sur" | "bigsur" | "11" | "11.7" | "11.7.10" | "macos-11" | "macos-11.7" => {
                Some(Self::big_sur())
            }
            "monterey" | "12" | "12.7" | "12.7.6" | "macos-12" | "macos-12.7" => {
                Some(Self::monterey())
            }
            "ventura" | "13" | "13.6" | "13.6.9" | "macos-13" | "macos-13.6" => {
                Some(Self::ventura())
            }
            "sonoma" | "14" | "14.6" | "14.6.1" | "macos-14" | "macos-14.6" | "default" => {
                Some(Self::sonoma())
            }
            "sequoia" | "15" | "15.2" | "15.2.0" | "macos-15" | "macos-15.2" => {
                Some(Self::sequoia())
            }
            _ => None,
        }
    }

    pub fn parse_semver(s: &str) -> Option<(u32, u32, u32)> {
        let trimmed = s.trim();
        let trimmed = trimmed.strip_prefix("macos-").unwrap_or(trimmed);
        let mut parts = trimmed.split('.');
        let major: u32 = parts.next()?.parse().ok()?;
        let minor: u32 = parts.next().unwrap_or("0").parse().ok()?;
        let patch: u32 = parts.next().unwrap_or("0").parse().ok()?;
        if parts.next().is_some() {
            return None;
        }
        Some((major, minor, patch))
    }

    pub fn product_version(&self) -> String {
        format!("{}.{}.{}", self.major, self.minor, self.patch)
    }

    pub fn packed_availability_version(&self) -> u32 {
        ((self.major & 0xffff) << 16) | ((self.minor & 0xff) << 8) | (self.patch & 0xff)
    }

    pub fn os_version_string(&self) -> String {
        format!(
            "Version {}.{}.{} (Build {})",
            self.major, self.minor, self.patch, self.build_version
        )
    }

    pub fn kernel_version_string(&self) -> String {
        format!(
            "Darwin Kernel Version {}: macrun ABI Translator on Linux; root:{}/RELEASE_X86_64",
            self.darwin_release, self.xnu_version
        )
    }

    pub fn system_version_plist(&self) -> String {
        let ver = self.product_version();
        let ios_ver = format!("{}.{}", self.major.saturating_add(3), self.minor);
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
             <plist version=\"1.0\">\n\
             <dict>\n\
             \t<key>ProductBuildVersion</key>\n\
             \t<string>{}</string>\n\
             \t<key>ProductCopyright</key>\n\
             \t<string>1983-2025 Apple Inc. (emulated by macrun)</string>\n\
             \t<key>ProductName</key>\n\
             \t<string>macOS</string>\n\
             \t<key>ProductUserVisibleVersion</key>\n\
             \t<string>{ver}</string>\n\
             \t<key>ProductVersion</key>\n\
             \t<string>{ver}</string>\n\
             \t<key>iOSSupportVersion</key>\n\
             \t<string>{ios_ver}</string>\n\
             </dict>\n\
             </plist>\n",
            self.build_version
        )
    }

    pub fn to_toml(&self) -> String {
        format!(
            "format_version = 1\n\
             version_id = \"{}\"\n\
             arch = \"{}\"\n\
             macos_version = \"{}\"\n\
             marketing_name = \"{}\"\n\
             build_version = \"{}\"\n\
             darwin_release = \"{}\"\n\
             xnu_version = \"{}\"\n",
            self.id,
            self.arch,
            self.product_version(),
            self.marketing_name,
            self.build_version,
            self.darwin_release,
            self.xnu_version,
        )
    }

    /// Parse key-value TOML metadata (`version.toml` or `macrun.toml`).
    /// Partial files specifying only `macos_version = "13.6.9"` inherit defaults from the closest preset.
    pub fn from_toml(text: &str) -> Option<Self> {
        let mut fields: std::collections::HashMap<String, String> = std::collections::HashMap::new();
        let mut in_root = true;
        for line in text.lines() {
            let line = line.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                in_root = false;
                continue;
            }
            if !in_root {
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim().to_string();
            let val = v.trim().trim_matches('"').to_string();
            fields.insert(key, val);
        }

        if fields.is_empty() {
            return None;
        }

        let mut base = fields
            .get("version_id")
            .and_then(|v| Self::from_preset(v))
            .or_else(|| {
                fields
                    .get("macos_version")
                    .and_then(|v| Self::from_preset(v))
            })
            .or_else(|| {
                fields
                    .get("macos_version")
                    .and_then(|v| Self::parse_semver(v))
                    .and_then(|(maj, _, _)| Self::from_preset(&maj.to_string()))
            })
            .unwrap_or_default();

        if let Some(id) = fields.get("version_id") {
            if !id.is_empty() {
                base.id = id.clone();
            }
        }
        if let Some(arch) = fields.get("arch") {
            if !arch.is_empty() {
                base.arch = arch.clone();
            }
        }
        if let Some(ver) = fields.get("macos_version") {
            if let Some((maj, min, pat)) = Self::parse_semver(ver) {
                base.major = maj;
                base.minor = min;
                base.patch = pat;
                if !fields.contains_key("version_id") {
                    base.id = format!("macos-{maj}.{min}");
                }
            }
        }
        if let Some(name) = fields.get("marketing_name") {
            if !name.is_empty() {
                base.marketing_name = name.clone();
            }
        }
        if let Some(build) = fields.get("build_version") {
            if !build.is_empty() {
                base.build_version = build.clone();
            }
        }
        if let Some(rel) = fields.get("darwin_release") {
            if !rel.is_empty() {
                base.darwin_release = rel.clone();
            }
        }
        if let Some(xnu) = fields.get("xnu_version") {
            if !xnu.is_empty() {
                base.xnu_version = xnu.clone();
            }
        }

        Some(base)
    }
}

/// Sanitize a user-provided version ID into a safe filename/runner suffix.
pub fn canonical_version_id(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.trim().chars() {
        let c = ch.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
            out.push(c);
        } else if c == ' ' {
            out.push('-');
        }
    }
    if out.is_empty() {
        "custom".to_string()
    } else {
        out
    }
}

/// Pre-formatted, NUL-terminated active OS version strings safe to read without locks inside `SIGSYS`.
pub struct OsVersionStrings {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub packed_version: u32,
    product_version_nul: [u8; 32],
    product_version_len: usize,
    build_version_nul: [u8; 32],
    build_version_len: usize,
    darwin_release_nul: [u8; 32],
    darwin_release_len: usize,
    kernel_version_nul: [u8; 256],
    kernel_version_len: usize,
    os_version_string_nul: [u8; 96],
    os_version_string_len: usize,
}

const fn copy_nul<const N: usize>(src: &[u8]) -> ([u8; N], usize) {
    let mut buf = [0u8; N];
    let max_copy = if N > 1 { N - 1 } else { 0 };
    let n = if src.len() < max_copy {
        src.len()
    } else {
        max_copy
    };
    let mut i = 0;
    while i < n {
        buf[i] = src[i];
        i += 1;
    }
    buf[n] = 0;
    (buf, n + 1)
}

const fn default_os_strings() -> OsVersionStrings {
    let (pv, pv_len) = copy_nul(b"14.6.1");
    let (bv, bv_len) = copy_nul(b"23G93");
    let (dr, dr_len) = copy_nul(b"23.6.0");
    let (kv, kv_len) = copy_nul(
        b"Darwin Kernel Version 23.6.0: macrun ABI Translator on Linux; root:xnu-10063.141.2/RELEASE_X86_64",
    );
    let (ov, ov_len) = copy_nul(b"Version 14.6.1 (Build 23G93)");
    OsVersionStrings {
        major: 14,
        minor: 6,
        patch: 1,
        packed_version: (14 << 16) | (6 << 8) | 1,
        product_version_nul: pv,
        product_version_len: pv_len,
        build_version_nul: bv,
        build_version_len: bv_len,
        darwin_release_nul: dr,
        darwin_release_len: dr_len,
        kernel_version_nul: kv,
        kernel_version_len: kv_len,
        os_version_string_nul: ov,
        os_version_string_len: ov_len,
    }
}

static DEFAULT_OS_STRINGS: OsVersionStrings = default_os_strings();
static ACTIVE_OS_STRINGS: AtomicPtr<OsVersionStrings> = AtomicPtr::new(core::ptr::null_mut());
static ACTIVE_PROFILE: Mutex<Option<MacOsVersionProfile>> = Mutex::new(None);

impl OsVersionStrings {
    pub fn from_profile(p: &MacOsVersionProfile) -> Self {
        let pv_str = p.product_version();
        let kv_str = p.kernel_version_string();
        let ov_str = p.os_version_string();
        let (pv, pv_len) = copy_nul(pv_str.as_bytes());
        let (bv, bv_len) = copy_nul(p.build_version.as_bytes());
        let (dr, dr_len) = copy_nul(p.darwin_release.as_bytes());
        let (kv, kv_len) = copy_nul(kv_str.as_bytes());
        let (ov, ov_len) = copy_nul(ov_str.as_bytes());
        Self {
            major: p.major,
            minor: p.minor,
            patch: p.patch,
            packed_version: p.packed_availability_version(),
            product_version_nul: pv,
            product_version_len: pv_len,
            build_version_nul: bv,
            build_version_len: bv_len,
            darwin_release_nul: dr,
            darwin_release_len: dr_len,
            kernel_version_nul: kv,
            kernel_version_len: kv_len,
            os_version_string_nul: ov,
            os_version_string_len: ov_len,
        }
    }

    pub fn product_version_cbytes(&self) -> &[u8] {
        &self.product_version_nul[..self.product_version_len]
    }

    pub fn build_version_cbytes(&self) -> &[u8] {
        &self.build_version_nul[..self.build_version_len]
    }

    pub fn darwin_release_cbytes(&self) -> &[u8] {
        &self.darwin_release_nul[..self.darwin_release_len]
    }

    pub fn kernel_version_cbytes(&self) -> &[u8] {
        &self.kernel_version_nul[..self.kernel_version_len]
    }

    pub fn darwin_release_bytes(&self) -> &[u8] {
        &self.darwin_release_nul[..self.darwin_release_len.saturating_sub(1)]
    }

    pub fn kernel_version_bytes(&self) -> &[u8] {
        &self.kernel_version_nul[..self.kernel_version_len.saturating_sub(1)]
    }

    pub fn os_version_str(&self) -> &str {
        let bytes = &self.os_version_string_nul[..self.os_version_string_len.saturating_sub(1)];
        core::str::from_utf8(bytes).unwrap_or("Version 14.6.1 (Build 23G93)")
    }
}

/// Async-signal-safe, lock-free read of active macOS OS version strings.
pub fn active_os_strings() -> &'static OsVersionStrings {
    let ptr = ACTIVE_OS_STRINGS.load(Ordering::Acquire);
    if ptr.is_null() {
        &DEFAULT_OS_STRINGS
    } else {
        unsafe { &*ptr }
    }
}

/// Set the process-wide emulated macOS version profile.
pub fn set_active_os_version(profile: MacOsVersionProfile) {
    let leaked = Box::into_raw(Box::new(OsVersionStrings::from_profile(&profile)));
    ACTIVE_OS_STRINGS.store(leaked, Ordering::Release);
    if let Ok(mut g) = ACTIVE_PROFILE.lock() {
        *g = Some(profile);
    }
}

pub fn active_os_version() -> MacOsVersionProfile {
    if let Ok(g) = ACTIVE_PROFILE.lock() {
        if let Some(ref p) = *g {
            return p.clone();
        }
    }
    MacOsVersionProfile::default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_toml_plist_and_active_strings() {
        let ventura = MacOsVersionProfile::from_preset("ventura").unwrap();
        assert_eq!(ventura.product_version(), "13.6.9");
        assert_eq!(ventura.build_version, "22G830");
        assert_eq!(ventura.packed_availability_version(), 0x000d_0609);

        let toml = ventura.to_toml();
        let parsed = MacOsVersionProfile::from_toml(&toml).unwrap();
        assert_eq!(parsed, ventura);

        // Partial legacy macrun.toml compatibility
        let legacy = MacOsVersionProfile::from_toml(
            "format_version = 1\narch = \"x86_64\"\nmacos_version = \"15.2.0\"\n",
        )
        .unwrap();
        assert_eq!(legacy.major, 15);
        assert_eq!(legacy.minor, 2);
        assert_eq!(legacy.marketing_name, "Sequoia");
        assert_eq!(legacy.build_version, "24C101");

        let plist = ventura.system_version_plist();
        assert!(plist.contains("<string>13.6.9</string>"));
        assert!(plist.contains("<string>22G830</string>"));

        let s = OsVersionStrings::from_profile(&ventura);
        assert_eq!(s.product_version_cbytes(), b"13.6.9\0");
        assert_eq!(s.darwin_release_cbytes(), b"22.6.0\0");
        assert_eq!(s.os_version_str(), "Version 13.6.9 (Build 22G830)");
    }
}
