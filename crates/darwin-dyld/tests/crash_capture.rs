use std::ffi::{c_char, c_void};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use darwin_dyld::crash::{
    CrashRegs, default_crash_dir, init_from_env, record_diag, record_signal_crash,
    record_unresolved_symbol_crash, set_abort_reason,
};
use darwin_dyld::{DarwinDlInfo, try_rt_dladdr, try_rt_dladdr_with_slide};

static TEST_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let id = TEST_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "darwin_dyld_crash_test_{label}_{}_{}",
        std::process::id(),
        id
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn default_crash_dir_handles_prefix_xdg_and_home_fallbacks() {
    match std::env::var("MACRUN_TEST_CRASH_DIR_MODE").as_deref() {
        Ok("xdg") => {
            assert_eq!(
                default_crash_dir(None),
                PathBuf::from("/tmp/xdg_custom_root/macrun/crashes")
            );
            return;
        }
        Ok("home") => {
            assert_eq!(
                default_crash_dir(None),
                PathBuf::from("/tmp/home_custom_root/.local/share/macrun/crashes")
            );
            return;
        }
        _ => {}
    }

    // Direct prefix override check
    assert_eq!(
        default_crash_dir(Some(Path::new("/var/lib/macrun/prefixes/streaming"))),
        PathBuf::from("/var/lib/macrun/prefixes/streaming/crashes")
    );

    let exe = std::env::current_exe().unwrap();

    // XDG_DATA_HOME fallback
    let st_xdg = Command::new(&exe)
        .args(["--exact", "default_crash_dir_handles_prefix_xdg_and_home_fallbacks"])
        .env("MACRUN_TEST_CRASH_DIR_MODE", "xdg")
        .env("XDG_DATA_HOME", "/tmp/xdg_custom_root")
        .env("HOME", "/tmp/home_custom_root")
        .status()
        .expect("spawn xdg child");
    assert!(st_xdg.success());

    // HOME fallback when XDG_DATA_HOME is empty/unset
    let st_home = Command::new(&exe)
        .args(["--exact", "default_crash_dir_handles_prefix_xdg_and_home_fallbacks"])
        .env("MACRUN_TEST_CRASH_DIR_MODE", "home")
        .env_remove("XDG_DATA_HOME")
        .env("HOME", "/tmp/home_custom_root")
        .status()
        .expect("spawn home child");
    assert!(st_home.success());
}

#[test]
fn try_rt_dladdr_is_nonblocking_and_handles_invalid_inputs() {
    let mut info = DarwinDlInfo {
        dli_fname: core::ptr::null(),
        dli_fbase: core::ptr::null_mut(),
        dli_sname: core::ptr::null(),
        dli_saddr: core::ptr::null_mut(),
    };
    let mut slide: isize = 12345;

    assert_eq!(try_rt_dladdr(0, &raw mut info), 0);
    assert_eq!(try_rt_dladdr(0x1234, core::ptr::null_mut()), 0);
    assert_eq!(try_rt_dladdr(0xdead_beef_cafe, &raw mut info), 0);

    assert_eq!(
        try_rt_dladdr_with_slide(0xdead_beef_cafe, &raw mut info, &raw mut slide),
        0
    );
    assert_eq!(
        try_rt_dladdr_with_slide(0xdead_beef_cafe, &raw mut info, core::ptr::null_mut()),
        0
    );
    let _unused: (*const c_char, *mut c_void) = (info.dli_fname, info.dli_fbase);
}

#[test]
fn init_from_env_exports_macrun_crash_dir_from_prefix_when_unset() {
    if std::env::var("MACRUN_TEST_INIT_ENV_CHILD").as_deref() == Ok("1") {
        let pfx = std::env::var("MACRUN_TEST_PFX").unwrap();
        init_from_env(
            "/Applications/Demo.app/Contents/MacOS/Demo",
            Some(&pfx),
            &["--flag".to_string()],
        );
        let exported = std::env::var("MACRUN_CRASH_DIR").unwrap();
        assert_eq!(exported, format!("{pfx}/crashes"));
        assert!(Path::new(&exported).is_dir());
        return;
    }

    let dir = temp_dir("init_env");
    let exe = std::env::current_exe().unwrap();
    let st = Command::new(&exe)
        .args([
            "--exact",
            "init_from_env_exports_macrun_crash_dir_from_prefix_when_unset",
        ])
        .env("MACRUN_TEST_INIT_ENV_CHILD", "1")
        .env("MACRUN_TEST_PFX", &dir)
        .env_remove("MACRUN_CRASH_DIR")
        .status()
        .expect("spawn init_env child");
    assert!(st.success());
    assert!(dir.join("crashes").is_dir());
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn signal_crash_writes_ring_buffer_registers_and_abort_reason_to_crash_file() {
    if std::env::var("MACRUN_TEST_SIG_CHILD").as_deref() == Ok("1") {
        let pfx = std::env::var("MACRUN_TEST_PFX").unwrap();
        init_from_env(
            "/Applications/Demo.app/Contents/MacOS/Demo",
            Some(&pfx),
            &["--arg1".to_string(), "val".to_string()],
        );
        // Push 80 entries into the 64-slot ring buffer to verify bounded wrap-around.
        for i in 0..80 {
            let cat = if i % 2 == 0 { "dyld" } else { "gui" };
            record_diag(cat, &format!("diag_event_{i:02}"));
        }
        set_abort_reason("Assertion failed: ring_buffer_test_reason");
        let regs = CrashRegs {
            rip: 0x0000_0001_0000_abcd,
            rsp: 0x0000_7fff_dead_0000,
            rbp: 0,
            rax: 0x1111,
            rbx: 0x2222,
            rcx: 0x3333,
            rdx: 0x4444,
            rsi: 0x5555,
            rdi: 0x6666,
            r8: 0x7777,
            r9: 0x8888,
            r10: 0x9999,
            r11: 0xaaaa,
            r12: 0xbbbb,
            r13: 0xcccc,
            r14: 0xdddd,
            r15: 0xeeee,
            eflags: 0x246,
        };
        record_signal_crash(11, 1, 0x0000_0000_0000_0048, &regs);
        std::process::exit(139);
    }

    let crash_dir = temp_dir("sig_crash");
    let exe = std::env::current_exe().unwrap();
    let out = Command::new(&exe)
        .args([
            "--exact",
            "signal_crash_writes_ring_buffer_registers_and_abort_reason_to_crash_file",
        ])
        .env("MACRUN_TEST_SIG_CHILD", "1")
        .env("MACRUN_TEST_PFX", &crash_dir)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .env("MACRUN_CRASH_STDOUT", "1")
        .output()
        .expect("spawn signal crash child");

    assert_eq!(out.status.code(), Some(139));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("--- BEGIN MACRUN CRASH REPORT ---"),
        "stderr missing report header: {stderr}"
    );
    assert!(
        stderr.contains("--- END MACRUN CRASH REPORT ---"),
        "stderr missing report footer: {stderr}"
    );

    let crash_files: Vec<PathBuf> = fs::read_dir(&crash_dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("crash_") && n.ends_with(".txt"))
        })
        .collect();
    assert_eq!(crash_files.len(), 1, "expected 1 crash file in {crash_dir:?}");

    let report = fs::read_to_string(&crash_files[0]).unwrap();
    assert!(report.contains("--- BEGIN MACRUN CRASH REPORT ---"));
    assert!(report.contains("--- END MACRUN CRASH REPORT ---"));
    assert!(report.contains("Kind: SIGNAL"));
    assert!(report.contains("Signal: SIGSEGV (11)"));
    assert!(report.contains("FaultAddress: 0x48"));
    assert!(report.contains("Executable: /Applications/Demo.app/Contents/MacOS/Demo"));
    assert!(report.contains("Args: --arg1 val"));
    assert!(report.contains("Reason: Assertion failed: ring_buffer_test_reason"));
    assert!(report.contains("rip=0x000000010000abcd"));
    assert!(report.contains("rsp=0x00007fffdead0000"));
    assert!(report.contains("rbp=0x0000000000000000"));
    assert!(report.contains("RecentDiagnostics:"));
    assert!(
        report.contains("[gui] diag_event_79"),
        "missing latest ring buffer entry in:\n{report}"
    );
    assert!(
        report.contains("[dyld] diag_event_16"),
        "missing 64th-from-last ring buffer entry in:\n{report}"
    );
    assert!(
        !report.contains("diag_event_00"),
        "oldest entry should have been overwritten by 64-slot ring buffer"
    );

    let _ = fs::remove_dir_all(&crash_dir);
}

#[test]
fn unresolved_symbol_crash_emits_crash_report_and_exits_127() {
    if std::env::var("MACRUN_TEST_UNRES_CHILD").as_deref() == Ok("1") {
        init_from_env("/Applications/ClickTest.app/Contents/MacOS/ClickTest", None, &[]);
        record_diag("objc", "mouseDown: delivered to view");
        record_unresolved_symbol_crash(
            c"_GetIconRef".as_ptr(),
            0x0000_0001_0004_2000,
            0x0000_7fff_8000_1000,
            0,
        );
    }

    let crash_dir = temp_dir("unres_crash");
    let exe = std::env::current_exe().unwrap();
    let out = Command::new(&exe)
        .args([
            "--exact",
            "unresolved_symbol_crash_emits_crash_report_and_exits_127",
        ])
        .env("MACRUN_TEST_UNRES_CHILD", "1")
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .expect("spawn unresolved symbol crash child");

    assert_eq!(out.status.code(), Some(127));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        stderr.contains("[macrun] fatal: called unimplemented macOS symbol '_GetIconRef'"),
        "stderr={stderr}"
    );
    assert!(stderr.contains("--- BEGIN MACRUN CRASH REPORT ---"));

    let crash_files: Vec<PathBuf> = fs::read_dir(&crash_dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("crash_") && n.ends_with(".txt"))
        })
        .collect();
    assert_eq!(crash_files.len(), 1);

    let report = fs::read_to_string(&crash_files[0]).unwrap();
    assert!(report.contains("Kind: UNRESOLVED_SYMBOL"));
    assert!(report.contains("Reason: called unimplemented macOS symbol '_GetIconRef'"));
    assert!(report.contains("rip=0x0000000100042000"));
    assert!(report.contains("rsp=0x00007fff80001000"));
    assert!(report.contains("[objc] mouseDown: delivered to view"));

    let _ = fs::remove_dir_all(&crash_dir);
}
