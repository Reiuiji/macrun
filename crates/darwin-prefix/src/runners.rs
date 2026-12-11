//! Drop-in Wine-compatible runner generator for Bottles (Flatpak & native) and Lutris.
//!
//! Installing `macrun` as a custom runner creates a standard `bin/{wine,wine64,wineboot,wineserver,winepath,...}`
//! tree with a self-contained copy of the `macrun` binary (`bin/macrun-bin`) so it works inside
//! Bottles' Flatpak sandbox as well as host Lutris without extra filesystem permissions.

use std::env;
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

use darwin_sys::os_version::MacOsVersionProfile;

use crate::versions::{copy_runtime_libs, populate_abstract_rootfs};

pub const RUNNER_NAME: &str = "macrun-0.1";

#[derive(Debug, Clone)]
pub struct RunnerInstallResult {
    pub target_name: &'static str,
    pub runner_dir: PathBuf,
}

/// Detect candidate Bottles and Lutris runner parent directories (checks both `$HOME`
/// and `/var/home/$USER` for immutable/Distrobox/Bazzite environments).
pub fn detect_runner_parents() -> Vec<(&'static str, PathBuf)> {
    let mut homes: Vec<PathBuf> = Vec::new();
    if let Ok(h) = env::var("HOME") {
        homes.push(PathBuf::from(h));
    }
    if let Ok(u) = env::var("USER") {
        let var_home = PathBuf::from("/var/home").join(&u);
        if var_home.is_dir() && !homes.contains(&var_home) {
            homes.push(var_home);
        }
        let std_home = PathBuf::from("/home").join(&u);
        if std_home.is_dir() && !homes.contains(&std_home) {
            homes.push(std_home);
        }
    }

    let mut parents = Vec::new();
    let mut seen_ids: Vec<(u64, u64)> = Vec::new();

    for home in &homes {
        let candidates: [(&'static str, PathBuf); 3] = [
            (
                "Bottles (Flatpak)",
                home.join(".var/app/com.usebottles.bottles/data/bottles/runners"),
            ),
            (
                "Bottles (Native)",
                home.join(".local/share/bottles/runners"),
            ),
            (
                "Lutris",
                home.join(".local/share/lutris/runners/wine"),
            ),
        ];

        for (label, parent) in candidates {
            if let Ok(meta) = fs::metadata(&parent) {
                if meta.is_dir() {
                    let id = (meta.dev(), meta.ino());
                    if !seen_ids.contains(&id) {
                        seen_ids.push(id);
                        parents.push((label, parent));
                    }
                }
            }
        }
    }

    parents
}

/// Detect candidate Bottles and Lutris runner directories for the default `macrun-0.1` runner.
pub fn detect_runner_targets() -> Vec<(&'static str, PathBuf)> {
    detect_runner_parents()
        .into_iter()
        .map(|(label, parent)| (label, parent.join(RUNNER_NAME)))
        .collect()
}

/// Install a self-contained default `macrun` runner tree into `runner_dir` using `macrun_exe`.
pub fn install_runner_at(
    macrun_exe: &Path,
    runner_dir: &Path,
) -> Result<(), String> {
    install_versioned_runner_at(macrun_exe, runner_dir, RUNNER_NAME, None)
}

/// Install a self-contained, versioned `macrun` runner tree with its own embedded abstract
/// macOS rootfs (`share/macrun/rootfs`) and `version.toml` so Bottles/Lutris prefixes created
/// with this runner automatically link to that macOS version's abstract libraries.
pub fn install_versioned_runner_at(
    macrun_exe: &Path,
    runner_dir: &Path,
    runner_name: &str,
    profile: Option<&MacOsVersionProfile>,
) -> Result<(), String> {
    let bin_dir = runner_dir.join("bin");
    let lib_dir = runner_dir.join("lib");
    let lib64_dir = runner_dir.join("lib64");
    let share_dir = runner_dir.join("share").join("macrun");

    for d in [&bin_dir, &lib_dir, &lib64_dir, &share_dir] {
        fs::create_dir_all(d).map_err(|e| format!("failed to create {}: {e}", d.display()))?;
    }

    // Copy the actual compiled `macrun` binary inside the runner directory so Flatpak Bottles
    // can execute it directly without needing host filesystem permissions outside its sandbox.
    let self_bin = bin_dir.join("macrun-bin");
    fs::copy(macrun_exe, &self_bin).map_err(|e| {
        format!(
            "failed to copy {} -> {}: {e}",
            macrun_exe.display(),
            self_bin.display()
        )
    })?;
    set_exec(&self_bin)?;

    copy_runtime_libs(macrun_exe, &lib64_dir);

    let prof = profile.cloned().unwrap_or_default();
    fs::write(share_dir.join("version.toml"), prof.to_toml()).map_err(|e| e.to_string())?;
    populate_abstract_rootfs(&share_dir.join("rootfs"), &prof)?;

    let prod_ver = prof.product_version();
    let marketing = prof.marketing_name.replace('"', "");
    let prof_id = prof.id.replace('"', "");

    // Primary `wine` / `wine64` entrypoint shim
    let wine_script = format!(
        r#"#!/usr/bin/env bash
set -euo pipefail
SCRIPT_DIR="$(cd "$(dirname "${{BASH_SOURCE[0]}}")" && pwd)"
MACRUN="$SCRIPT_DIR/macrun-bin"
export MACRUN_VERSION_DIR="${{MACRUN_VERSION_DIR:-$SCRIPT_DIR/../share/macrun}}"
export MACRUN_MACOS_VERSION="${{MACRUN_MACOS_VERSION:-{prof_id}}}"

if [[ "${{1:-}}" == "--version" || "${{1:-}}" == "-v" ]]; then
    echo "wine-9.0 ({runner_name} | macOS {prod_ver} {marketing})"
    exit 0
fi

if [[ $# -eq 0 ]]; then
    exec "$MACRUN" doctor
fi

# Strip Wine-specific leading switches such as `start /wait /d <dir> /unix`
if [[ "${{1:-}}" == "start" ]]; then
    shift
    while [[ $# -gt 0 ]]; do
        case "${{1,,}}" in
            /d|/affinity|/node|/machine|/progidopen)
                shift 2 2>/dev/null || shift
                ;;
            /unix|/wait|/b|/min|/max|/low|/normal|/high|/realtime|/abovenormal|/belownormal|/i|/separate|/shared)
                shift
                ;;
            *)
                break
                ;;
        esac
    done
fi

TARGET="${{1:-}}"
shift || true

BASE_TARGET="$(basename "${{TARGET,,}}")"
if [[ "$BASE_TARGET" == "winebridge.exe" ]]; then
    BRIDGE_CMD="${{1:-}}"
    shift || true
    if [[ "${{BRIDGE_CMD,,}}" == "runexe" && $# -gt 0 ]]; then
        TARGET="$1"
        shift || true
    else
        exit 0
    fi
fi

# Handle Wine bootstrap helpers cleanly so Bottles/Lutris prefix creation succeeds
case "${{TARGET,,}}" in
    wineboot|wineboot.exe)
        exec "$SCRIPT_DIR/wineboot" "$@"
        ;;
    wineserver)
        exec "$SCRIPT_DIR/wineserver" "$@"
        ;;
    winecfg|winecfg.exe|control|control.exe)
        exec "$SCRIPT_DIR/winecfg" "$@"
        ;;
    winepath|winepath.exe)
        exec "$SCRIPT_DIR/winepath" "$@"
        ;;
    reg|reg.exe|regedit|regedit.exe|rundll32|rundll32.exe|msiexec|msiexec.exe|explorer|explorer.exe|cmd|cmd.exe|services|services.exe|winedevice|winedevice.exe|plugplay|plugplay.exe)
        exit 0
        ;;
esac

PREFIX="${{WINEPREFIX:-${{MACRUN_PREFIX:-}}}}"
PREFIX_ARGS=()
if [[ -n "$PREFIX" ]]; then
    PREFIX_ARGS=(--prefix "$PREFIX")
fi

# Auto-detect installers (.zip / .dmg / .pkg) vs runnable apps (.app / .macrun.exe / Mach-O)
LOWER="${{TARGET,,}}"
case "$LOWER" in
    *.zip|*.dmg|*.pkg)
        exec "$MACRUN" install "${{PREFIX_ARGS[@]}}" "$TARGET"
        ;;
    *)
        exec "$MACRUN" run "${{PREFIX_ARGS[@]}}" "$TARGET" "$@"
        ;;
esac
"#
    );

    write_exec_script(&bin_dir.join("wine"), &wine_script)?;
    write_exec_script(&bin_dir.join("wine64"), &wine_script)?;

    let wineboot_script = r#"#!/usr/bin/env bash
set -euo pipefail
for arg in "$@"; do
    case "${arg,,}" in
        -k|--kill|-r|--restart|-s|--shutdown|-e|--end-session|force)
            exit 0
            ;;
    esac
done
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
MACRUN="$SCRIPT_DIR/macrun-bin"
VERSION_DIR="$SCRIPT_DIR/../share/macrun"
PREFIX="${WINEPREFIX:-${MACRUN_PREFIX:-}}"
if [[ -n "$PREFIX" ]]; then
    exec "$MACRUN" prefix init --prefix "$PREFIX" --version-dir "$VERSION_DIR" --wine-compat
else
    exec "$MACRUN" prefix init --version-dir "$VERSION_DIR" --wine-compat
fi
"#;
    write_exec_script(&bin_dir.join("wineboot"), wineboot_script)?;

    let wineserver_script = r#"#!/usr/bin/env bash
# No-op compatible wineserver for Bottles/Lutris wait (-w), kill (-k), persist (-p)
exit 0
"#;
    write_exec_script(&bin_dir.join("wineserver"), wineserver_script)?;

    let winepath_script = r#"#!/usr/bin/env bash
set -euo pipefail
MODE="-u"
TARGET=""
for arg in "$@"; do
    case "$arg" in
        -u|--unix|-w|--windows|-s|--short|-l|--long) MODE="$arg" ;;
        *) TARGET="$arg" ;;
    esac
done
PREFIX="${WINEPREFIX:-${MACRUN_PREFIX:-}}"
if [[ "$MODE" == "-w" || "$MODE" == "--windows" ]]; then
    if [[ -n "$PREFIX" && "$TARGET" == "$PREFIX/drive_c" ]]; then
        echo 'C:\'
    elif [[ -n "$PREFIX" && "$TARGET" == "$PREFIX/drive_c/"* ]]; then
        REL="${TARGET#"$PREFIX/drive_c/"}"
        echo "C:\\${REL//\//\\}"
    else
        echo "Z:${TARGET//\//\\}"
    fi
else
    NORM="${TARGET//\\//}"
    if [[ "$NORM" == [Cc]:/* && -n "$PREFIX" ]]; then
        echo "$PREFIX/drive_c/${NORM:3}"
    elif [[ "$NORM" == [Zz]:/* ]]; then
        echo "/${NORM:3}"
    else
        echo "$TARGET"
    fi
fi
"#;
    write_exec_script(&bin_dir.join("winepath"), winepath_script)?;

    let noop_script = "#!/usr/bin/env bash\nexit 0\n";
    for helper in ["winecfg", "reg", "regedit", "msiexec", "wineconsole", "winedbg"] {
        write_exec_script(&bin_dir.join(helper), noop_script)?;
    }

    let manifest = format!(
        "{{\n  \"name\": \"{runner_name}\",\n  \"version_id\": \"{}\",\n  \"macos_version\": \"{prod_ver}\",\n  \"marketing_name\": \"{}\",\n  \"build_version\": \"{}\",\n  \"type\": \"macos-abi-translator\",\n  \"arch\": \"x86_64\",\n  \"compatible_with\": [\"Bottles\", \"Lutris\"]\n}}\n",
        prof.id, prof.marketing_name, prof.build_version
    );
    fs::write(share_dir.join("runner.json"), manifest).map_err(|e| e.to_string())?;

    Ok(())
}

/// Generate a Lutris YAML installer template for installing any macOS `.zip`/`.dmg`/`.pkg` via `macrun-0.1`.
pub fn generate_lutris_installer_yaml(app_name: &str, slug: &str, installer_hint: &str) -> String {
    format!(
        r#"name: {app_name} (macOS via macrun)
game_slug: {slug}
version: macrun-0.1
slug: {slug}-macrun
runner: wine

script:
  files:
    - mac_installer: "N/A:Select the macOS installer ({installer_hint})"
  game:
    arch: win64
    prefix: $GAMEDIR
    exe: drive_c/macrun-apps/{app_name}.macrun.exe
  installer:
    - task:
        name: create_prefix
        arch: win64
        prefix: $GAMEDIR
    - task:
        name: wineexec
        prefix: $GAMEDIR
        executable: mac_installer
  wine:
    version: {RUNNER_NAME}
    esync: false
    fsync: false
    dxvk: false
    vkd3d: false
"#
    )
}

fn write_exec_script(path: &Path, content: &str) -> Result<(), String> {
    fs::write(path, content).map_err(|e| format!("failed writing {}: {e}", path.display()))?;
    set_exec(path)
}

fn set_exec(path: &Path) -> Result<(), String> {
    let mut perms = fs::metadata(path)
        .map_err(|e| format!("stat failed on {}: {e}", path.display()))?
        .permissions();
    perms.set_mode(0o755);
    fs::set_permissions(path, perms)
        .map_err(|e| format!("chmod failed on {}: {e}", path.display()))
}
