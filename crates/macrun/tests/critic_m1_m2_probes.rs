use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use darwin_macho::constants::*;

static TEMP_COUNTER: AtomicUsize = AtomicUsize::new(0);

fn macrun_bin() -> PathBuf {
    PathBuf::from(env!("CARGO_BIN_EXE_macrun"))
}

fn temp_dir(name: &str) -> PathBuf {
    let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "macrun_critic_m1m2_{name}_{}_{}",
        std::process::id(),
        id
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

struct TempGuard(PathBuf);
impl Drop for TempGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

struct PidKillGuard(PathBuf);
impl Drop for PidKillGuard {
    fn drop(&mut self) {
        if let Ok(s) = fs::read_to_string(&self.0) {
            if let Ok(pid) = s.trim().parse::<i32>() {
                unsafe extern "C" {
                    fn kill(pid: i32, sig: i32) -> i32;
                }
                if pid > 0 {
                    unsafe {
                        kill(pid, 9);
                    }
                }
            }
        }
    }
}

struct JsonValidator<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl<'a> JsonValidator<'a> {
    fn validate(input: &'a str) -> Result<(), String> {
        let mut v = Self {
            bytes: input.as_bytes(),
            pos: 0,
        };
        v.skip_ws();
        v.parse_value()?;
        v.skip_ws();
        if v.pos != v.bytes.len() {
            return Err(format!("trailing bytes at {}", v.pos));
        }
        Ok(())
    }

    fn skip_ws(&mut self) {
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\r' | b'\n')
        {
            self.pos += 1;
        }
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
                let esc = *self.bytes.get(self.pos).ok_or("unterminated escape")?;
                self.pos += 1;
                if esc == b'u' {
                    if self.pos + 4 > self.bytes.len() {
                        return Err("short \\u escape".to_string());
                    }
                    if !self.bytes[self.pos..self.pos + 4]
                        .iter()
                        .all(|h| h.is_ascii_hexdigit())
                    {
                        return Err("invalid \\u hex".to_string());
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
                Some(b',') => self.pos += 1,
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
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(());
                }
                other => return Err(format!("expected ',' or '}}' at {} got {other:?}", self.pos)),
            }
        }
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

fn encode_binds(syms: &[(u8, &str)]) -> Vec<u8> {
    let mut binds = Vec::new();
    for (idx, (ord, sym)) in syms.iter().enumerate() {
        binds.push(BIND_OPCODE_SET_DYLIB_ORDINAL_IMM | (*ord & 0x0f));
        binds.push(BIND_OPCODE_SET_TYPE_IMM | BIND_TYPE_POINTER);
        binds.push(BIND_OPCODE_SET_SEGMENT_AND_OFFSET_ULEB | 2);
        encode_uleb128((idx * 8) as u64, &mut binds);
        binds.push(BIND_OPCODE_SET_SYMBOL_TRAILING_FLAGS_IMM);
        binds.extend_from_slice(sym.as_bytes());
        binds.push(0);
        binds.push(BIND_OPCODE_DO_BIND);
    }
    binds.push(BIND_OPCODE_DONE);
    binds
}

fn build_macho_exe(
    text_code: &[u8],
    data_bytes: &[u8],
    dylibs: &[&str],
    bind_syms: &[(u8, &str)],
) -> Vec<u8> {
    const TEXT_VM: u64 = 0x1_0000_0000;
    const CODE_FILE_OFF: u64 = 0x1000;
    const DATA_VM: u64 = 0x1_0000_2000;
    const DATA_FILE_OFF: u64 = 0x2000;
    const LINKEDIT_VM: u64 = 0x1_0000_3000;
    const LINKEDIT_FILE_OFF: u64 = 0x3000;

    let bind_opcodes = if bind_syms.is_empty() {
        Vec::new()
    } else {
        encode_binds(bind_syms)
    };

    let mut cmds: Vec<u8> = Vec::new();
    let mut ncmds = 0u32;

    cmds.extend_from_slice(&encode_segment("__PAGEZERO", 0, 0x1_0000_0000, 0, 0, 0, 0));
    ncmds += 1;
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
    let le_size = bind_opcodes.len().max(0x1000) as u64;
    cmds.extend_from_slice(&encode_segment(
        "__LINKEDIT",
        LINKEDIT_VM,
        (le_size + 0xfff) & !0xfff,
        LINKEDIT_FILE_OFF,
        bind_opcodes.len() as u64,
        VM_PROT_READ,
        VM_PROT_READ,
    ));
    ncmds += 1;

    for d in dylibs {
        cmds.extend_from_slice(&encode_load_dylib(d));
        ncmds += 1;
    }
    if !bind_opcodes.is_empty() {
        let mut di = Vec::with_capacity(48);
        di.extend_from_slice(&LC_DYLD_INFO_ONLY.to_le_bytes());
        di.extend_from_slice(&48u32.to_le_bytes());
        di.extend_from_slice(&0u32.to_le_bytes());
        di.extend_from_slice(&0u32.to_le_bytes());
        di.extend_from_slice(&(LINKEDIT_FILE_OFF as u32).to_le_bytes());
        di.extend_from_slice(&(bind_opcodes.len() as u32).to_le_bytes());
        di.extend_from_slice(&[0u8; 24]);
        cmds.extend_from_slice(&di);
        ncmds += 1;
    }

    let mut lc = Vec::with_capacity(24);
    lc.extend_from_slice(&LC_MAIN.to_le_bytes());
    lc.extend_from_slice(&24u32.to_le_bytes());
    lc.extend_from_slice(&CODE_FILE_OFF.to_le_bytes());
    lc.extend_from_slice(&0u64.to_le_bytes());
    cmds.extend_from_slice(&lc);
    ncmds += 1;

    let total_size = LINKEDIT_FILE_OFF as usize + bind_opcodes.len().max(0x1000);
    let mut out = vec![0u8; total_size];
    out[0..4].copy_from_slice(&MH_MAGIC_64.to_le_bytes());
    out[4..8].copy_from_slice(&CPU_TYPE_X86_64.to_le_bytes());
    out[8..12].copy_from_slice(&3u32.to_le_bytes());
    out[12..16].copy_from_slice(&MH_EXECUTE.to_le_bytes());
    out[16..20].copy_from_slice(&ncmds.to_le_bytes());
    out[20..24].copy_from_slice(&(cmds.len() as u32).to_le_bytes());
    out[24..28].copy_from_slice(&(MH_NOUNDEFS | MH_DYLDLINK | MH_TWOLEVEL | MH_PIE).to_le_bytes());
    out[32..32 + cmds.len()].copy_from_slice(&cmds);
    assert!(text_code.len() <= 0x1000);
    out[CODE_FILE_OFF as usize..CODE_FILE_OFF as usize + text_code.len()]
        .copy_from_slice(text_code);
    assert!(data_bytes.len() <= 0x1000);
    out[DATA_FILE_OFF as usize..DATA_FILE_OFF as usize + data_bytes.len()]
        .copy_from_slice(data_bytes);
    out[LINKEDIT_FILE_OFF as usize..LINKEDIT_FILE_OFF as usize + bind_opcodes.len()]
        .copy_from_slice(&bind_opcodes);
    out
}

fn assemble_x86_64(asm_src: &str) -> Vec<u8> {
    let dir = temp_dir("asm");
    let _g = TempGuard(dir.clone());
    let s_path = dir.join("code.s");
    let o_path = dir.join("code.o");
    let bin_path = dir.join("code.bin");
    fs::write(&s_path, format!(".intel_syntax noprefix\n.text\n{asm_src}\n")).unwrap();
    let st = Command::new("as")
        .args(["--64", "-o"])
        .arg(&o_path)
        .arg(&s_path)
        .status()
        .expect("as");
    assert!(st.success());
    let st = Command::new("objcopy")
        .args(["-O", "binary", "-j", ".text"])
        .arg(&o_path)
        .arg(&bin_path)
        .status()
        .expect("objcopy");
    assert!(st.success());
    fs::read(&bin_path).unwrap()
}

// ============================================================================
// Passing edge-case regression tests
// ============================================================================

#[test]
fn sigfpe_and_protected_host_signals_cannot_be_overwritten_by_guest() {
    let dir = temp_dir("sigfpe_prot");
    let _g = TempGuard(dir.clone());
    let crash_dir = dir.join("crashes");
    fs::create_dir_all(&crash_dir).unwrap();

    // 1. SIGFPE via divide by zero
    let fpe_code = assemble_x86_64(
        "_main:\n xor eax, eax\n xor edx, edx\n xor ecx, ecx\n div ecx\n ret\n",
    );
    let fpe_bin = dir.join("fpe_bin");
    fs::write(&fpe_bin, build_macho_exe(&fpe_code, &[], &[], &[])).unwrap();
    let out = Command::new(macrun_bin())
        .args(["analyze", "--monitor"])
        .arg(&fpe_bin)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("Verdict:          CRASHED"), "{s}");
    assert!(s.contains("SIGFPE (8)"), "{s}");

    // 2. Guest attempts signal(6, SIG_IGN), signal(11, SIG_IGN), sigaction(11, SIG_IGN) before abort/segv
    let mut data = vec![0u8; 64];
    data[32..40].copy_from_slice(&1u64.to_le_bytes()); // sa_handler = SIG_IGN (1)
    let prot_abort = assemble_x86_64(
        r#"
    _main:
        push rbp
        mov rbp, rsp
        mov edi, 6
        mov esi, 1
        lea r10, [rip + 0x1000 - (. + 7 - _main)]
        call [r10]
        mov edi, 11
        mov esi, 1
        lea r10, [rip + 0x1000 - (. + 7 - _main)]
        call [r10]
        mov edi, 11
        lea rsi, [rip + 0x1000 + 32 - (. + 7 - _main)]
        xor edx, edx
        lea r10, [rip + 0x1008 - (. + 7 - _main)]
        call [r10]
        lea r10, [rip + 0x1010 - (. + 7 - _main)]
        call [r10]
        xor eax, eax
        leave
        ret
    "#,
    );
    let prot_abort_bin = dir.join("prot_abort");
    fs::write(
        &prot_abort_bin,
        build_macho_exe(
            &prot_abort,
            &data,
            &["/usr/lib/libSystem.B.dylib"],
            &[(1, "_signal"), (1, "_sigaction"), (1, "_abort")],
        ),
    )
    .unwrap();
    let out_abort = Command::new(macrun_bin())
        .args(["analyze", "--monitor"])
        .arg(&prot_abort_bin)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .unwrap();
    assert!(!out_abort.status.success());
    let sa = String::from_utf8_lossy(&out_abort.stdout);
    assert!(sa.contains("Verdict:          ABORTED"), "{sa}");
    assert!(sa.contains("SIGABRT (6)"), "{sa}");

    let prot_segv = assemble_x86_64(
        r#"
    _main:
        push rbp
        mov rbp, rsp
        mov edi, 11
        mov esi, 1
        lea r10, [rip + 0x1000 - (. + 7 - _main)]
        call [r10]
        mov edi, 11
        lea rsi, [rip + 0x1000 + 32 - (. + 7 - _main)]
        xor edx, edx
        lea r10, [rip + 0x1008 - (. + 7 - _main)]
        call [r10]
        xor eax, eax
        mov eax, [rax]
        leave
        ret
    "#,
    );
    let prot_segv_bin = dir.join("prot_segv");
    fs::write(
        &prot_segv_bin,
        build_macho_exe(
            &prot_segv,
            &data,
            &["/usr/lib/libSystem.B.dylib"],
            &[(1, "_signal"), (1, "_sigaction")],
        ),
    )
    .unwrap();
    let out_segv = Command::new(macrun_bin())
        .args(["analyze", "--monitor"])
        .arg(&prot_segv_bin)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .unwrap();
    assert!(!out_segv.status.success());
    let ss = String::from_utf8_lossy(&out_segv.stdout);
    assert!(ss.contains("Verdict:          CRASHED"), "{ss}");
    assert!(ss.contains("SIGSEGV (11)"), "{ss}");
}

#[test]
fn unresolved_symbol_naked_shim_preserves_multi_frame_backtrace() {
    let dir = temp_dir("unres_frames");
    let _g = TempGuard(dir.clone());
    let crash_dir = dir.join("crashes");
    fs::create_dir_all(&crash_dir).unwrap();

    let code = assemble_x86_64(
        r#"
    _main:
        push rbp
        mov rbp, rsp
        call _level1
        xor eax, eax
        leave
        ret
    _level1:
        push rbp
        mov rbp, rsp
        call _level2
        leave
        ret
    _level2:
        push rbp
        mov rbp, rsp
        lea r10, [rip + 0x1000 - (. + 7 - _main)]
        call [r10]
        leave
        ret
    "#,
    );
    let bin = dir.join("unres_frames");
    fs::write(
        &bin,
        build_macho_exe(
            &code,
            &[0u8; 16],
            &["/System/Library/Frameworks/AppKit.framework/AppKit"],
            &[(1, "_FakeUnresolvedSym_CriticProbe")],
        ),
    )
    .unwrap();
    let out = Command::new(macrun_bin())
        .args(["analyze", "--monitor"])
        .arg(&bin)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("Verdict:          UNIMPLEMENTED_SYMBOL"), "{s}");
    let bt_guest_frames: Vec<&str> = s
        .lines()
        .filter(|l| l.contains("unres_frames (base="))
        .collect();
    assert!(
        bt_guest_frames.len() >= 3,
        "expected >= 3 Mach-O frames (_level2, _level1, _main), got:\n{s}"
    );
}

#[test]
fn concurrent_multithread_faults_produce_single_intact_crash_report() {
    let dir = temp_dir("mt_faults");
    let _g = TempGuard(dir.clone());

    let code = assemble_x86_64(
        r#"
    _main:
        push rbp
        mov rbp, rsp
        sub rsp, 16
        lea rdi, [rip + 0x1010 - (. + 7 - _main)]
        xor esi, esi
        lea rdx, [rip + _fault]
        xor ecx, ecx
        lea r10, [rip + 0x1000 - (. + 7 - _main)]
        call [r10]
        lea rdi, [rip + 0x1018 - (. + 7 - _main)]
        xor esi, esi
        lea rdx, [rip + _fault]
        xor ecx, ecx
        lea r10, [rip + 0x1000 - (. + 7 - _main)]
        call [r10]
        lea rdi, [rip + 0x1020 - (. + 7 - _main)]
        xor esi, esi
        lea rdx, [rip + _fault]
        xor ecx, ecx
        lea r10, [rip + 0x1000 - (. + 7 - _main)]
        call [r10]
        mov rdi, [rip + 0x1010 - (. + 7 - _main)]
        xor esi, esi
        lea r10, [rip + 0x1008 - (. + 7 - _main)]
        call [r10]
        xor eax, eax
        leave
        ret
    _fault:
        xor eax, eax
        mov eax, [rax]
        ret
    "#,
    );
    let bin = dir.join("mt_fault");
    fs::write(
        &bin,
        build_macho_exe(
            &code,
            &[0u8; 64],
            &["/usr/lib/libSystem.B.dylib"],
            &[(1, "_pthread_create"), (1, "_pthread_join")],
        ),
    )
    .unwrap();

    for i in 0..3 {
        let crash_dir = dir.join(format!("crashes_{i}"));
        fs::create_dir_all(&crash_dir).unwrap();
        let out = Command::new(macrun_bin())
            .args(["analyze", "--monitor", "--timeout", "5"])
            .arg(&bin)
            .env("MACRUN_CRASH_DIR", &crash_dir)
            .output()
            .unwrap();
        assert!(!out.status.success());
        let s = String::from_utf8_lossy(&out.stdout);
        assert!(s.contains("Verdict:          CRASHED"), "run {i}: {s}");
        assert!(s.contains("Crash Records (1):"), "run {i}: {s}");
        assert!(s.contains("--- END MACRUN CRASH REPORT ---"), "run {i}: {s}");
    }
}

#[test]
fn monitor_captures_child_crash_when_parent_exits_zero() {
    let dir = temp_dir("child_crash");
    let _g = TempGuard(dir.clone());
    let crash_dir = dir.join("crashes");
    fs::create_dir_all(&crash_dir).unwrap();

    let child_code = assemble_x86_64("_main:\n xor eax, eax\n mov eax, [rax]\n ret\n");
    let child_bin = dir.join("child_crash");
    fs::write(&child_bin, build_macho_exe(&child_code, &[], &[], &[])).unwrap();

    let mut data = vec![0u8; 256];
    let cp_bytes = child_bin.to_string_lossy().into_owned();
    assert!(cp_bytes.len() < 200);
    data[0x20..0x20 + cp_bytes.len()].copy_from_slice(cp_bytes.as_bytes());

    let parent_code = assemble_x86_64(
        r#"
    _main:
        push rbp
        mov rbp, rsp
        sub rsp, 64
        lea rax, [rip + 0x1020 - (. + 7 - _main)]
        mov [rsp], rax
        mov qword ptr [rsp + 8], 0
        mov qword ptr [rsp + 16], 0
        lea rdi, [rip + 0x1010 - (. + 7 - _main)]
        lea rsi, [rip + 0x1020 - (. + 7 - _main)]
        xor edx, edx
        xor ecx, ecx
        mov r8, rsp
        lea r9, [rsp + 16]
        lea r10, [rip + 0x1000 - (. + 7 - _main)]
        call [r10]
        movsxd rdi, dword ptr [rip + 0x1010 - (. + 7 - _main)]
        lea rsi, [rip + 0x1018 - (. + 7 - _main)]
        xor edx, edx
        lea r10, [rip + 0x1008 - (. + 7 - _main)]
        call [r10]
        xor eax, eax
        leave
        ret
    "#,
    );
    let parent_bin = dir.join("parent_wait_ok");
    fs::write(
        &parent_bin,
        build_macho_exe(
            &parent_code,
            &data,
            &["/usr/lib/libSystem.B.dylib"],
            &[(1, "_posix_spawn"), (1, "_waitpid")],
        ),
    )
    .unwrap();

    let out = Command::new(macrun_bin())
        .args(["analyze", "--monitor"])
        .arg(&parent_bin)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("Verdict:          CRASHED"), "{s}");
    assert!(s.contains("Crash Records (1):"), "{s}");
    assert!(s.contains("child_crash"), "{s}");
}

#[test]
fn json_outputs_are_valid_with_special_chars_in_paths_and_stderr() {
    let dir = temp_dir("json_special");
    let _g = TempGuard(dir.clone());
    let sub = dir.join("sp \"q\" \\bs\\ é");
    let crash_dir = sub.join("crashes \"dir\"");
    fs::create_dir_all(&crash_dir).unwrap();
    let app_bin = sub.join("app \"special\" \\name");

    let msg = b"err \"quoted\" \\path\\ \t\r\n\x1b[31mred\x1b[0m \x01\x02 {\"k\":\"v\"}\n";
    let mut data = vec![0u8; 256];
    data[0x10..0x10 + msg.len()].copy_from_slice(msg);
    let code = assemble_x86_64(&format!(
        r#"
    _main:
        push rbp
        mov rbp, rsp
        mov edi, 2
        lea rsi, [rip + 0x1010 - (. + 7 - _main)]
        mov edx, {}
        lea r10, [rip + 0x1000 - (. + 7 - _main)]
        call [r10]
        xor eax, eax
        mov eax, [rax]
        leave
        ret
    "#,
        msg.len()
    ));
    fs::write(
        &app_bin,
        build_macho_exe(&code, &data, &["/usr/lib/libSystem.B.dylib"], &[(1, "_write")]),
    )
    .unwrap();

    for args in [
        vec!["analyze", "--monitor", "--json"],
        vec!["analyze", "--json"],
    ] {
        let out = Command::new(macrun_bin())
            .args(&args)
            .arg(&app_bin)
            .env("MACRUN_CRASH_DIR", &crash_dir)
            .output()
            .unwrap();
        let js = String::from_utf8_lossy(&out.stdout);
        JsonValidator::validate(&js).unwrap_or_else(|e| panic!("{args:?} invalid JSON: {e}\n{js}"));
    }

    for args in [vec!["doctor", "--json"], vec!["doctor", "--latest", "--json"]] {
        let out = Command::new(macrun_bin())
            .args(&args)
            .env("MACRUN_CRASH_DIR", &crash_dir)
            .output()
            .unwrap();
        assert!(out.status.success());
        let js = String::from_utf8_lossy(&out.stdout);
        JsonValidator::validate(&js).unwrap_or_else(|e| panic!("{args:?} invalid JSON: {e}\n{js}"));
    }
}

#[test]
fn posix_spawnp_forwards_crash_and_monitor_env_with_custom_envp() {
    let dir = temp_dir("spawnp_env");
    let _g = TempGuard(dir.clone());
    let crash_dir = dir.join("crashes");
    let bin_dir = dir.join("path_bin");
    fs::create_dir_all(&crash_dir).unwrap();
    fs::create_dir_all(&bin_dir).unwrap();

    let out_file = dir.join("captured_env.txt");
    let helper = bin_dir.join("critic_spawnp_helper");
    fs::write(&helper, format!("#!/bin/sh\nenv > '{}'\n", out_file.display())).unwrap();
    let mut perms = fs::metadata(&helper).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&helper, perms).unwrap();

    let mut data = vec![0u8; 256];
    let hname = b"critic_spawnp_helper\0";
    let cenv = b"CUSTOM_ONLY=yes\0";
    data[0x20..0x20 + hname.len()].copy_from_slice(hname);
    data[0x40..0x40 + cenv.len()].copy_from_slice(cenv);

    let code = assemble_x86_64(
        r#"
    _main:
        push rbp
        mov rbp, rsp
        sub rsp, 64
        lea rax, [rip + 0x1020 - (. + 7 - _main)]
        mov [rsp], rax
        mov qword ptr [rsp + 8], 0
        lea rax, [rip + 0x1040 - (. + 7 - _main)]
        mov [rsp + 16], rax
        mov qword ptr [rsp + 24], 0
        lea rdi, [rip + 0x1010 - (. + 7 - _main)]
        lea rsi, [rip + 0x1020 - (. + 7 - _main)]
        xor edx, edx
        xor ecx, ecx
        mov r8, rsp
        lea r9, [rsp + 16]
        lea r10, [rip + 0x1000 - (. + 7 - _main)]
        call [r10]
        movsxd rdi, dword ptr [rip + 0x1010 - (. + 7 - _main)]
        lea rsi, [rip + 0x1014 - (. + 7 - _main)]
        xor edx, edx
        lea r10, [rip + 0x1008 - (. + 7 - _main)]
        call [r10]
        xor eax, eax
        leave
        ret
    "#,
    );
    let bin = dir.join("spawnp_bin");
    fs::write(
        &bin,
        build_macho_exe(
            &code,
            &data,
            &["/usr/lib/libSystem.B.dylib"],
            &[(1, "_posix_spawnp"), (1, "_waitpid")],
        ),
    )
    .unwrap();

    let new_path = format!(
        "{}:{}",
        bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let st = Command::new(macrun_bin())
        .args(["run"])
        .arg(&bin)
        .env("PATH", new_path)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .env("MACRUN_CRASH_STDOUT", "1")
        .env("MACRUN_MONITOR", "1")
        .env("PARENT_ONLY_VAR", "nope")
        .status()
        .unwrap();
    assert!(st.success());
    let cap = fs::read_to_string(&out_file).unwrap();
    assert!(cap.contains("CUSTOM_ONLY=yes"), "{cap}");
    assert!(
        cap.contains(&format!("MACRUN_CRASH_DIR={}", crash_dir.display())),
        "{cap}"
    );
    assert!(cap.contains("MACRUN_CRASH_STDOUT=1"), "{cap}");
    assert!(cap.contains("MACRUN_MONITOR=1"), "{cap}");
    assert!(!cap.contains("PARENT_ONLY_VAR=nope"), "{cap}");
}

// ============================================================================
// Reproducible Bug Regression Probes (discovered in Gate 2 Critic Challenge)
// ============================================================================

#[test]
fn secondary_pthread_stack_overflow_captures_crash_report() {
    let dir = temp_dir("pthread_so");
    let _g = TempGuard(dir.clone());
    let crash_dir = dir.join("crashes");
    fs::create_dir_all(&crash_dir).unwrap();

    let code = assemble_x86_64(
        r#"
    _main:
        push rbp
        mov rbp, rsp
        sub rsp, 16
        lea rdi, [rip + 0x1010 - (. + 7 - _main)]
        xor esi, esi
        lea rdx, [rip + _worker]
        xor ecx, ecx
        lea r10, [rip + 0x1000 - (. + 7 - _main)]
        call [r10]
        mov rdi, [rip + 0x1010 - (. + 7 - _main)]
        xor esi, esi
        lea r10, [rip + 0x1008 - (. + 7 - _main)]
        call [r10]
        xor eax, eax
        leave
        ret
    _worker:
        push rbp
        mov rbp, rsp
        sub rsp, 64
        mov qword ptr [rsp], 1
        call _worker
        leave
        ret
    "#,
    );
    let bin = dir.join("thr_so");
    fs::write(
        &bin,
        build_macho_exe(
            &code,
            &[0u8; 32],
            &["/usr/lib/libSystem.B.dylib"],
            &[(1, "_pthread_create"), (1, "_pthread_join")],
        ),
    )
    .unwrap();

    let out = Command::new(macrun_bin())
        .args(["analyze", "--monitor", "--timeout", "5"])
        .arg(&bin)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(
        s.contains("Crash Records (1):"),
        "secondary pthread stack overflow must emit a crash report (needs per-thread sigaltstack):\n{s}"
    );
    assert!(s.contains("SIGSEGV (11)"), "{s}");
}

#[test]
fn crash_report_completes_when_rbp_points_to_prot_none_page() {
    let dir = temp_dir("rbp_prot_none");
    let _g = TempGuard(dir.clone());
    let crash_dir = dir.join("crashes");
    fs::create_dir_all(&crash_dir).unwrap();

    let code = assemble_x86_64(
        r#"
    _main:
        xor edi, edi
        mov esi, 4096
        xor edx, edx
        mov ecx, 0x1002
        mov r8d, -1
        xor r9d, r9d
        lea r10, [rip + 0x1000 - (. + 7 - _main)]
        call [r10]
        mov rbp, rax
        xor eax, eax
        mov eax, [rax]
        ret
    "#,
    );
    let bin = dir.join("rbp_prot_none");
    fs::write(
        &bin,
        build_macho_exe(&code, &[0u8; 16], &["/usr/lib/libSystem.B.dylib"], &[(1, "_mmap")]),
    )
    .unwrap();

    let out = Command::new(macrun_bin())
        .args(["analyze", "--monitor"])
        .arg(&bin)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(
        s.contains("RecentDiagnostics:"),
        "crash report truncated before RecentDiagnostics when rbp points to PROT_NONE:\n{s}"
    );
    let stderr_tail = s.split("Stderr Tail:").nth(1).unwrap_or("");
    assert!(
        stderr_tail.contains("--- END MACRUN CRASH REPORT ---"),
        "in-process crash file/stderr truncated before END marker:\n{s}"
    );
}

#[test]
fn monitor_timeout_does_not_hang_or_orphan_setpgroup_child() {
    let dir = temp_dir("setpgroup_timeout");
    let _g = TempGuard(dir.clone());
    let crash_dir = dir.join("crashes");
    fs::create_dir_all(&crash_dir).unwrap();

    let pid_file = dir.join("escaped_child.pid");
    let _pid_guard = PidKillGuard(pid_file.clone());
    let helper = dir.join("setpgroup_child.sh");
    fs::write(
        &helper,
        format!("#!/bin/sh\necho $$ > '{}'\nsleep 4\n", pid_file.display()),
    )
    .unwrap();
    let mut perms = fs::metadata(&helper).unwrap().permissions();
    perms.set_mode(0o755);
    fs::set_permissions(&helper, perms).unwrap();

    let mut data = vec![0u8; 256];
    let hstr = helper.to_string_lossy().into_owned();
    assert!(hstr.len() < 180);
    data[0x30..0x30 + hstr.len()].copy_from_slice(hstr.as_bytes());

    let code = assemble_x86_64(
        r#"
    _main:
        push rbp
        mov rbp, rsp
        sub rsp, 64
        lea rdi, [rip + 0x1028 - (. + 7 - _main)]
        lea r10, [rip + 0x1008 - (. + 7 - _main)]
        call [r10]
        lea rdi, [rip + 0x1028 - (. + 7 - _main)]
        mov esi, 2
        lea r10, [rip + 0x1010 - (. + 7 - _main)]
        call [r10]
        lea rdi, [rip + 0x1028 - (. + 7 - _main)]
        xor esi, esi
        lea r10, [rip + 0x1018 - (. + 7 - _main)]
        call [r10]
        lea rax, [rip + 0x1030 - (. + 7 - _main)]
        mov [rsp], rax
        mov qword ptr [rsp + 8], 0
        mov qword ptr [rsp + 16], 0
        lea rdi, [rip + 0x1020 - (. + 7 - _main)]
        lea rsi, [rip + 0x1030 - (. + 7 - _main)]
        xor edx, edx
        lea rcx, [rip + 0x1028 - (. + 7 - _main)]
        mov r8, rsp
        lea r9, [rsp + 16]
        lea r10, [rip + 0x1000 - (. + 7 - _main)]
        call [r10]
    _spin:
        jmp _spin
    "#,
    );
    let bin = dir.join("spawn_setpgroup");
    fs::write(
        &bin,
        build_macho_exe(
            &code,
            &data,
            &["/usr/lib/libSystem.B.dylib"],
            &[
                (1, "_posix_spawn"),
                (1, "_posix_spawnattr_init"),
                (1, "_posix_spawnattr_setflags"),
                (1, "_posix_spawnattr_setpgroup"),
            ],
        ),
    )
    .unwrap();

    let mut child = Command::new(macrun_bin())
        .args(["analyze", "--monitor", "--timeout", "1"])
        .arg(&bin)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();

    let start = Instant::now();
    let mut finished = None;
    while start.elapsed() < Duration::from_millis(2500) {
        if let Some(st) = child.try_wait().unwrap() {
            finished = Some(st);
            break;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    if finished.is_none() {
        let _ = child.kill();
        let _ = child.wait();
        panic!("macrun analyze --monitor --timeout 1 hung >2.5s when child used POSIX_SPAWN_SETPGROUP");
    }

    // Also verify the escaped child process is no longer alive
    if let Ok(pid_str) = fs::read_to_string(&pid_file) {
        if let Ok(pid) = pid_str.trim().parse::<i32>() {
            let proc_dir = Path::new("/proc").join(pid.to_string());
            assert!(
                !proc_dir.exists(),
                "child PID {pid} was orphaned after monitor timeout"
            );
        }
    }
}

#[test]
fn doctor_latest_handles_non_utf8_bytes_in_crash_file() {
    let dir = temp_dir("non_utf8_crash");
    let _g = TempGuard(dir.clone());
    let crash_dir = dir.join("crashes");
    fs::create_dir_all(&crash_dir).unwrap();

    let mut raw = Vec::new();
    raw.extend_from_slice(b"--- BEGIN MACRUN CRASH REPORT ---\nKind: SIGNAL\nPID: 8888\n");
    raw.extend_from_slice(b"Executable: /tmp/\xff\xfe/app\nReason: bad bytes \xff\n");
    raw.extend_from_slice(b"--- END MACRUN CRASH REPORT ---\n");
    fs::write(crash_dir.join("crash_8888.txt"), &raw).unwrap();

    let out = Command::new(macrun_bin())
        .args(["doctor", "--latest", "--json"])
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .unwrap();
    assert!(out.status.success());
    let js = String::from_utf8_lossy(&out.stdout);
    JsonValidator::validate(&js).unwrap();
    assert!(
        js.contains("\"found\": true"),
        "doctor --latest silently dropped crash file containing non-UTF8 bytes:\n{js}"
    );
}

#[test]
fn gcd_worker_thread_crash_captures_crash_report() {
    let dir = temp_dir("gcd_worker_crash");
    let _g = TempGuard(dir.clone());
    let crash_dir = dir.join("crashes");
    fs::create_dir_all(&crash_dir).unwrap();

    let code = assemble_x86_64(
        r#"
    _main:
        push rbp
        mov rbp, rsp
        xor edi, edi
        xor esi, esi
        lea r10, [rip + 0x1000 - (. + 7 - _main)]
        call [r10]
        mov rdi, rax
        xor esi, esi
        lea rdx, [rip + _worker]
        lea r10, [rip + 0x1008 - (. + 7 - _main)]
        call [r10]
        mov edi, 2
        lea r10, [rip + 0x1010 - (. + 7 - _main)]
        call [r10]
        xor eax, eax
        leave
        ret
    _worker:
        xor eax, eax
        mov eax, [rax]
        ret
    "#,
    );
    let bin = dir.join("gcd_worker_crash");
    fs::write(
        &bin,
        build_macho_exe(
            &code,
            &[0u8; 32],
            &["/usr/lib/libSystem.B.dylib"],
            &[
                (1, "_dispatch_get_global_queue"),
                (1, "_dispatch_async_f"),
                (1, "_sleep"),
            ],
        ),
    )
    .unwrap();

    let out = Command::new(macrun_bin())
        .args(["analyze", "--monitor", "--timeout", "4"])
        .arg(&bin)
        .env("MACRUN_CRASH_DIR", &crash_dir)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let s = String::from_utf8_lossy(&out.stdout);
    assert!(s.contains("Verdict:          CRASHED"), "{s}");
    assert!(
        s.contains("Crash Records (1):"),
        "dispatch_async_f fault on macrun-gcd-worker must emit a crash report:\n{s}"
    );
    assert!(s.contains("SIGSEGV (11)"), "{s}");
    let stderr_tail = s.split("Stderr Tail:").nth(1).unwrap_or("");
    assert!(
        stderr_tail.contains("--- END MACRUN CRASH REPORT ---"),
        "in-process GCD worker crash report truncated or missing:\n{s}"
    );
}
