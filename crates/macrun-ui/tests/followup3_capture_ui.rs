use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static TMP_SEQ: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let id = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "macrun_ui_followup3_test_{label}_{}_{}",
        std::process::id(),
        id
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn macrun_ui_bin() -> &'static str {
    env!("CARGO_BIN_EXE_macrun-ui")
}

#[test]
fn macrun_ui_list_scenes_includes_expected_scenes() {
    let out = Command::new(macrun_ui_bin())
        .arg("--list-scenes")
        .output()
        .expect("run macrun-ui --list-scenes");
    assert!(
        out.status.success(),
        "macrun-ui --list-scenes failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    for scene in ["default", "settings", "new-mac", "light"] {
        assert!(
            stdout.lines().any(|l| l.trim() == scene),
            "expected scene '{scene}' in --list-scenes output:\n{stdout}"
        );
    }
}

#[test]
fn macrun_ui_renders_single_capture_debug_button_across_scenes() {
    let dir = temp_dir("scenes");
    for scene in ["default", "settings", "light"] {
        let tree_path = dir.join(format!("tree_{scene}.json"));
        let out = Command::new(macrun_ui_bin())
            .args([
                "--scene",
                scene,
                "--tree",
                tree_path.to_str().unwrap(),
            ])
            .output()
            .expect("run macrun-ui --tree");
        assert!(
            out.status.success(),
            "macrun-ui --scene {scene} --tree failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let tree_json = fs::read_to_string(&tree_path).expect("read exported tree json");
        let capture_key_count = tree_json.matches(r#""key": "capture-debug-btn""#).count();
        // Each keyed element appears once in the accessibility tree and once in the element tree.
        assert_eq!(
            capture_key_count, 2,
            "expected capture-debug-btn once in accessibility + once in elements for scene '{scene}', got {capture_key_count}"
        );
        let label_count = tree_json.matches(r#""name": "Capture / Debug""#).count();
        assert_eq!(
            label_count, 1,
            "expected exactly one accessible button named 'Capture / Debug' in scene '{scene}', got {label_count}"
        );
    }

    // Modal scene also exports cleanly without crashing.
    let modal_tree = dir.join("tree_new_mac.json");
    let modal_out = Command::new(macrun_ui_bin())
        .args([
            "--scene",
            "new-mac",
            "--tree",
            modal_tree.to_str().unwrap(),
        ])
        .output()
        .expect("run macrun-ui --scene new-mac --tree");
    assert!(modal_out.status.success());
    let modal_json = fs::read_to_string(&modal_tree).unwrap();
    assert!(modal_json.contains(r#""key": "new-mac-dialog""#));

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn macrun_ui_clicking_capture_debug_populates_snapshot_and_saves_full_file() {
    let dir = temp_dir("capture_script");
    let script_path = dir.join("capture_script.json");
    let tree_path = dir.join("after_capture.json");
    let saved_path = dir.join("saved_snapshot.txt");

    let script = format!(
        r#"[
  {{"t": 0.05, "type": "down", "key": "capture-debug-btn"}},
  {{"t": 0.08, "type": "up", "key": "capture-debug-btn"}},
  {{"t": 0.25, "type": "down", "key": "save-snapshot-btn"}},
  {{"t": 0.28, "type": "up", "key": "save-snapshot-btn"}},
  {{"t": 0.30, "type": "file-dialog", "path": "{}"}}
]"#,
        saved_path.display()
    );
    fs::write(&script_path, script).unwrap();

    let out = Command::new(macrun_ui_bin())
        .args([
            "--scene",
            "default",
            "--script",
            script_path.to_str().unwrap(),
            "--tree",
            tree_path.to_str().unwrap(),
            "--at",
            "0.45",
        ])
        .output()
        .expect("run macrun-ui --script");
    assert!(
        out.status.success(),
        "macrun-ui --script failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let after_json = fs::read_to_string(&tree_path).expect("read after_capture.json");
    assert!(
        after_json.contains(r#""key": "console-debug-snapshot""#),
        "expected console-debug-snapshot view after clicking Capture / Debug"
    );
    assert!(
        after_json.contains(r#""key": "copy-snapshot-btn""#),
        "expected Copy Snapshot button to appear after capture"
    );
    assert!(
        after_json.contains(r#""key": "save-snapshot-btn""#),
        "expected Save Snapshot... button to appear after capture"
    );
    assert!(
        after_json.contains("=== BEGIN MACRUN DEBUG SNAPSHOT ==="),
        "expected snapshot header in rendered Debug Snapshot viewer"
    );

    let saved = fs::read_to_string(&saved_path).expect("saved snapshot file must exist");
    for required in [
        "=== BEGIN MACRUN DEBUG SNAPSHOT ===",
        "--- 1. HEADER & SESSION SUMMARY ---",
        "--- 2. PROCESS TREE & THREADS ---",
        "--- 3. OPEN FILE DESCRIPTORS ---",
        "--- 4. NETWORK CONNECTIONS, LISTENING PORTS & UNIX SOCKETS ---",
        "--- 5. ENVIRONMENT & DISPLAY CONTEXT ---",
        "--- 6. CAPTURED LOGS & ANALYSIS REPORTS ---",
        "--- 7. RECENT CRASH REPORTS & MONITOR LOGS ---",
        "=== END MACRUN DEBUG SNAPSHOT ===",
    ] {
        assert!(
            saved.contains(required),
            "saved snapshot missing section '{required}'"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}
