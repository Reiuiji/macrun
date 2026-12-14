//! Native Linux file-picker bridge (`NSOpenPanel` / `NSSavePanel`) via `zenity` / `kdialog`.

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
    // Try zenity first, then kdialog.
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
    if let Ok(out) = std::process::Command::new("zenity").args(&zargs).output() {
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
    let kflag = if st.is_save {
        "--getsavefilename"
    } else if st.can_choose_dirs && !st.can_choose_files {
        "--getexistingdirectory"
    } else {
        "--getopenfilename"
    };
    let kdir = if !st.initial_dir.is_empty() && std::path::Path::new(&st.initial_dir).is_dir() {
        st.initial_dir.as_str()
    } else {
        "."
    };
    let mut kcmd = std::process::Command::new("kdialog");
    kcmd.arg(kflag).arg(kdir);
    if !st.is_save && !st.filters.is_empty() {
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
    }
    // Fallback to python3 + tkinter filedialog (works on Linux hosts without zenity/kdialog).
    let py_script = if st.is_save {
        r#"import tkinter as tk, tkinter.filedialog as fd; r=tk.Tk(); r.withdraw(); p=fd.asksaveasfilename(); print(p or "")"#
    } else if st.can_choose_dirs && !st.can_choose_files {
        r#"import tkinter as tk, tkinter.filedialog as fd; r=tk.Tk(); r.withdraw(); p=fd.askdirectory(); print(p or "")"#
    } else if st.allows_multiple {
        r#"import tkinter as tk, tkinter.filedialog as fd; r=tk.Tk(); r.withdraw(); ps=fd.askopenfilenames(); print("
".join(ps or []))"#
    } else {
        r#"import tkinter as tk, tkinter.filedialog as fd; r=tk.Tk(); r.withdraw(); p=fd.askopenfilename(); print(p or "")"#
    };
    if let Ok(out) = std::process::Command::new("python3").args(["-c", py_script]).output() {
        if out.status.success() {
            let txt = String::from_utf8_lossy(&out.stdout);
            return normalize(
                txt.lines()
                    .map(|l| l.trim().to_string())
                    .filter(|l| !l.is_empty())
                    .collect(),
            );
        }
    }
    Vec::new()
}
