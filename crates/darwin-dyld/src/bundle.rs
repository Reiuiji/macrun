//! macOS `.app` bundle resolution (parses `Contents/Info.plist` for `CFBundleExecutable`).

use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct AppBundleInfo {
    pub bundle_path: PathBuf,
    pub executable_path: PathBuf,
    pub bundle_name: Option<String>,
    pub bundle_identifier: Option<String>,
}

/// If `path` is a `.app` or `.framework` bundle directory, locate its Mach-O executable
/// (`Contents/MacOS/<exe>` or `<stem>` / `Versions/Current/<stem>` / `Versions/A/<stem>`).
/// Otherwise returns `None` (caller treats `path` as a direct Mach-O binary).
pub fn resolve_app_bundle(path: &Path) -> Result<Option<AppBundleInfo>, String> {
    if !path.is_dir() {
        return Ok(None);
    }
    let contents = path.join("Contents");
    let macos_dir = contents.join("MacOS");

    if !macos_dir.is_dir() {
        let is_framework = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("framework"))
            || path.join("Versions").join("Current").is_dir()
            || path.join("Versions").join("A").is_dir();
        if is_framework {
            return resolve_framework_bundle(path);
        }
        return Ok(None);
    }

    let plist_path = contents.join("Info.plist");
    let (exe_name, bundle_name, bundle_identifier) = read_plist_metadata(&plist_path);

    let executable_path = if let Some(name) = exe_name {
        let candidate = macos_dir.join(&name);
        if !candidate.is_file() {
            return Err(format!(
                "Info.plist specifies CFBundleExecutable='{}', but {} does not exist",
                name,
                candidate.display()
            ));
        }
        candidate
    } else {
        // Fallback: pick first regular file inside Contents/MacOS
        let mut found = None;
        if let Ok(entries) = fs::read_dir(&macos_dir) {
            for entry in entries.flatten() {
                let p = entry.path();
                if p.is_file() {
                    found = Some(p);
                    break;
                }
            }
        }
        found.ok_or_else(|| format!("no executable found inside {}", macos_dir.display()))?
    };

    Ok(Some(AppBundleInfo {
        bundle_path: path.to_path_buf(),
        executable_path,
        bundle_name,
        bundle_identifier,
    }))
}

fn read_plist_metadata(plist_path: &Path) -> (Option<String>, Option<String>, Option<String>) {
    if plist_path.is_file() {
        if let Ok(xml) = fs::read_to_string(plist_path) {
            return (
                extract_plist_string(&xml, "CFBundleExecutable"),
                extract_plist_string(&xml, "CFBundleName"),
                extract_plist_string(&xml, "CFBundleIdentifier"),
            );
        }
    }
    (None, None, None)
}

fn resolve_framework_bundle(path: &Path) -> Result<Option<AppBundleInfo>, String> {
    let plist_candidates = [
        path.join("Resources").join("Info.plist"),
        path.join("Versions").join("Current").join("Resources").join("Info.plist"),
        path.join("Versions").join("A").join("Resources").join("Info.plist"),
    ];
    let mut exe_name = None;
    let mut bundle_name = None;
    let mut bundle_identifier = None;
    for plist_path in &plist_candidates {
        let (e, n, id) = read_plist_metadata(plist_path);
        if e.is_some() || n.is_some() || id.is_some() {
            exe_name = e;
            bundle_name = n;
            bundle_identifier = id;
            break;
        }
    }

    let stem = exe_name.unwrap_or_else(|| {
        path.file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Framework")
            .to_string()
    });
    let candidates = [
        path.join(&stem),
        path.join("Versions").join("Current").join(&stem),
        path.join("Versions").join("A").join(&stem),
    ];
    let executable_path = candidates.into_iter().find(|p| p.is_file()).ok_or_else(|| {
        format!(
            "no framework binary '{}' found inside {}",
            stem,
            path.display()
        )
    })?;

    Ok(Some(AppBundleInfo {
        bundle_path: path.to_path_buf(),
        executable_path,
        bundle_name,
        bundle_identifier,
    }))
}

fn extract_plist_string(xml: &str, key: &str) -> Option<String> {
    let needle = format!("<key>{key}</key>");
    let idx = xml.find(&needle)?;
    let rest = &xml[idx + needle.len()..];
    let str_start = rest.find("<string>")?;
    let after_open = &rest[str_start + "<string>".len()..];
    let str_end = after_open.find("</string>")?;
    Some(after_open[..str_end].trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_xml_info_plist() {
        let xml = r#"
        <?xml version="1.0" encoding="UTF-8"?>
        <plist version="1.0">
        <dict>
            <key>CFBundleExecutable</key>
            <string>HelloMac</string>
            <key>CFBundleIdentifier</key>
            <string>com.example.hellomac</string>
        </dict>
        </plist>
        "#;
        assert_eq!(
            extract_plist_string(xml, "CFBundleExecutable").as_deref(),
            Some("HelloMac")
        );
        assert_eq!(
            extract_plist_string(xml, "CFBundleIdentifier").as_deref(),
            Some("com.example.hellomac")
        );
    }

    #[test]
    fn resolves_framework_bundle() {
        let root = std::env::temp_dir().join(format!(
            "macrun_test_fw_{}",
            std::process::id()
        ));
        let fw = root.join("SampleAPI.framework");
        let ver_a = fw.join("Versions").join("A");
        let res = ver_a.join("Resources");
        fs::create_dir_all(&res).unwrap();
        let bin = ver_a.join("SampleAPI");
        fs::write(&bin, b"\xcf\xfa\xed\xfe").unwrap();
        fs::write(
            res.join("Info.plist"),
            "<plist><dict><key>CFBundleExecutable</key><string>SampleAPI</string><key>CFBundleIdentifier</key><string>com.example.sample</string></dict></plist>",
        )
        .unwrap();

        let info = resolve_app_bundle(&fw).unwrap().expect("expected framework info");
        assert_eq!(info.executable_path, bin);
        assert_eq!(info.bundle_identifier.as_deref(), Some("com.example.sample"));

        let _ = fs::remove_dir_all(&root);
    }
}
