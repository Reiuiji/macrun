//! Native Linux file-picker bridge (`NSOpenPanel` / `NSSavePanel`) via XDG Desktop Portal,
//! `zenity`, `kdialog`, or `python3` + `tkinter`.

use std::ffi::c_void;
use std::process::Command;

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

pub(crate) const PORTAL_FILE_PANEL_PY: &str = r#"import os
import sys
import urllib.parse
import uuid

is_save = os.environ.get("MACRUN_FP_IS_SAVE") == "1"
directory = os.environ.get("MACRUN_FP_DIRECTORY") == "1"
multiple = os.environ.get("MACRUN_FP_MULTIPLE") == "1"
title = os.environ.get("MACRUN_FP_TITLE") or ("Save" if is_save else "Open")
initial_dir = os.environ.get("MACRUN_FP_INITIAL_DIR") or ""
name_field = os.environ.get("MACRUN_FP_NAME_FIELD") or ""

def decode_uris(uris):
    out = []
    for u in uris or []:
        if isinstance(u, str) and u.startswith("file://"):
            out.append(urllib.parse.unquote(u[7:]))
    return out

def run_gi():
    from gi.repository import Gio, GLib
    bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
    sender = bus.get_unique_name().lstrip(":").replace(".", "_")
    token = "macrun_" + uuid.uuid4().hex
    expected_path = f"/org/freedesktop/portal/desktop/request/{sender}/{token}"

    opts = {
        "handle_token": GLib.Variant("s", token),
        "modal": GLib.Variant("b", True),
    }
    if not is_save:
        if directory:
            opts["directory"] = GLib.Variant("b", True)
        if multiple:
            opts["multiple"] = GLib.Variant("b", True)
    else:
        if name_field:
            opts["current_name"] = GLib.Variant("s", name_field)
    if initial_dir and os.path.isdir(initial_dir):
        opts["current_folder"] = GLib.Variant("ay", initial_dir.encode("utf-8") + b"\x00")

    loop = GLib.MainLoop()
    result = {"code": 1, "uris": []}
    subs = []

    def on_response(_conn, _sender, _path, _iface, _signal, params):
        code, results = params.unpack()
        result["code"] = code
        result["uris"] = results.get("uris", [])
        loop.quit()

    def subscribe(path):
        sid = bus.signal_subscribe(
            "org.freedesktop.portal.Desktop",
            "org.freedesktop.portal.Request",
            "Response",
            path,
            None,
            Gio.DBusSignalFlags.NONE,
            on_response,
        )
        subs.append(sid)

    subscribe(expected_path)
    method = "SaveFile" if is_save else "OpenFile"
    try:
        reply = bus.call_sync(
            "org.freedesktop.portal.Desktop",
            "/org/freedesktop/portal/desktop",
            "org.freedesktop.portal.FileChooser",
            method,
            GLib.Variant("(ssa{sv})", ("", title, opts)),
            GLib.VariantType("(o)"),
            Gio.DBusCallFlags.NONE,
            10000,
            None,
        )
        handle = reply.unpack()[0]
        if handle and handle != expected_path:
            subscribe(handle)
        loop.run()
    finally:
        for sid in subs:
            bus.signal_unsubscribe(sid)

    if result["code"] == 0:
        for p in decode_uris(result["uris"]):
            print(p)
    return 0

def run_jeepney():
    from jeepney import DBusAddress, MatchRule, MessageType, message_bus, new_method_call
    from jeepney.io.blocking import open_dbus_connection

    conn = open_dbus_connection("SESSION")
    try:
        sender = conn.unique_name.lstrip(":").replace(".", "_")
        token = "macrun_" + uuid.uuid4().hex
        expected_path = f"/org/freedesktop/portal/desktop/request/{sender}/{token}"

        def add_rule(path):
            mr = MatchRule(
                type="signal",
                sender="org.freedesktop.portal.Desktop",
                interface="org.freedesktop.portal.Request",
                member="Response",
                path=path,
            )
            conn.send_and_get_reply(message_bus.AddMatch(mr))
            return mr

        rules = {expected_path}
        add_rule(expected_path)

        opts = {
            "handle_token": ("s", token),
            "modal": ("b", True),
        }
        if not is_save:
            if directory:
                opts["directory"] = ("b", True)
            if multiple:
                opts["multiple"] = ("b", True)
        else:
            if name_field:
                opts["current_name"] = ("s", name_field)
        if initial_dir and os.path.isdir(initial_dir):
            opts["current_folder"] = ("ay", list(initial_dir.encode("utf-8") + b"\x00"))

        method = "SaveFile" if is_save else "OpenFile"
        addr = DBusAddress(
            "/org/freedesktop/portal/desktop",
            bus_name="org.freedesktop.portal.Desktop",
            interface="org.freedesktop.portal.FileChooser",
        )
        rep = conn.send_and_get_reply(new_method_call(addr, method, "ssa{sv}", ("", title, opts)))
        if rep.header.message_type == MessageType.error:
            return 2
        handle = rep.body[0]
        if handle and handle not in rules:
            rules.add(handle)
            add_rule(handle)

        while True:
            msg = conn.receive()
            if msg.header.message_type != MessageType.signal:
                continue
            fields = msg.header.fields
            path = fields.get(1)  # HeaderFields.path
            iface = fields.get(2)  # HeaderFields.interface
            member = fields.get(3)  # HeaderFields.member
            if (
                iface == "org.freedesktop.portal.Request"
                and member == "Response"
                and path in rules
            ):
                code, results = msg.body
                if code == 0:
                    uris = results.get("uris", ("as", []))[1] if isinstance(results.get("uris"), tuple) else results.get("uris", [])
                    for p in decode_uris(uris):
                        print(p)
                return 0
    finally:
        conn.close()

try:
    import gi.repository.Gio  # noqa: F401
    import gi.repository.GLib  # noqa: F401
    has_gi = True
except Exception:
    has_gi = False

if has_gi:
    try:
        sys.exit(run_gi())
    except Exception:
        pass

try:
    import jeepney  # noqa: F401
    sys.exit(run_jeepney())
except Exception:
    sys.exit(2)
"#;

pub(crate) const TKINTER_FILE_PANEL_PY: &str = r#"import os
import tkinter as tk
import tkinter.filedialog as fd

is_save = os.environ.get("MACRUN_FP_IS_SAVE") == "1"
directory = os.environ.get("MACRUN_FP_DIRECTORY") == "1"
multiple = os.environ.get("MACRUN_FP_MULTIPLE") == "1"
title = os.environ.get("MACRUN_FP_TITLE") or ("Save" if is_save else "Open")
initial_dir = os.environ.get("MACRUN_FP_INITIAL_DIR") or ""
name_field = os.environ.get("MACRUN_FP_NAME_FIELD") or ""

r = tk.Tk()
r.withdraw()
kw = {"title": title}
if initial_dir and os.path.isdir(initial_dir):
    kw["initialdir"] = initial_dir
if is_save:
    if name_field:
        kw["initialfile"] = name_field
    p = fd.asksaveasfilename(**kw)
    if p:
        print(p)
elif directory:
    p = fd.askdirectory(**kw)
    if p:
        print(p)
elif multiple:
    ps = fd.askopenfilenames(**kw)
    if ps:
        print("\n".join(ps))
else:
    p = fd.askopenfilename(**kw)
    if p:
        print(p)
"#;

fn configure_file_panel_env(cmd: &mut Command, st: &FilePanelState) {
    cmd.env("MACRUN_FP_IS_SAVE", if st.is_save { "1" } else { "0" })
        .env(
            "MACRUN_FP_DIRECTORY",
            if !st.is_save && st.can_choose_dirs && !st.can_choose_files {
                "1"
            } else {
                "0"
            },
        )
        .env(
            "MACRUN_FP_MULTIPLE",
            if !st.is_save && st.allows_multiple {
                "1"
            } else {
                "0"
            },
        )
        .env("MACRUN_FP_TITLE", &st.title)
        .env("MACRUN_FP_INITIAL_DIR", &st.initial_dir)
        .env("MACRUN_FP_NAME_FIELD", &st.name_field);
}

fn run_portal_file_panel(st: &FilePanelState) -> Option<Vec<String>> {
    let mut cmd = Command::new("python3");
    cmd.args(["-c", PORTAL_FILE_PANEL_PY]);
    configure_file_panel_env(&mut cmd, st);
    let out = cmd.output().ok()?;
    if out.status.code() == Some(0) {
        let txt = String::from_utf8_lossy(&out.stdout);
        return Some(
            txt.lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect(),
        );
    }
    None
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
    // Try XDG Desktop Portal first (native Wayland/KDE/GNOME dialog, zero extra binaries needed).
    if let Some(paths) = run_portal_file_panel(st) {
        return normalize(paths);
    }
    // Fallback to zenity, then kdialog, then python3 + tkinter.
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
    // Fallback to python3 + tkinter filedialog (works on Linux hosts without portal/zenity/kdialog).
    let mut tcmd = Command::new("python3");
    tcmd.args(["-c", TKINTER_FILE_PANEL_PY]);
    configure_file_panel_env(&mut tcmd, st);
    if let Ok(out) = tcmd.output() {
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
