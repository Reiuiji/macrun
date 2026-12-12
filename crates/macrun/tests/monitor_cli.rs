use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

use darwin_macho::constants::*;

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn macrun_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_macrun"))
}

fn temp_dir(name: &str) -> PathBuf {
    let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "macrun_monitor_test_{name}_{}_{}",
        std::process::id(),
        id
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

// ============================================================================
// Strict RFC 8259 JSON syntax validator (zero external dependencies)
// ============================================================================

struct JsonValidator<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonValidator<'a> {
    fn new(input: &'a str) -> Self {
        Self {
            bytes: input.as_bytes(),
            pos: 0,
        }
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\r' | b'\n')
        {
            self.pos += 1;
        }
    }

    fn validate(input: &str) -> Result<(), String> {
        let mut v = JsonValidator::new(input);
        v.skip_ws();
        v.parse_value()?;
        v.skip_ws();
        if v.pos != v.bytes.len() {
            return Err(format!("trailing bytes at offset {}", v.pos));
        }
        Ok(())
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn parse_value(&mut self) -> Result<(), String> {
        self.skip_ws();
        match self.peek() {
            Some(b'{') => self.parse_object(),
            Some(b'[') => self.parse_array(),
            Some(b'"') => self.parse_string(),
            Some(b't') => self.expect_lit(b"true"),
            Some(b'f') => self.expect_lit(b"false"),
            Some(b'n') => self.expect_lit(b"null"),
            Some(b'-' | b'0'..=b'9') => self.parse_number(),
            other => Err(format!("unexpected byte {other:?} at {}", self.pos)),
        }
    }

    fn expect_lit(&mut self, lit: &[u8]) -> Result<(), String> {
        if self.bytes[self.pos..].starts_with(lit) {
            self.pos += lit.len();
            Ok(())
        } else {
            Err(format!("expected {lit:?} at {}", self.pos))
        }
    }

    fn parse_string(&mut self) -> Result<(), String> {
        if self.peek() != Some(b'"') {
            return Err(format!("expected '\"' at {}", self.pos));
        }
        self.pos += 1;
        while self.pos < self.bytes.len() {
            let b = self.bytes[self.pos];
            self.pos += 1;
            if b == b'"' {
                return Ok(());
            }
            if b == b'\\' {
                if self.pos >= self.bytes.len() {
                    return Err("unterminated escape".to_string());
                }
                let esc = self.bytes[self.pos];
                self.pos += 1;
                if esc == b'u' {
                    if self.pos + 4 > self.bytes.len() {
                        return Err("short \\u escape".to_string());
                    }
                    for &h in &self.bytes[self.pos..self.pos + 4] {
                        if !h.is_ascii_hexdigit() {
                            return Err("invalid \\u hex".to_string());
                        }
                    }
                    self.pos += 4;
                } else if !matches!(esc, b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't') {
                    return Err(format!("invalid escape \\{esc}"));
                }
            } else if b < 0x20 {
                return Err(format!("unescaped control byte {b} in string"));
            }
        }
        Err("unterminated string".to_string())
    }

    fn parse_number(&mut self) -> Result<(), String> {
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        match self.peek() {
            Some(b'0') => self.pos += 1,
            Some(b'1'..=b'9') => {
                while matches!(self.peek(), Some(b'0'..=b'9')) {
                    self.pos += 1;
                }
            }
            _ => return Err(format!("invalid number at {}", self.pos)),
        }
        if self.peek() == Some(b'.') {
            self.pos += 1;
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("expected digit after '.'".to_string());
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !matches!(self.peek(), Some(b'0'..=b'9')) {
                return Err("expected exponent digit".to_string());
            }
            while matches!(self.peek(), Some(b'0'..=b'9')) {
                self.pos += 1;
            }
        }
        Ok(())
    }

    fn parse_array(&mut self) -> Result<(), String> {
        self.pos += 1;
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(());
        }
        loop {
            self.parse_value()?;
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b']') => {
                    self.pos += 1;
                    return Ok(());
                }
                other => return Err(format!("expected ',' or ']' at {} got {other:?}", self.pos)),
            }
        }
    }

    fn parse_object(&mut self) -> Result<(), String> {
        self.pos += 1;
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(());
        }
        loop {
            self.skip_ws();
            self.parse_string()?;
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' at {}", self.pos));
            }
            self.pos += 1;
            self.parse_value()?;
            self.skip_ws();
            match self.peek() {
                Some(b',') => {
                    self.pos += 1;
                }
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(());
                }
                other => return Err(format!("expected ',' or '}}' at {} got {other:?}", self.pos)),
            }
        }
    }
}

// ============================================================================
// Minimal Mach-O 64-bit Builder
// ============================================================================

struct MachOBuilder {
    filetype: u32,
    text_code: Vec<u8>,
    data_bytes: Vec<u8>,
    dylibs: Vec<String>,
    bind_opcodes: Vec<u8>,
}

impl MachOBuilder {
    fn new(filetype: u32) -> Self {
        Self {
            filetype,
            text_code: Vec::new(),
            data_bytes: Vec::new(),
            dylibs: Vec::new(),
            bind_opcodes: Vec::new(),
        }
    }

    fn build(&self) -> Vec<u8> {
        const TEXT_VM: u64 = 0x1_0000_0000;
        const CODE_FILE_OFF: u64 = 0x1000;
        const DATA_VM: u64 = 0x1_0000_2000;
        const DATA_FILE_OFF: u64 = 0x2000;
        const LINKEDIT_VM: u64 = 0x1_0000_3000;
        const LINKEDIT_FILE_OFF: u64 = 0x3000;

        let bind_off = if !self.bind_opcodes.is_empty() {
            LINKEDIT_FILE_OFF as u32
        } else {
            0
        };

        let mut cmds: Vec<u8> = Vec::new();
        let mut ncmds = 0u32;

        if self.filetype == MH_EXECUTE {
            cmds.extend_from_slice(&encode_segment("__PAGEZERO", 0, 0x1_0000_0000, 0, 0, 0, 0));
            ncmds += 1;
        }
        cmds.extend_from_slice(&encode_segment(
            "__TEXT",
            TEXT_VM,
            0x2000,
            0,
            0x2000,
            VM_PROT_READ | VM_PROT_EXECUTE,
            VM_PROT_READ | VM_PROT_EXECUTE,
        ));
        ncmds += 1;

        cmds.extend_from_slice(&encode_segment(
            "__DATA",
            DATA_VM,
            0x1000,
            DATA_FILE_OFF,
            0x1000,
            VM_PROT_READ | VM_PROT_WRITE,
            VM_PROT_READ | VM_PROT_WRITE,
        ));
        ncmds += 1;

        let le_size = self.bind_opcodes.len().max(0x1000) as u64;
        cmds.extend_from_slice(&encode_segment(
            "__LINKEDIT",
            LINKEDIT_VM,
            (le_size + 0xfff) & !0xfff,
            LINKEDIT_FILE_OFF,
            self.bind_opcodes.len() as u64,
            VM_PROT_READ,
            VM_PROT_READ,
        ));
        ncmds += 1;

        for d in &self.dylibs {
            cmds.extend_from_slice(&encode_load_dylib(d));
            ncmds += 1;
        }

        if !self.bind_opcodes.is_empty() {
            let mut di = Vec::with_capacity(48);
            di.extend_from_slice(&LC_DYLD_INFO_ONLY.to_le_bytes());
            di.extend_from_slice(&48u32.to_le_bytes());
            di.extend_from_slice(&0u32.to_le_bytes()); // rebase_off
            di.extend_from_slice(&0u32.to_le_bytes()); // rebase_size
            di.extend_from_slice(&bind_off.to_le_bytes());
            di.extend_from_slice(&(self.bind_opcodes.len() as u32).to_le_bytes());
            di.extend_from_slice(&[0u8; 24]);
            cmds.extend_from_slice(&di);
            ncmds += 1;
        }

        if self.filetype == MH_EXECUTE {
            let mut lc = Vec::with_capacity(24);
            lc.extend_from_slice(&LC_MAIN.to_le_bytes());
            lc.extend_from_slice(&24u32.to_le_bytes());
            lc.extend_from_slice(&CODE_FILE_OFF.to_le_bytes());
            lc.extend_from_slice(&0u64.to_le_bytes());
            cmds.extend_from_slice(&lc);
            ncmds += 1;
        }

        let total_size = LINKEDIT_FILE_OFF as usize + self.bind_opcodes.len().max(0x1000);
        let mut out = vec![0u8; total_size];

        out[0..4].copy_from_slice(&MH_MAGIC_64.to_le_bytes());
        out[4..8].copy_from_slice(&CPU_TYPE_X86_64.to_le_bytes());
        out[8..12].copy_from_slice(&3u32.to_le_bytes());
        out[12..16].copy_from_slice(&self.filetype.to_le_bytes());
        out[16..20].copy_from_slice(&ncmds.to_le_bytes());
        out[20..24].copy_from_slice(&(cmds.len() as u32).to_le_bytes());
        out[24..28].copy_from_slice(&(MH_NOUNDEFS | MH_DYLDLINK | MH_TWOLEVEL | MH_PIE).to_le_bytes());
        out[28..32].copy_from_slice(&0u32.to_le_bytes());

        out[32..32 + cmds.len()].copy_from_slice(&cmds);
        assert!(self.text_code.len() <= 0x1000);
        out[CODE_FILE_OFF as usize..CODE_FILE_OFF as usize + self.text_code.len()]
            .copy_from_slice(&self.text_code);
        assert!(self.data_bytes.len() <= 0x1000);
        out[DATA_FILE_OFF as usize..DATA_FILE_OFF as usize + self.data_bytes.len()]
            .copy_from_slice(&self.data_bytes);
        out[LINKEDIT_FILE_OFF as usize..LINKEDIT_FILE_OFF as usize + self.bind_opcodes.len()]
            .copy_from_slice(&self.bind_opcodes);
        out
    }
}

fn encode_segment(
    name: &str,
    vmaddr: u64,
    vmsize: u64,
    fileoff: u64,
    filesize: u64,
    maxprot: u32,
    initprot: u32,
) -> Vec<u8> {
    let mut b = vec![0u8; 72];
    b[0..4].copy_from_slice(&LC_SEGMENT_64.to_le_bytes());
    b[4..8].copy_from_slice(&72u32.to_le_bytes());
    let nb = name.as_bytes();
    b[8..8 + nb.len().min(16)].copy_from_slice(&nb[..nb.len().min(16)]);
    b[24..32].copy_from_slice(&vmaddr.to_le_bytes());
    b[32..40].copy_from_slice(&vmsize.to_le_bytes());
    b[40..48].copy_from_slice(&fileoff.to_le_bytes());
    b[48..56].copy_from_slice(&filesize.to_le_bytes());
    b[56..60].copy_from_slice(&maxprot.to_le_bytes());
    b[60..64].copy_from_slice(&initprot.to_le_bytes());
    b
}

fn encode_load_dylib(name: &str) -> Vec<u8> {
    let raw_len = 24 + name.len() + 1;
    let cmdsize = (raw_len + 7) & !7;
    let mut b = vec![0u8; cmdsize];
    b[0..4].copy_from_slice(&LC_LOAD_DYLIB.to_le_bytes());
    b[4..8].copy_from_slice(&(cmdsize as u32).to_le_bytes());
    b[8..12].copy_from_slice(&24u32.to_le_bytes());
    b[24..24 + name.len()].copy_from_slice(name.as_bytes());
    b
}

fn encode_uleb128(mut v: u64, out: &mut Vec<u8>) {
    loop {
        let mut byte = (v & 0x7f) as u8;
        v >>= 7;
        if v != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if v == 0 {
            break;
        }
    }
}

fn encode_single_bind_seg(seg_idx: u8, sym: &str) -> Vec<u8> {
    let mut binds = Vec::new();
    binds.push(BIND_OPCODE_SET_DYLIB_ORDINAL_IMM | 1);
    binds.push(BIND_OPCODE_SET_TYPE_IMM | BIND_TYPE_POINTER);
    binds.push(BIND_OPCODE_SET_SEGMENT_AND_OFFSET_ULEB | seg_idx);
    encode_uleb128(0x00, &mut binds);
    binds.push(BIND_OPCODE_SET_SYMBOL_TRAILING_FLAGS_IMM);
    binds.extend_from_slice(sym.as_bytes());
    binds.push(0);
    binds.push(BIND_OPCODE_DO_BIND);
    binds.push(BIND_OPCODE_DONE);
    binds
}

fn assemble_x86_64(asm_src: &str) -> Vec<u8> {
    let dir = temp_dir("asm");
    let s_path = dir.join("code.s");
    let o_path = dir.join("code.o");
    let bin_path = dir.join("code.bin");
    let full = format!(".intel_syntax noprefix\n.text\n{asm_src}\n");
    fs::write(&s_path, full).unwrap();

    let st = Command::new("as")
        .args(["--64", "-o"])
        .arg(&o_path)
        .arg(&s_path)
        .status()
        .expect("GNU as must be installed");
    assert!(st.success(), "as failed");

    let st = Command::new("objcopy")
        .args(["-O", "binary", "-j", ".text"])
        .arg(&o_path)
        .arg(&bin_path)
        .status()
        .expect("objcopy must be installed");
    assert!(st.success(), "objcopy failed");

    let bytes = fs::read(&bin_path).unwrap();
    let _ = fs::remove_dir_all(&dir);
    bytes
}

fn build_app_bundle(
    root: &std::path::Path,
    name: &str,
    main_bytes: &[u8],
    plugins: &[(&str, &[u8])],
) -> PathBuf {
    let app = root.join(format!("{name}.app"));
    let macos = app.join("Contents").join("MacOS");
    let plugins_dir = app.join("Contents").join("PlugIns");
    fs::create_dir_all(&macos).unwrap();
    fs::write(
        app.join("Contents").join("Info.plist"),
        format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
             <plist version=\"1.0\"><dict>\n\
             <key>CFBundleExecutable</key><string>{name}</string>\n\
             <key>CFBundleIdentifier</key><string>dev.macrun.test.{name}</string>\n\
             </dict></plist>\n"
        ),
    )
    .unwrap();
    fs::write(macos.join(name), main_bytes).unwrap();
    if !plugins.is_empty() {
        fs::create_dir_all(&plugins_dir).unwrap();
        for (rel, bytes) in plugins {
            let p = plugins_dir.join(rel);
            if let Some(parent) = p.parent() {
                fs::create_dir_all(parent).unwrap();
            }
            fs::write(p, bytes).unwrap();
        }
    }
    app
}

// ============================================================================
// M2 Tests: macrun doctor / --latest / --json
// ============================================================================

#[test]
fn doctor_preserves_exit_zero_and_supports_latest_and_json() {
    let dir = temp_dir("doctor");
    let crash_dir = dir.join("crashes");
    let prefix_dir = dir.join("prefix");
    fs::create_dir_all(&crash_dir).unwrap();
    fs::create_dir_all(&prefix_dir).unwrap();

    // 1. Baseline doctor with 0 crashes -> exit 0
    let out0 = Command::new(macrun_bin())
        .args(["doctor", "--prefix"])
        .arg(&prefix_dir)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .expect("run macrun doctor");
    assert!(out0.status.success(), "doctor failed: {out0:?}");
    let s0 = String::from_utf8_lossy(&out0.stdout);
    assert!(s0.contains("macrun host environment check:"), "out={s0}");
    assert!(s0.contains("Linux SUD:"), "out={s0}");
    assert!(s0.contains("Recent Crashes: none"), "out={s0}");

    // 2. doctor --latest with 0 crashes -> exit 0 + "No crash reports recorded."
    let out_latest_empty = Command::new(macrun_bin())
        .args(["doctor", "--latest", "--prefix"])
        .arg(&prefix_dir)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .expect("run macrun doctor --latest");
    assert!(out_latest_empty.status.success());
    let s_le = String::from_utf8_lossy(&out_latest_empty.stdout);
    assert!(
        s_le.contains("No crash reports recorded."),
        "missing empty-crash message in:\n{s_le}"
    );

    // 3. doctor --latest --json with 0 crashes -> valid JSON
    let out_latest_empty_json = Command::new(macrun_bin())
        .args(["doctor", "--latest", "--json", "--prefix"])
        .arg(&prefix_dir)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .expect("run macrun doctor --latest --json");
    assert!(out_latest_empty_json.status.success());
    let j_le = String::from_utf8_lossy(&out_latest_empty_json.stdout);
    JsonValidator::validate(&j_le).unwrap_or_else(|e| panic!("invalid JSON: {e}\n{j_le}"));
    assert!(j_le.contains("\"found\": false"), "json={j_le}");
    assert!(j_le.contains("No crash reports recorded."), "json={j_le}");

    // 4. Write a synthetic historical crash file into MACRUN_CRASH_DIR
    let crash_file = crash_dir.join("crash_4242.txt");
    fs::write(
        &crash_file,
        "--- BEGIN MACRUN CRASH REPORT ---\n\
         Kind: UNRESOLVED_SYMBOL\n\
         PID: 4242\n\
         TID: 4242\n\
         Executable: /Applications/Dummy.app/Contents/MacOS/Dummy\n\
         Reason: called unimplemented macOS symbol '_GetIconRef'\n\
         Registers:\n\
         \x20 rip=0x0000000100001000 rsp=0x00007fff00001000 rbp=0x0000000000000000 eflags=0x202\n\
         Backtrace:\n\
         \x20 # 0 0x0000000100001000  Dummy (base=0x100000000 slide=0x0 +0x1000)  <unknown>\n\
         RecentDiagnostics:\n\
         \x20 [objc] mouseDown\n\
         --- END MACRUN CRASH REPORT ---\n",
    )
    .unwrap();

    // doctor default still exits 0 even with historical crash files present
    let out_hist = Command::new(macrun_bin())
        .args(["doctor", "--prefix"])
        .arg(&prefix_dir)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .expect("run macrun doctor with crash history");
    assert!(
        out_hist.status.success(),
        "doctor must preserve exit 0 with historical crashes"
    );
    let s_hist = String::from_utf8_lossy(&out_hist.stdout);
    assert!(s_hist.contains("Recent Crashes: 1 file(s) found"), "out={s_hist}");

    // doctor --json with historical crash -> valid JSON
    let out_hist_json = Command::new(macrun_bin())
        .args(["doctor", "--json", "--prefix"])
        .arg(&prefix_dir)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .expect("run macrun doctor --json");
    assert!(out_hist_json.status.success());
    let j_hist = String::from_utf8_lossy(&out_hist_json.stdout);
    JsonValidator::validate(&j_hist).unwrap_or_else(|e| panic!("invalid JSON: {e}\n{j_hist}"));
    assert!(j_hist.contains("recent_crashes"), "json={j_hist}");

    // doctor --latest with crash file -> prints copy-pasteable report block
    let out_latest = Command::new(macrun_bin())
        .args(["doctor", "--latest", "--prefix"])
        .arg(&prefix_dir)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .expect("run macrun doctor --latest with crash");
    assert!(out_latest.status.success());
    let s_latest = String::from_utf8_lossy(&out_latest.stdout);
    assert!(s_latest.contains("--- BEGIN MACRUN CRASH REPORT ---"), "out={s_latest}");
    assert!(s_latest.contains("--- END MACRUN CRASH REPORT ---"), "out={s_latest}");
    assert!(s_latest.contains("UNIMPLEMENTED_SYMBOL"), "out={s_latest}");
    assert!(s_latest.contains("_GetIconRef"), "out={s_latest}");

    // doctor --latest --json with crash file -> valid JSON with found: true
    let out_latest_json = Command::new(macrun_bin())
        .args(["doctor", "--latest", "--json", "--prefix"])
        .arg(&prefix_dir)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .expect("run macrun doctor --latest --json with crash");
    assert!(out_latest_json.status.success());
    let j_latest = String::from_utf8_lossy(&out_latest_json.stdout);
    JsonValidator::validate(&j_latest).unwrap_or_else(|e| panic!("invalid JSON: {e}\n{j_latest}"));
    assert!(j_latest.contains("\"found\": true"), "json={j_latest}");

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// M2 & M3 Tests: macrun analyze (synthetic plugin audit + live Blackmagic bundle)
// ============================================================================

#[test]
fn analyze_scans_plugins_and_audits_blackmagic_if_installed() {
    let dir = temp_dir("analyze");
    let crash_dir = dir.join("crashes");
    fs::create_dir_all(&crash_dir).unwrap();

    // 1. Clean executable + plugin with resolved symbol (_GetIconRef) and unresolved symbol (_MissingTestPluginSym)
    let clean_code = assemble_x86_64("_main:\n xor eax, eax\n ret\n");
    let mut main_b = MachOBuilder::new(MH_EXECUTE);
    main_b.text_code = clean_code;
    main_b.data_bytes = vec![0u8; 16];
    main_b.dylibs.push("/usr/lib/libSystem.B.dylib".to_string());
    main_b.bind_opcodes = encode_single_bind_seg(2, "_puts");
    let main_bytes = main_b.build();

    let mut clean_plug = MachOBuilder::new(MH_DYLIB);
    clean_plug.text_code = vec![0xc3];
    clean_plug.data_bytes = vec![0u8; 16];
    clean_plug
        .dylibs
        .push("/System/Library/Frameworks/ApplicationServices.framework/ApplicationServices".to_string());
    clean_plug.bind_opcodes = encode_single_bind_seg(1, "_GetIconRef");
    let clean_plug_bytes = clean_plug.build();

    let mut bad_plug = MachOBuilder::new(MH_DYLIB);
    bad_plug.text_code = vec![0xc3];
    bad_plug.data_bytes = vec![0u8; 16];
    bad_plug.dylibs.push("/usr/lib/libSystem.B.dylib".to_string());
    bad_plug.bind_opcodes = encode_single_bind_seg(1, "_NonExistentPluginSymbol_XYZ");
    let bad_plug_bytes = bad_plug.build();

    let app = build_app_bundle(
        &dir,
        "PluginAuditApp",
        &main_bytes,
        &[
            ("platforms/libCleanPlugin.dylib", &clean_plug_bytes),
            ("styles/libBrokenPlugin.dylib", &bad_plug_bytes),
        ],
    );

    let out_txt = Command::new(macrun_bin())
        .args(["analyze"])
        .arg(&app)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .expect("run macrun analyze");
    assert!(out_txt.status.success());
    let s_txt = String::from_utf8_lossy(&out_txt.stdout);
    assert!(s_txt.contains("2 Mach-O scanned, 1 with unresolved symbols"), "out={s_txt}");
    assert!(s_txt.contains("libBrokenPlugin.dylib"), "out={s_txt}");
    assert!(s_txt.contains("_NonExistentPluginSymbol_XYZ"), "out={s_txt}");
    assert!(!s_txt.contains("libCleanPlugin.dylib ->"), "clean plugin should have 0 issues:\n{s_txt}");

    let out_json = Command::new(macrun_bin())
        .args(["analyze", "--json"])
        .arg(&app)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .expect("run macrun analyze --json");
    assert!(out_json.status.success());
    let j_str = String::from_utf8_lossy(&out_json.stdout);
    JsonValidator::validate(&j_str).unwrap_or_else(|e| panic!("invalid JSON: {e}\n{j_str}"));
    assert!(j_str.contains("\"main_unresolved_count\": 0"), "json={j_str}");
    assert!(j_str.contains("_NonExistentPluginSymbol_XYZ"), "json={j_str}");

    // 2. Live Blackmagic Streaming Setup.app audit (if present in host prefix)
    let bm_prefix = PathBuf::from(
        "/home/okuu/distroshelf/archeon/.local/share/macrun/prefixes/streaming",
    );
    let bm_app = bm_prefix.join(
        "Applications/Blackmagic Streaming/Blackmagic Streaming Setup.app",
    );
    if bm_app.exists() {
        let bm_out = Command::new(macrun_bin())
            .args(["analyze", "--prefix"])
            .arg(&bm_prefix)
            .arg("--json")
            .arg(&bm_app)
            .env("MACRUN_CRASH_DIR", &crash_dir)
            .output()
            .expect("run macrun analyze on Blackmagic Streaming Setup.app");
        assert!(bm_out.status.success(), "analyze failed: {bm_out:?}");
        let bm_json = String::from_utf8_lossy(&bm_out.stdout);
        JsonValidator::validate(&bm_json)
            .unwrap_or_else(|e| panic!("invalid Blackmagic JSON: {e}\n{bm_json}"));
        assert!(
            bm_json.contains("\"main_unresolved_count\": 0"),
            "main binary had unresolved symbols:\n{bm_json}"
        );
        // Every scanned plugin must have unresolved_count: 0 (M3 acceptance criterion)
        let unresolved_nonzero = bm_json
            .match_indices("\"unresolved_count\": ")
            .any(|(idx, pat)| {
                let rest = &bm_json[idx + pat.len()..];
                !rest.starts_with('0')
            });
        assert!(
            !unresolved_nonzero,
            "expected 0 unresolved symbols across all Blackmagic plugins:\n{bm_json}"
        );
        for key_plugin in [
            "libqcocoa.dylib",
            "libqmacstyle.dylib",
            "libVideoStreamingD2Plugin.dylib",
            "libVideoStreamingSDPlugin.dylib",
            "libqopensslbackend.dylib",
        ] {
            assert!(
                bm_json.contains(key_plugin),
                "expected {key_plugin} in plugin audit:\n{bm_json}"
            );
        }
    } else {
        eprintln!(
            "skipping live Blackmagic Streaming Setup.app audit (not found at {})",
            bm_app.display()
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// M2 Tests: macrun analyze --monitor & macrun run --monitor
// ============================================================================

#[test]
fn monitor_captures_unresolved_signal_abort_ok_and_timeout_sessions() {
    let dir = temp_dir("monitor_sessions");
    let crash_dir = dir.join("crashes");
    fs::create_dir_all(&crash_dir).unwrap();

    // Case 1: UNIMPLEMENTED_SYMBOL via `macrun analyze --monitor --out <file>`
    let unres_code = assemble_x86_64(
        r#"
    _main:
        push rbp
        mov rbp, rsp
        lea r10, [rip + 0x1000 - (. + 7 - _main)]
        call [r10]
        xor eax, eax
        leave
        ret
    "#,
    );
    let mut unres_b = MachOBuilder::new(MH_EXECUTE);
    unres_b.text_code = unres_code;
    unres_b.data_bytes = vec![0u8; 16];
    unres_b
        .dylibs
        .push("/System/Library/Frameworks/AppKit.framework/AppKit".to_string());
    unres_b.bind_opcodes = encode_single_bind_seg(2, "_MacrunUnimplementedTestSymbol");
    let unres_bin = dir.join("unres_target");
    fs::write(&unres_bin, unres_b.build()).unwrap();

    let out_unres_file = dir.join("unres_report.txt");
    let res_unres = Command::new(macrun_bin())
        .args(["analyze", "--monitor", "--out"])
        .arg(&out_unres_file)
        .arg(&unres_bin)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .expect("run analyze --monitor on unresolved target");
    assert!(
        !res_unres.status.success(),
        "expected non-zero exit for UNIMPLEMENTED_SYMBOL"
    );
    let s_unres = String::from_utf8_lossy(&res_unres.stdout);
    assert!(s_unres.contains("--- BEGIN MACRUN CRASH REPORT ---"), "out={s_unres}");
    assert!(s_unres.contains("--- END MACRUN CRASH REPORT ---"), "out={s_unres}");
    assert!(s_unres.contains("Verdict:          UNIMPLEMENTED_SYMBOL"), "out={s_unres}");
    assert!(s_unres.contains("_MacrunUnimplementedTestSymbol"), "out={s_unres}");

    let file_unres = fs::read_to_string(&out_unres_file).unwrap();
    assert_eq!(file_unres, s_unres);
    // Also verify <session_dir>/report.txt exists by parsing "Saved Report:"
    let saved_line = s_unres
        .lines()
        .find(|l| l.starts_with("Saved Report:"))
        .expect("missing Saved Report line");
    let saved_path = PathBuf::from(saved_line.trim_start_matches("Saved Report:").trim());
    assert!(saved_path.is_file(), "session report.txt missing at {saved_path:?}");

    // Case 2: SIGSEGV crash via `macrun run --monitor --out <file>`
    let segv_code = assemble_x86_64(
        r#"
    _main:
        push rbp
        mov rbp, rsp
        xor eax, eax
        mov eax, [rax]
        leave
        ret
    "#,
    );
    let mut segv_b = MachOBuilder::new(MH_EXECUTE);
    segv_b.text_code = segv_code;
    segv_b.data_bytes = vec![0u8; 16];
    let segv_bin = dir.join("segv_target");
    fs::write(&segv_bin, segv_b.build()).unwrap();

    let out_segv_file = dir.join("segv_report.txt");
    let res_segv = Command::new(macrun_bin())
        .args(["run", "--monitor", "--out"])
        .arg(&out_segv_file)
        .arg(&segv_bin)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .expect("run run --monitor on segv target");
    assert!(!res_segv.status.success(), "expected non-zero exit for SIGSEGV");
    let s_segv = String::from_utf8_lossy(&res_segv.stdout);
    assert!(s_segv.contains("Verdict:          CRASHED"), "out={s_segv}");
    assert!(s_segv.contains("SIGSEGV"), "out={s_segv}");
    assert!(s_segv.contains("Registers:"), "out={s_segv}");
    assert!(out_segv_file.is_file());

    // Verify --json on crashing monitor target produces valid JSON and non-zero exit
    let res_segv_json = Command::new(macrun_bin())
        .args(["analyze", "--monitor", "--json"])
        .arg(&segv_bin)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .expect("run analyze --monitor --json on segv target");
    assert!(!res_segv_json.status.success());
    let j_segv = String::from_utf8_lossy(&res_segv_json.stdout);
    JsonValidator::validate(&j_segv).unwrap_or_else(|e| panic!("invalid JSON: {e}\n{j_segv}"));
    assert!(j_segv.contains("\"verdict\": \"CRASHED\""), "json={j_segv}");

    // Case 3: SIGABRT via `_abort` -> protected handler captures SIGABRT -> Verdict: ABORTED
    let abort_code = assemble_x86_64(
        r#"
    _main:
        push rbp
        mov rbp, rsp
        lea r10, [rip + 0x1000 - (. + 7 - _main)]
        call [r10]
        xor eax, eax
        leave
        ret
    "#,
    );
    let mut abort_b = MachOBuilder::new(MH_EXECUTE);
    abort_b.text_code = abort_code;
    abort_b.data_bytes = vec![0u8; 16];
    abort_b.dylibs.push("/usr/lib/libSystem.B.dylib".to_string());
    abort_b.bind_opcodes = encode_single_bind_seg(2, "_abort");
    let abort_bin = dir.join("abort_target");
    fs::write(&abort_bin, abort_b.build()).unwrap();

    let res_abort = Command::new(macrun_bin())
        .args(["analyze", "--monitor"])
        .arg(&abort_bin)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .expect("run analyze --monitor on abort target");
    assert!(!res_abort.status.success());
    let s_abort = String::from_utf8_lossy(&res_abort.stdout);
    assert!(s_abort.contains("Verdict:          ABORTED"), "out={s_abort}");
    assert!(s_abort.contains("SIGABRT"), "out={s_abort}");

    // Case 4: Clean exit 0 -> Verdict: OK
    let ok_code = assemble_x86_64(
        r#"
    _main:
        xor eax, eax
        ret
    "#,
    );
    let mut ok_b = MachOBuilder::new(MH_EXECUTE);
    ok_b.text_code = ok_code;
    ok_b.data_bytes = vec![0u8; 16];
    let ok_bin = dir.join("ok_target");
    fs::write(&ok_bin, ok_b.build()).unwrap();

    let res_ok = Command::new(macrun_bin())
        .args(["analyze", "--monitor"])
        .arg(&ok_bin)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .expect("run analyze --monitor on ok target");
    assert!(res_ok.status.success(), "ok target failed: {res_ok:?}");
    let s_ok = String::from_utf8_lossy(&res_ok.stdout);
    assert!(s_ok.contains("Verdict:          OK"), "out={s_ok}");

    // Case 5: Timeout -> Verdict: TIMEOUT with exit 0
    let spin_code = assemble_x86_64(
        r#"
    _main:
        jmp _main
    "#,
    );
    let mut spin_b = MachOBuilder::new(MH_EXECUTE);
    spin_b.text_code = spin_code;
    spin_b.data_bytes = vec![0u8; 16];
    let spin_bin = dir.join("spin_target");
    fs::write(&spin_bin, spin_b.build()).unwrap();

    let res_timeout = Command::new(macrun_bin())
        .args(["analyze", "--monitor", "--timeout", "1"])
        .arg(&spin_bin)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .expect("run analyze --monitor --timeout 1 on spin target");
    assert!(res_timeout.status.success(), "timeout should exit 0: {res_timeout:?}");
    let s_timeout = String::from_utf8_lossy(&res_timeout.stdout);
    assert!(s_timeout.contains("Verdict:          TIMEOUT"), "out={s_timeout}");

    let _ = fs::remove_dir_all(&dir);
}
