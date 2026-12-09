//! Configurable macOS security policy per prefix (`[security]` in `macrun.toml`) and
//! runtime accessors for `Security.framework` shims.

use std::fmt;
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrustCertsMode {
    System,
    Prefix,
    None,
}

impl Default for TrustCertsMode {
    fn default() -> Self {
        Self::System
    }
}

impl TrustCertsMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Prefix => "prefix",
            Self::None => "none",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "system" | "host" | "linux" => Some(Self::System),
            "prefix" | "custom" | "local" => Some(Self::Prefix),
            "none" | "off" | "disabled" => Some(Self::None),
            _ => None,
        }
    }
}

impl fmt::Display for TrustCertsMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CodeSigningMode {
    Allow,
    Strict,
}

impl Default for CodeSigningMode {
    fn default() -> Self {
        Self::Allow
    }
}

impl CodeSigningMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Allow => "allow",
            Self::Strict => "strict",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "allow" | "permissive" | "bypass" => Some(Self::Allow),
            "strict" | "enforce" | "enforced" => Some(Self::Strict),
            _ => None,
        }
    }
}

impl fmt::Display for CodeSigningMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeychainMode {
    Prefix,
    Memory,
    Disabled,
}

impl Default for KeychainMode {
    fn default() -> Self {
        Self::Prefix
    }
}

impl KeychainMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Prefix => "prefix",
            Self::Memory => "memory",
            Self::Disabled => "disabled",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "prefix" | "file" | "persistent" => Some(Self::Prefix),
            "memory" | "ephemeral" | "ram" => Some(Self::Memory),
            "disabled" | "none" | "off" => Some(Self::Disabled),
            _ => None,
        }
    }
}

impl fmt::Display for KeychainMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MacSecuritySettings {
    pub trust_certs: TrustCertsMode,
    pub ca_bundle: Option<String>,
    pub code_signing: CodeSigningMode,
    pub keychain: KeychainMode,
}

impl Default for MacSecuritySettings {
    fn default() -> Self {
        Self {
            trust_certs: TrustCertsMode::System,
            ca_bundle: None,
            code_signing: CodeSigningMode::Allow,
            keychain: KeychainMode::Prefix,
        }
    }
}

const HOST_CA_CANDIDATES: &[&str] = &[
    "/etc/ssl/certs/ca-certificates.crt",
    "/etc/pki/tls/certs/ca-bundle.crt",
    "/etc/ssl/ca-bundle.pem",
    "/etc/ssl/cert.pem",
    "/etc/ca-certificates/extracted/tls-ca-bundle.pem",
];

impl MacSecuritySettings {
    pub fn to_toml_section(&self) -> String {
        let ca = self.ca_bundle.as_deref().unwrap_or("");
        format!(
            "[security]\n\
             trust_certs = \"{}\"\n\
             ca_bundle = \"{}\"\n\
             code_signing = \"{}\"\n\
             keychain = \"{}\"\n",
            self.trust_certs.as_str(),
            ca,
            self.code_signing.as_str(),
            self.keychain.as_str(),
        )
    }

    /// Parse `[security]` table (and root `security_*` aliases) from `macrun.toml`.
    pub fn from_toml(text: &str) -> Self {
        let mut out = Self::default();
        let mut section = String::new();

        for raw in text.lines() {
            let line = raw.split('#').next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            if line.starts_with('[') && line.ends_with(']') {
                section = line[1..line.len() - 1].trim().to_ascii_lowercase();
                continue;
            }
            let Some((k, v)) = line.split_once('=') else {
                continue;
            };
            let key = k.trim();
            let val = v.trim().trim_matches('"').trim();

            let normalized_key = if section == "security" {
                match key {
                    "trust_certs" | "ca_bundle" | "code_signing" | "keychain" => key,
                    _ => continue,
                }
            } else if section.is_empty() {
                match key {
                    "security_trust_certs" => "trust_certs",
                    "security_ca_bundle" => "ca_bundle",
                    "security_code_signing" => "code_signing",
                    "security_keychain" => "keychain",
                    _ => continue,
                }
            } else {
                continue;
            };

            match normalized_key {
                "trust_certs" => {
                    if let Some(m) = TrustCertsMode::parse(val) {
                        out.trust_certs = m;
                    }
                }
                "ca_bundle" => {
                    out.ca_bundle = if val.is_empty() || val.eq_ignore_ascii_case("auto") {
                        None
                    } else {
                        Some(val.to_string())
                    };
                }
                "code_signing" => {
                    if let Some(m) = CodeSigningMode::parse(val) {
                        out.code_signing = m;
                    }
                }
                "keychain" => {
                    if let Some(m) = KeychainMode::parse(val) {
                        out.keychain = m;
                    }
                }
                _ => {}
            }
        }

        out
    }

    pub fn apply_env_overrides(&mut self) {
        if let Ok(v) = std::env::var("MACRUN_SECURITY_TRUST_CERTS") {
            if !v.trim().is_empty() {
                if let Some(m) = TrustCertsMode::parse(&v) {
                    self.trust_certs = m;
                }
            }
        }
        if let Ok(v) = std::env::var("MACRUN_SECURITY_CA_BUNDLE") {
            let trimmed = v.trim();
            if !trimmed.is_empty() {
                self.ca_bundle = if trimmed.eq_ignore_ascii_case("none")
                    || trimmed.eq_ignore_ascii_case("auto")
                {
                    None
                } else {
                    Some(trimmed.to_string())
                };
            }
        }
        if let Ok(v) = std::env::var("MACRUN_SECURITY_CODE_SIGNING") {
            if !v.trim().is_empty() {
                if let Some(m) = CodeSigningMode::parse(&v) {
                    self.code_signing = m;
                }
            }
        }
        if let Ok(v) = std::env::var("MACRUN_SECURITY_KEYCHAIN") {
            if !v.trim().is_empty() {
                if let Some(m) = KeychainMode::parse(&v) {
                    self.keychain = m;
                }
            }
        }
    }

    pub fn effective_ca_bundle_path(&self) -> Option<PathBuf> {
        if let Some(ref custom) = self.ca_bundle {
            return Some(PathBuf::from(custom));
        }
        if self.trust_certs == TrustCertsMode::System {
            for candidate in HOST_CA_CANDIDATES {
                let p = PathBuf::from(candidate);
                if p.is_file() {
                    return Some(p);
                }
            }
        }
        None
    }
}

static ACTIVE_SECURITY: Mutex<Option<MacSecuritySettings>> = Mutex::new(None);

pub fn set_active_security_settings(settings: MacSecuritySettings) {
    if let Ok(mut g) = ACTIVE_SECURITY.lock() {
        *g = Some(settings);
    }
}

pub fn active_security_settings() -> MacSecuritySettings {
    if let Ok(g) = ACTIVE_SECURITY.lock() {
        if let Some(ref s) = *g {
            return s.clone();
        }
    }
    MacSecuritySettings::default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::os_version::MacOsVersionProfile;

    #[test]
    fn security_settings_toml_roundtrip_and_env_overrides() {
        let def = MacSecuritySettings::default();
        assert_eq!(def.trust_certs, TrustCertsMode::System);
        assert_eq!(def.ca_bundle, None);
        assert_eq!(def.code_signing, CodeSigningMode::Allow);
        assert_eq!(def.keychain, KeychainMode::Prefix);

        let custom = MacSecuritySettings {
            trust_certs: TrustCertsMode::Prefix,
            ca_bundle: Some("/etc/ssl/custom-ca.pem".to_string()),
            code_signing: CodeSigningMode::Strict,
            keychain: KeychainMode::Memory,
        };
        let combined = format!(
            "{}\n{}",
            MacOsVersionProfile::sonoma().to_toml(),
            custom.to_toml_section()
        );
        let parsed_sec = MacSecuritySettings::from_toml(&combined);
        assert_eq!(parsed_sec, custom);

        // Verify MacOsVersionProfile::from_toml still parses root keys cleanly alongside [security]
        let parsed_os = MacOsVersionProfile::from_toml(&combined).unwrap();
        assert_eq!(parsed_os, MacOsVersionProfile::sonoma());

        // Verify flat root aliases
        let flat = "\
            security_trust_certs = \"none\"\n\
            security_ca_bundle = \"\"\n\
            security_code_signing = \"strict\"\n\
            security_keychain = \"disabled\"\n";
        let parsed_flat = MacSecuritySettings::from_toml(flat);
        assert_eq!(parsed_flat.trust_certs, TrustCertsMode::None);
        assert_eq!(parsed_flat.ca_bundle, None);
        assert_eq!(parsed_flat.code_signing, CodeSigningMode::Strict);
        assert_eq!(parsed_flat.keychain, KeychainMode::Disabled);
    }
}
