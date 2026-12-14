//! Conformance verifier & regression tests for `Goldia.app` (`macrun goldia`).
//!
//! 1. Deterministically exercises the JSON probe diff engine (int/uint/float-eps/bool/string/hex/trace),
//!    crash/missing-probe detection, pure-Rust PNG encoder/decoder, RMSE + 8×8-block SSIM image comparison,
//!    and diff-heatmap PNG generation.
//! 2. Automatically executes the real Mac-built `Goldia.app` end-to-end under `macrun` whenever
//!    `MACRUN_GOLDIA_DIR` or `../goldia/dist` contains `Goldia.app` + `golden-baseline/`.

use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use macrun::goldia::{
    compare_png_frames, discover_goldia_bundle, encode_png_rgba, parse_json, render_markdown_report,
    verify_directories,
};

fn unique_test_dir(tag: &str) -> PathBuf {
    let dir = env::temp_dir().join(format!(
        "macrun_goldia_test_{}_{}",
        tag,
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).expect("create temp test dir");
    dir
}

#[test]
fn json_parser_and_metric_conformance_diff() {
    let root = unique_test_dir("json_diff");
    let golden = root.join("golden-baseline");
    let actual_ok = root.join("linux-ok");
    let actual_bad = root.join("linux-bad");

    fs::create_dir_all(golden.join("probes")).unwrap();
    fs::create_dir_all(actual_ok.join("probes")).unwrap();
    fs::create_dir_all(actual_bad.join("probes")).unwrap();

    fs::write(
        golden.join("manifest.json"),
        r#"{"app":"Goldia","sysname":"Darwin","os_version":"Version 15.2"}"#,
    )
    .unwrap();
    fs::write(
        actual_ok.join("manifest.json"),
        r#"{"app":"Goldia","sysname":"Darwin","os_version":"macrun 15.2"}"#,
    )
    .unwrap();

    let golden_suite = r#"{
        "suite": "01_SystemABI",
        "total": 2,
        "passed": 2,
        "failed": 0,
        "probes": [
            {
                "name": "stat64_layout",
                "status": "pass",
                "assertions": 4,
                "failures": [],
                "metrics": {
                    "sizeof_stat": {"type": "int", "value": 144},
                    "rms_tone": {"type": "float", "value": 0.707106, "eps": 0.001},
                    "kvo_order": {"type": "trace", "value": ["willChange", "didChange", "observerFired"]},
                    "digest": {"type": "hex", "value": "0xcbf29ce484222325"}
                }
            },
            {
                "name": "tsd_destructor",
                "status": "pass",
                "assertions": 2,
                "failures": [],
                "metrics": {
                    "fired": {"type": "bool", "value": true},
                    "banner": {"type": "string", "value": "GoldiaPlugin-v1"}
                }
            }
        ]
    }"#;
    fs::write(golden.join("probes/01_SystemABI.json"), golden_suite).unwrap();

    // Within float tolerance (0.7075 vs 0.707106 within eps=0.001) -> 100% PASS
    let linux_passing = golden_suite.replace("0.707106", "0.707500");
    fs::write(actual_ok.join("probes/01_SystemABI.json"), linux_passing).unwrap();

    let rep_ok = verify_directories(&golden, &actual_ok, None, None, 0.95, None).unwrap();
    assert!(rep_ok.all_passed(), "expected all probes to pass: {rep_ok:?}");
    assert_eq!(rep_ok.total_probes, 2);
    assert_eq!(rep_ok.passed_probes, 2);
    let md = render_markdown_report(&rep_ok);
    assert!(md.contains("100.0%"));

    // Out-of-spec struct size + wrong trace order -> DIFF detected accurately
    let linux_failing = r#"{
        "suite": "01_SystemABI",
        "total": 2,
        "passed": 2,
        "failed": 0,
        "probes": [
            {
                "name": "stat64_layout",
                "status": "pass",
                "assertions": 4,
                "failures": [],
                "metrics": {
                    "sizeof_stat": {"type": "int", "value": 128},
                    "rms_tone": {"type": "float", "value": 0.750000, "eps": 0.001},
                    "kvo_order": {"type": "trace", "value": ["observerFired", "didChange"]},
                    "digest": {"type": "hex", "value": "0xcbf29ce484222325"}
                }
            }
        ]
    }"#;
    fs::write(actual_bad.join("probes/01_SystemABI.json"), linux_failing).unwrap();

    let rep_bad = verify_directories(&golden, &actual_bad, None, None, 0.95, None).unwrap();
    assert!(!rep_bad.all_passed());
    assert_eq!(rep_bad.failed_probes, 2);
    assert_eq!(rep_bad.suites[0].probes[0].mismatches.len(), 3);
    assert_eq!(rep_bad.suites[0].probes[1].actual_status, "missing");

    let parsed = parse_json(r#"{"unicode":"Goldia \u2728","arr":[1,true,null]}"#).unwrap();
    assert_eq!(
        parsed.as_obj().unwrap().get("unicode").unwrap().as_str(),
        Some("Goldia ✨")
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn png_ssim_rmse_and_heatmap_diff() {
    let root = unique_test_dir("png_ssim");
    let w = 64u32;
    let h = 64u32;
    let mut img_a = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            img_a[idx] = (x * 4) as u8;
            img_a[idx + 1] = (y * 4) as u8;
            img_a[idx + 2] = 160;
            img_a[idx + 3] = 255;
        }
    }
    let png_a = encode_png_rgba(w, h, &img_a);

    // Identical frame -> SSIM == 1.0, RMSE == 0.0, no heatmap written
    let same = compare_png_frames("identical_mirror", &png_a, &png_a, 0.99, Some(&root)).unwrap();
    assert!(same.passed);
    assert!((same.ssim - 1.0).abs() < 1e-6);
    assert!(same.rmse < 1e-6);
    assert!(same.heatmap_path.is_none());

    // Minor ±2 subpixel anti-aliasing jitter -> high SSIM (> 0.99), passes 0.95 threshold
    let mut img_near = img_a.clone();
    for px in img_near.chunks_exact_mut(4) {
        px[0] = px[0].saturating_add(1);
    }
    let png_near = encode_png_rgba(w, h, &img_near);
    let near = compare_png_frames("subpixel_aa", &png_a, &png_near, 0.95, Some(&root)).unwrap();
    assert!(near.passed, "minor AA jitter should pass SSIM: {near:?}");
    assert!(near.ssim > 0.99);

    // Major visual corruption -> low SSIM, fails threshold, emits diff heatmap PNG
    let mut img_corrupt = img_a.clone();
    for px in img_corrupt.chunks_exact_mut(4) {
        px[0] = 255 - px[0];
        px[1] = 255 - px[1];
        px[2] = 12;
    }
    let png_corrupt = encode_png_rgba(w, h, &img_corrupt);
    let diff = compare_png_frames("broken_shader", &png_a, &png_corrupt, 0.92, Some(&root)).unwrap();
    assert!(!diff.passed);
    assert!(diff.ssim < 0.5);
    assert!(diff.heatmap_path.as_ref().is_some_and(|p| p.is_file()));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn run_mac_built_goldia_bundle_if_present() {
    let Some((app, baseline)) = discover_goldia_bundle(None) else {
        eprintln!(
            "[goldia_conformance] Skipping live Mach-O Goldia.app run (no Mac-built bundle at MACRUN_GOLDIA_DIR or ../goldia/dist)."
        );
        return;
    };

    let macrun_bin = env!("CARGO_BIN_EXE_macrun");
    let out_report = env::temp_dir().join(format!("goldia_live_report_{}.md", std::process::id()));
    let st = Command::new(macrun_bin)
        .args([
            "goldia",
            "verify",
            "--app",
            &app.display().to_string(),
            "--baseline",
            &baseline.display().to_string(),
            "--out",
            &out_report.display().to_string(),
        ])
        .status()
        .expect("launch macrun goldia verify");
    let _ = fs::remove_file(&out_report);
    assert!(st.success(), "Goldia.app conformance verification reported diffs");
}
