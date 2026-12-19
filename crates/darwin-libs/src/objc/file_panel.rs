//! Native Linux file-picker bridge (`NSOpenPanel` / `NSSavePanel`) via XDG Desktop Portal
//! (`zbus`), `zenity`, or `kdialog`.

use std::collections::HashMap;
use std::ffi::c_void;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};

use crate::objc::{
    OBJC_CLASS_NSOPENPANEL, OBJC_CLASS_NSSAVEPANEL, is_objc_class, objc_opt_is_kind_of_class,
};

#[derive(Clone, Default)]
pub(super) struct FilePanelState {
    pub(super) is_save: bool,
    pub(super) can_choose_files: bool,
    pub(super) can_choose_dirs: bool,
    pub(super) allows_multiple: bool,
    pub(super) title: String,
    pub(super) name_field: String,
    pub(super) initial_dir: String,
    pub(super) filters: Vec<(String, String)>,
    pub(super) urls: Vec<String>,
}

pub(super) static FILE_PANELS: crate::StateMap<usize, FilePanelState> = crate::StateMap::new();

pub(super) fn ensure_file_panel_state(obj: *mut c_void) -> bool {
    if obj.is_null() || is_objc_class(obj) {
        return false;
    }
    if FILE_PANELS.lock().contains_key(&(obj as usize)) {
        return true;
    }
    let is_open = objc_opt_is_kind_of_class(
        obj as *const c_void,
        (&raw const OBJC_CLASS_NSOPENPANEL) as *const c_void,
    ) != 0;
    let is_save = !is_open
        && objc_opt_is_kind_of_class(
            obj as *const c_void,
            (&raw const OBJC_CLASS_NSSAVEPANEL) as *const c_void,
        ) != 0;
    if !is_open && !is_save {
        return false;
    }
    FILE_PANELS
        .lock()
        .entry(obj as usize)
        .or_insert_with(|| FilePanelState {
            is_save,
            can_choose_files: true,
            can_choose_dirs: false,
            allows_multiple: false,
            title: if is_save { "Save".into() } else { "Open".into() },
            ..Default::default()
        });
    true
}

pub(super) fn decode_file_uri(uri: &str) -> Option<String> {
    let rest = uri.strip_prefix("file://")?;
    let bytes_in = rest.as_bytes();
    let mut out = Vec::with_capacity(bytes_in.len());
    let mut i = 0;
    while i < bytes_in.len() {
        if bytes_in[i] == b'%' && i + 2 < bytes_in.len() {
            let hi = (bytes_in[i + 1] as char).to_digit(16);
            let lo = (bytes_in[i + 2] as char).to_digit(16);
            if let (Some(h), Some(l)) = (hi, lo) {
                out.push(((h << 4) | l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes_in[i]);
        i += 1;
    }
    let decoded = String::from_utf8_lossy(&out).into_owned();
    if decoded.is_empty() {
        None
    } else {
        Some(decoded)
    }
}

pub(super) fn build_portal_options(
    st: &FilePanelState,
    token: &str,
) -> HashMap<&'static str, Value<'static>> {
    let mut opts: HashMap<&'static str, Value<'static>> = HashMap::new();
    opts.insert("handle_token", Value::from(token.to_string()));
    opts.insert("modal", Value::from(true));
    if !st.is_save {
        if st.can_choose_dirs && !st.can_choose_files {
            opts.insert("directory", Value::from(true));
        }
        if st.allows_multiple {
            opts.insert("multiple", Value::from(true));
        }
    } else if !st.name_field.is_empty() {
        opts.insert("current_name", Value::from(st.name_field.clone()));
    }
    if !st.initial_dir.is_empty() && std::path::Path::new(&st.initial_dir).is_dir() {
        let mut bytes = st.initial_dir.as_bytes().to_vec();
        bytes.push(0);
        opts.insert("current_folder", Value::from(bytes));
    }
    opts
}

fn run_portal_file_panel(st: &FilePanelState) -> Option<Vec<String>> {
    static PORTAL_TOKEN_SEQ: AtomicU64 = AtomicU64::new(1);

    let conn = zbus::blocking::Connection::session().ok()?;
    let sender = conn
        .unique_name()?
        .as_str()
        .trim_start_matches(':')
        .replace('.', "_");
    let seq = PORTAL_TOKEN_SEQ.fetch_add(1, Ordering::Relaxed);
    let token = format!("macrun_{}_{}", std::process::id(), seq);
    let expected_path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");

    let req_proxy = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        expected_path.as_str(),
        "org.freedesktop.portal.Request",
    )
    .ok()?;
    let mut signals = req_proxy.receive_signal("Response").ok()?;

    let chooser_proxy = zbus::blocking::Proxy::new(
        &conn,
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.FileChooser",
    )
    .ok()?;

    let title = if !st.title.is_empty() {
        st.title.as_str()
    } else if st.is_save {
        "Save"
    } else {
        "Open"
    };
    let options = build_portal_options(st, &token);
    let method = if st.is_save { "SaveFile" } else { "OpenFile" };
    let handle: OwnedObjectPath = chooser_proxy.call(method, &("", title, options)).ok()?;

    let msg = if handle.as_str() != expected_path {
        let alt_proxy = zbus::blocking::Proxy::new(
            &conn,
            "org.freedesktop.portal.Desktop",
            handle.as_str(),
            "org.freedesktop.portal.Request",
        )
        .ok()?;
        let mut alt_signals = alt_proxy.receive_signal("Response").ok()?;
        alt_signals.next()?
    } else {
        signals.next()?
    };

    let (code, results): (u32, HashMap<String, OwnedValue>) = msg.body().deserialize().ok()?;
    if code != 0 {
        return Some(Vec::new());
    }
    let uris = results
        .get("uris")
        .and_then(|v| Vec::<String>::try_from(v.clone()).ok())
        .unwrap_or_default();
    Some(uris.into_iter().filter_map(|u| decode_file_uri(&u)).collect())
}

pub(super) fn run_linux_file_panel(st: &FilePanelState) -> Vec<String> {
    let normalize = |raw: Vec<String>| -> Vec<String> {
        raw.into_iter()
            .map(|p| {
                if st.is_save || st.can_choose_dirs && !st.can_choose_files {
                    p
                } else {
                    crate::video_player::normalize_host_media_path(&p)
                }
            })
            .filter(|p| !p.is_empty())
            .collect()
    };
    if let Ok(preset) = std::env::var("MACRUN_FILE_DIALOG_RESPONSE") {
        return normalize(
            preset
                .split(';')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect(),
        );
    }
    // Try XDG Desktop Portal first (native pure-Rust Wayland/KDE/GNOME dialog).
    if let Some(paths) = run_portal_file_panel(st) {
        return normalize(paths);
    }
    // Fallback to zenity, then kdialog.
    let mut zargs: Vec<String> = vec!["--file-selection".into()];
    if st.is_save {
        zargs.push("--save".into());
        zargs.push("--confirm-overwrite".into());
        if !st.name_field.is_empty() {
            zargs.push(format!("--filename={}", st.name_field));
        }
    } else {
        if st.can_choose_dirs && !st.can_choose_files {
            zargs.push("--directory".into());
        }
        if st.allows_multiple {
            zargs.push("--multiple".into());
            zargs.push("--separator=\n".into());
        }
        if !st.initial_dir.is_empty() && std::path::Path::new(&st.initial_dir).is_dir() {
            let mut dir = st.initial_dir.clone();
            if !dir.ends_with('/') {
                dir.push('/');
            }
            zargs.push(format!("--filename={dir}"));
        }
        for (label, globs) in &st.filters {
            if !globs.is_empty() {
                zargs.push(format!("--file-filter={label} | {globs}"));
            }
        }
    }
    if !st.title.is_empty() {
        zargs.push(format!("--title={}", st.title));
    }
    if let Ok(out) = Command::new("zenity").args(&zargs).output() {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout);
            return normalize(
                txt.lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect(),
            );
        }
        return Vec::new();
    }
    let is_dir_only = !st.is_save && st.can_choose_dirs && !st.can_choose_files;
    let kflag = if st.is_save {
        "--getsavefilename"
    } else if is_dir_only {
        "--getexistingdirectory"
    } else {
        "--getopenfilename"
    };
    let kdir = if !st.initial_dir.is_empty() && std::path::Path::new(&st.initial_dir).is_dir() {
        st.initial_dir.as_str()
    } else {
        "."
    };
    let mut kcmd = Command::new("kdialog");
    if !st.title.is_empty() {
        kcmd.arg("--title").arg(&st.title);
    }
    if !st.is_save && st.allows_multiple && !is_dir_only {
        kcmd.arg("--multiple").arg("--separate-output");
    }
    kcmd.arg(kflag).arg(kdir);
    if !st.is_save && !is_dir_only && !st.filters.is_empty() {
        let joined: String = st
            .filters
            .iter()
            .map(|(lbl, globs)| format!("{lbl} ({globs})"))
            .collect::<Vec<_>>()
            .join("\n");
        kcmd.arg(joined);
    }
    if let Ok(out) = kcmd.output() {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout);
            return normalize(
                txt.lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect(),
            );
        }
        return Vec::new();
    }
    Vec::new()
}
