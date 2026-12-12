//! End-to-end integration tests that synthesize genuine 64-bit Mach-O binaries
//! (raw Darwin syscalls, LC_DYLD_INFO_ONLY binds/rebases, macOS 12+ LC_DYLD_CHAINED_FIXUPS,
//! Universal/Fat binaries, and `.app` bundles) and execute them through `macrun`.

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
        "macrun_test_{}_{}_{}",
        name,
        std::process::id(),
        id
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

// ============================================================================
// Minimal Mach-O 64-bit Builder (emits spec-compliant x86_64 Mach-O binaries)
// ============================================================================

struct MachOBuilder {
    filetype: u32,
    text_code: Vec<u8>,
    data_bytes: Vec<u8>,
    linkedit_bytes: Vec<u8>,
    dylibs: Vec<String>,
    entry_is_unixthread: bool,
    entry_code_off: u64,
    rebase_opcodes: Vec<u8>,
    bind_opcodes: Vec<u8>,
    chained_fixups: Option<Vec<u8>>,
    exports_trie: Option<Vec<u8>>,
}

impl MachOBuilder {
    fn new() -> Self {
        Self {
            filetype: MH_EXECUTE,
            text_code: Vec::new(),
            data_bytes: Vec::new(),
            linkedit_bytes: Vec::new(),
            dylibs: Vec::new(),
            entry_is_unixthread: false,
            entry_code_off: 0,
            rebase_opcodes: Vec::new(),
            bind_opcodes: Vec::new(),
            chained_fixups: None,
            exports_trie: None,
        }
    }

    /// Layout:
    /// - Segment 0: __PAGEZERO  vm=0x0..0x1_0000_0000
    /// - Segment 1: __TEXT      vm=0x1_0000_0000, file=0x0, size=0x2000 (headers at 0x0, code at 0x1000)
    /// - Segment 2: __DATA      vm=0x1_0000_2000, file=0x2000, size=0x1000
    /// - Segment 3: __LINKEDIT  vm=0x1_0000_3000, file=0x3000, size=0x1000
    fn build(&mut self) -> Vec<u8> {
        const TEXT_VM: u64 = 0x1_0000_0000;
        const CODE_FILE_OFF: u64 = 0x1000;
        const DATA_VM: u64 = 0x1_0000_2000;
        const DATA_FILE_OFF: u64 = 0x2000;
        const LINKEDIT_VM: u64 = 0x1_0000_3000;
        const LINKEDIT_FILE_OFF: u64 = 0x3000;

        let mut linkedit = Vec::new();
        let rebase_off = if !self.rebase_opcodes.is_empty() {
            let off = LINKEDIT_FILE_OFF as u32 + linkedit.len() as u32;
            linkedit.extend_from_slice(&self.rebase_opcodes);
            off
        } else {
            0
        };
        let bind_off = if !self.bind_opcodes.is_empty() {
            let off = LINKEDIT_FILE_OFF as u32 + linkedit.len() as u32;
            linkedit.extend_from_slice(&self.bind_opcodes);
            off
        } else {
            0
        };
        let chained_off = if let Some(ref cf) = self.chained_fixups {
            while linkedit.len() % 8 != 0 {
                linkedit.push(0);
            }
            let off = LINKEDIT_FILE_OFF as u32 + linkedit.len() as u32;
            linkedit.extend_from_slice(cf);
            off
        } else {
            0
        };
        let exports_off = if let Some(ref ex) = self.exports_trie {
            while linkedit.len() % 8 != 0 {
                linkedit.push(0);
            }
            let off = LINKEDIT_FILE_OFF as u32 + linkedit.len() as u32;
            linkedit.extend_from_slice(ex);
            off
        } else {
            0
        };
        self.linkedit_bytes = linkedit;

        let mut cmds: Vec<u8> = Vec::new();
        let mut ncmds = 0u32;

        // 0: __PAGEZERO
        cmds.extend_from_slice(&encode_segment("__PAGEZERO", 0, 0x1_0000_0000, 0, 0, 0, 0));
        ncmds += 1;

        // 1: __TEXT (r-x)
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

        // 2: __DATA (rw-)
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

        // 3: __LINKEDIT (r--)
        let le_size = self.linkedit_bytes.len().max(0x1000) as u64;
        cmds.extend_from_slice(&encode_segment(
            "__LINKEDIT",
            LINKEDIT_VM,
            (le_size + 0xfff) & !0xfff,
            LINKEDIT_FILE_OFF,
            self.linkedit_bytes.len() as u64,
            VM_PROT_READ,
            VM_PROT_READ,
        ));
        ncmds += 1;

        // Dylibs
        for d in &self.dylibs {
            cmds.extend_from_slice(&encode_load_dylib(d));
            ncmds += 1;
        }

        // LC_DYLD_INFO_ONLY
        if !self.rebase_opcodes.is_empty() || !self.bind_opcodes.is_empty() {
            let mut di = Vec::with_capacity(48);
            di.extend_from_slice(&LC_DYLD_INFO_ONLY.to_le_bytes());
            di.extend_from_slice(&48u32.to_le_bytes());
            di.extend_from_slice(&rebase_off.to_le_bytes());
            di.extend_from_slice(&(self.rebase_opcodes.len() as u32).to_le_bytes());
            di.extend_from_slice(&bind_off.to_le_bytes());
            di.extend_from_slice(&(self.bind_opcodes.len() as u32).to_le_bytes());
            di.extend_from_slice(&0u32.to_le_bytes()); // weak_off
            di.extend_from_slice(&0u32.to_le_bytes()); // weak_size
            di.extend_from_slice(&0u32.to_le_bytes()); // lazy_off
            di.extend_from_slice(&0u32.to_le_bytes()); // lazy_size
            di.extend_from_slice(&0u32.to_le_bytes()); // export_off
            di.extend_from_slice(&0u32.to_le_bytes()); // export_size
            cmds.extend_from_slice(&di);
            ncmds += 1;
        }

        // LC_DYLD_CHAINED_FIXUPS
        if let Some(ref cf) = self.chained_fixups {
            let mut lc = Vec::with_capacity(16);
            lc.extend_from_slice(&LC_DYLD_CHAINED_FIXUPS.to_le_bytes());
            lc.extend_from_slice(&16u32.to_le_bytes());
            lc.extend_from_slice(&chained_off.to_le_bytes());
            lc.extend_from_slice(&(cf.len() as u32).to_le_bytes());
            cmds.extend_from_slice(&lc);
            ncmds += 1;
        }

        // LC_DYLD_EXPORTS_TRIE
        if let Some(ref ex) = self.exports_trie {
            let mut lc = Vec::with_capacity(16);
            lc.extend_from_slice(&LC_DYLD_EXPORTS_TRIE.to_le_bytes());
            lc.extend_from_slice(&16u32.to_le_bytes());
            lc.extend_from_slice(&exports_off.to_le_bytes());
            lc.extend_from_slice(&(ex.len() as u32).to_le_bytes());
            cmds.extend_from_slice(&lc);
            ncmds += 1;
        }

        // Entry point (only for executables)
        if self.filetype == MH_EXECUTE {
            if self.entry_is_unixthread {
                let cmdsize = 16u32 + 42 * 4;
                let mut lc = vec![0u8; cmdsize as usize];
                lc[0..4].copy_from_slice(&LC_UNIXTHREAD.to_le_bytes());
                lc[4..8].copy_from_slice(&cmdsize.to_le_bytes());
                lc[8..12].copy_from_slice(&X86_THREAD_STATE64.to_le_bytes());
                lc[12..16].copy_from_slice(&42u32.to_le_bytes());
                let rip = TEXT_VM + CODE_FILE_OFF + self.entry_code_off;
                lc[16 + 16 * 8..16 + 17 * 8].copy_from_slice(&rip.to_le_bytes());
                cmds.extend_from_slice(&lc);
                ncmds += 1;
            } else {
                let mut lc = Vec::with_capacity(24);
                lc.extend_from_slice(&LC_MAIN.to_le_bytes());
                lc.extend_from_slice(&24u32.to_le_bytes());
                lc.extend_from_slice(&(CODE_FILE_OFF + self.entry_code_off).to_le_bytes());
                lc.extend_from_slice(&0u64.to_le_bytes());
                cmds.extend_from_slice(&lc);
                ncmds += 1;
            }
        }

        let total_size = LINKEDIT_FILE_OFF as usize + self.linkedit_bytes.len().max(0x1000);
        let mut out = vec![0u8; total_size];

        // Mach header
        out[0..4].copy_from_slice(&MH_MAGIC_64.to_le_bytes());
        out[4..8].copy_from_slice(&CPU_TYPE_X86_64.to_le_bytes());
        out[8..12].copy_from_slice(&3u32.to_le_bytes()); // CPU_SUBTYPE_X86_64_ALL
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

        out[LINKEDIT_FILE_OFF as usize..LINKEDIT_FILE_OFF as usize + self.linkedit_bytes.len()]
            .copy_from_slice(&self.linkedit_bytes);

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

/// Assemble x86_64 Intel-syntax assembly to raw machine code bytes using GNU `as` + `objcopy`.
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

// ============================================================================
// Test 1: Raw Darwin BSD & Mach syscalls via Linux Syscall User Dispatch (SUD)
// ============================================================================

#[test]
fn test_raw_darwin_syscalls_and_mach_traps() {
    // Code at __TEXT + 0x1000; __DATA at __TEXT + 0x2000 (delta = +0x1000 from code start).
    // __DATA[0..31]  = "Hello from raw Darwin syscall!\n"
    // __DATA[32..56] = "/nonexistent_macrun_file\0"
    let asm = r#"
        // 1. Darwin BSD SYS_WRITE (0x2000004): write(1, msg, 31)
        mov eax, 0x2000004
        mov edi, 1
        lea rsi, [rip + 0x1000 - (. + 7 - _start)]
        mov edx, 31
        syscall

        // 2. Darwin BSD SYS_GETPID (0x2000014): verify rax > 0 and CF == 0
        mov eax, 0x2000014
        syscall
        jc fail_cf
        test rax, rax
        jle fail_pid

        // 3. Darwin BSD SYS_OPEN (0x2000005) on nonexistent file: must set CF=1 and rax=2 (DARWIN_ENOENT)
        mov eax, 0x2000005
        lea rdi, [rip + 0x1020 - (. + 7 - _start)]
        xor esi, esi
        xor edx, edx
        syscall
        jnc fail_no_cf
        cmp rax, 2
        jne fail_errno

        // 4. Darwin Mach trap TRAP_TASK_SELF (0x100001c): must return 0x0103
        mov eax, 0x100001c
        syscall
        cmp rax, 0x103
        jne fail_mach

        // 5. Darwin BSD SYS_EXIT (0x2000001) with status 42
        mov eax, 0x2000001
        mov edi, 42
        syscall

    fail_cf:
        mov eax, 0x2000001
        mov edi, 11
        syscall
    fail_pid:
        mov eax, 0x2000001
        mov edi, 12
        syscall
    fail_no_cf:
        mov eax, 0x2000001
        mov edi, 13
        syscall
    fail_errno:
        mov eax, 0x2000001
        mov edi, 14
        syscall
    fail_mach:
        mov eax, 0x2000001
        mov edi, 15
        syscall
    "#;
    let asm_with_start = format!("_start:\n{asm}");
    let code = assemble_x86_64(&asm_with_start);

    let mut data = vec![0u8; 64];
    let msg = b"Hello from raw Darwin syscall!\n";
    data[0..msg.len()].copy_from_slice(msg);
    let missing = b"/nonexistent_macrun_file\0";
    data[32..32 + missing.len()].copy_from_slice(missing);

    let mut builder = MachOBuilder::new();
    builder.text_code = code;
    builder.data_bytes = data;
    builder.entry_is_unixthread = true;
    let macho_bytes = builder.build();

    let dir = temp_dir("raw_syscalls");
    let bin_path = dir.join("raw_darwin");
    fs::write(&bin_path, &macho_bytes).unwrap();

    let output = Command::new(macrun_bin())
        .args(["run", "--trace-syscalls"])
        .arg(&bin_path)
        .output()
        .expect("failed to execute macrun");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(42),
        "unexpected exit code; stdout={stdout:?} stderr={stderr:?}"
    );
    assert_eq!(stdout, "Hello from raw Darwin syscall!\n");
    assert!(stderr.contains("[macrun-sys] BSD#4 -> OK(31)"), "stderr={stderr}");
    assert!(stderr.contains("[macrun-sys] BSD#5 -> ERR(2)"), "stderr={stderr}");
    assert!(stderr.contains("[macrun-sys] MACH#28 -> RAW(259)"), "stderr={stderr}");

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// Test 2: Dynamically linked Mach-O (LC_MAIN + LC_DYLD_INFO_ONLY binds & rebases)
// ============================================================================

#[test]
fn test_dyld_info_binds_rebases_and_libsystem_thunks() {
    // __DATA layout (base = code_start + 0x1000):
    //   0x00: GOT[0] = _printf
    //   0x08: GOT[1] = _sysctlbyname
    //   0x10: GOT[2] = _mach_absolute_time
    //   0x18: GOT[3] = _malloc
    //   0x20: GOT[4] = _free
    //   0x28: REBASED ptr -> preferred vmaddr 0x1_0000_2040 (must be slid to runtime __DATA + 0x40!)
    //   0x40: "DarwinPrintf argc=%d arg1=%s ostype=%s tag=%s\n\0"
    //   0x80: "kern.ostype\0"
    //   0xa0: "REBASED_OK\0"
    //   0xc0: 32-byte buffer for sysctlbyname output
    //   0xe0: size_t len = 32
    let asm = r#"
    _main:
        .set got_printf,    _main + 0x1000
        .set got_sysctl,    _main + 0x1008
        .set got_mach_time, _main + 0x1010
        .set got_malloc,    _main + 0x1018
        .set got_free,      _main + 0x1020
        .set rebased_ptr,   _main + 0x1028
        .set fmt_str,       _main + 0x1040
        .set key_str,       _main + 0x1080
        .set out_buf,       _main + 0x10c0
        .set out_len,       _main + 0x10e0

        push rbp
        mov rbp, rsp
        sub rsp, 32
        mov [rbp-8], edi        # save argc
        mov [rbp-16], rsi       # save argv

        # Call _mach_absolute_time() via GOT[2]
        lea rax, [rip + got_mach_time]
        call qword ptr [rax]
        test rax, rax
        jz fail_ret

        # Call _malloc(64) via GOT[3], then _free(ptr) via GOT[4]
        mov edi, 64
        lea rax, [rip + got_malloc]
        call qword ptr [rax]
        test rax, rax
        jz fail_ret
        mov rdi, rax
        lea rax, [rip + got_free]
        call qword ptr [rax]

        # Call _sysctlbyname("kern.ostype", buf, &len, NULL, 0) via GOT[1]
        lea rdi, [rip + key_str]
        lea rsi, [rip + out_buf]
        lea rdx, [rip + out_len]
        xor ecx, ecx
        xor r8d, r8d
        lea rax, [rip + got_sysctl]
        call qword ptr [rax]
        test eax, eax
        jnz fail_ret

        # Call _printf(fmt, argc, argv[1], ostype_buf, *rebased_ptr)
        lea rdi, [rip + fmt_str]
        mov esi, [rbp-8]
        mov rax, [rbp-16]
        mov rdx, [rax+8]
        lea rcx, [rip + out_buf]
        lea r9, [rip + rebased_ptr]
        mov r8, [r9]            # dereference rebased pointer -> "REBASED_OK"
        xor eax, eax            # 0 vector regs for variadic printf
        lea r10, [rip + got_printf]
        call qword ptr [r10]

        xor eax, eax
        leave
        ret

    fail_ret:
        mov eax, 99
        leave
        ret
    "#;
    let code = assemble_x86_64(asm);

    let mut data = vec![0u8; 0x100];
    // Rebased pointer at __DATA + 0x28 initially holds preferred vmaddr of __DATA + 0xa0
    let preferred_tag_addr: u64 = 0x1_0000_20a0;
    data[0x28..0x30].copy_from_slice(&preferred_tag_addr.to_le_bytes());

    let fmt = b"DarwinPrintf argc=%d arg1=%s ostype=%s tag=%s\n\0";
    data[0x40..0x40 + fmt.len()].copy_from_slice(fmt);
    let key = b"kern.ostype\0";
    data[0x80..0x80 + key.len()].copy_from_slice(key);
    let tag = b"REBASED_OK\0";
    data[0xa0..0xa0 + tag.len()].copy_from_slice(tag);
    data[0xe0..0xe8].copy_from_slice(&32u64.to_le_bytes());

    // Build LC_DYLD_INFO_ONLY rebase opcodes: rebase segment 2 (__DATA) offset 0x28
    let mut rebases = Vec::new();
    rebases.push(REBASE_OPCODE_SET_TYPE_IMM | REBASE_TYPE_POINTER);
    rebases.push(REBASE_OPCODE_SET_SEGMENT_AND_OFFSET_ULEB | 2);
    encode_uleb128(0x28, &mut rebases);
    rebases.push(REBASE_OPCODE_DO_REBASE_IMM_TIMES | 1);
    rebases.push(REBASE_OPCODE_DONE);

    // Build LC_DYLD_INFO_ONLY bind opcodes for GOT[0..5] in segment 2 (__DATA)
    let mut binds = Vec::new();
    binds.push(BIND_OPCODE_SET_DYLIB_ORDINAL_IMM | 1);
    binds.push(BIND_OPCODE_SET_TYPE_IMM | BIND_TYPE_POINTER);
    binds.push(BIND_OPCODE_SET_SEGMENT_AND_OFFSET_ULEB | 2);
    encode_uleb128(0x00, &mut binds);
    for sym in [
        "_printf",
        "_sysctlbyname",
        "_mach_absolute_time",
        "_malloc",
        "_free",
    ] {
        binds.push(BIND_OPCODE_SET_SYMBOL_TRAILING_FLAGS_IMM);
        binds.extend_from_slice(sym.as_bytes());
        binds.push(0);
        binds.push(BIND_OPCODE_DO_BIND);
    }
    binds.push(BIND_OPCODE_DONE);

    let mut builder = MachOBuilder::new();
    builder.text_code = code;
    builder.data_bytes = data;
    builder.dylibs.push("/usr/lib/libSystem.B.dylib".to_string());
    builder.rebase_opcodes = rebases;
    builder.bind_opcodes = binds;
    let macho_bytes = builder.build();

    let dir = temp_dir("dyld_info");
    let bin_path = dir.join("hello_libsystem");
    fs::write(&bin_path, &macho_bytes).unwrap();

    let output = Command::new(macrun_bin())
        .args(["run", "--verbose"])
        .arg(&bin_path)
        .arg("hello-world")
        .output()
        .expect("failed to execute macrun");

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(
        output.status.code(),
        Some(0),
        "failed; stdout={stdout:?} stderr={stderr:?}"
    );
    assert_eq!(
        stdout,
        "DarwinPrintf argc=2 arg1=hello-world ostype=Darwin tag=REBASED_OK\n"
    );

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// Test 3: Modern macOS 12+ LC_DYLD_CHAINED_FIXUPS + Universal Fat + .app bundle
// ============================================================================

#[test]
fn test_chained_fixups_fat_universal_and_app_bundle() {
    // __DATA (segment offset 0x2000 from image base):
    //   0x00: chained bind pointer -> import[0] = "_puts", next=2 (2*4 = +8 bytes -> 0x08)
    //   0x08: chained rebase pointer (DYLD_CHAINED_PTR_64_OFFSET) -> target offset 0x2020, next=0
    //   0x20: "Chained fixups + Universal Fat + .app bundle works!\0"
    let asm = r#"
    _main:
        push rbp
        mov rbp, rsp
        lea r9, [rip + 0x1008 - (. + 7 - _main)]
        mov rdi, [r9]          # load chained-rebased string ptr
        lea r10, [rip + 0x1000 - (. + 7 - _main)]
        call qword ptr [r10]   # call chained-bound _puts
        xor eax, eax
        leave
        ret
    "#;
    let code = assemble_x86_64(asm);

    let mut data = vec![0u8; 0x100];
    // Slot 0x00: bind=1 (bit 63), next=2 (bits 51..63), ordinal=0 (bits 0..24)
    let bind_slot: u64 = (1u64 << 63) | (2u64 << 51) | 0u64;
    data[0x00..0x08].copy_from_slice(&bind_slot.to_le_bytes());
    // Slot 0x08: bind=0, next=0, target=0x2020 (offset from image base)
    let rebase_slot: u64 = 0x2020u64;
    data[0x08..0x10].copy_from_slice(&rebase_slot.to_le_bytes());
    let msg = b"Chained fixups + Universal Fat + .app bundle works!\0";
    data[0x20..0x20 + msg.len()].copy_from_slice(msg);

    // Build LC_DYLD_CHAINED_FIXUPS payload:
    // Header (28 bytes) -> starts_offset=32
    // starts_in_image: seg_count=4, offsets=[0, 0, seg2_rel, 0] (20 bytes -> starts at 32, seg2 at 52)
    // seg2 dyld_chained_starts_in_segment: size=24, page_size=4096, ptr_fmt=6 (OFFSET), seg_off=0x2000, max_valid=0, page_count=1, page_starts=[0]
    // imports at offset 80: 1 entry (lib_ordinal=1, weak=0, name_off=0)
    // symbols at offset 84: "_puts\0"
    let mut cf = vec![0u8; 96];
    cf[0..4].copy_from_slice(&0u32.to_le_bytes()); // fixups_version
    cf[4..8].copy_from_slice(&32u32.to_le_bytes()); // starts_offset
    cf[8..12].copy_from_slice(&80u32.to_le_bytes()); // imports_offset
    cf[12..16].copy_from_slice(&84u32.to_le_bytes()); // symbols_offset
    cf[16..20].copy_from_slice(&1u32.to_le_bytes()); // imports_count
    cf[20..24].copy_from_slice(&DYLD_CHAINED_IMPORT.to_le_bytes()); // imports_format
    cf[24..28].copy_from_slice(&0u32.to_le_bytes()); // symbols_format

    // starts_in_image at 32
    cf[32..36].copy_from_slice(&4u32.to_le_bytes()); // seg_count = 4
    cf[36..40].copy_from_slice(&0u32.to_le_bytes()); // seg 0
    cf[40..44].copy_from_slice(&0u32.to_le_bytes()); // seg 1
    cf[44..48].copy_from_slice(&20u32.to_le_bytes()); // seg 2 rel to starts_offset (32+20=52)
    cf[48..52].copy_from_slice(&0u32.to_le_bytes()); // seg 3

    // seg2 starts at 52
    cf[52..56].copy_from_slice(&24u32.to_le_bytes()); // size
    cf[56..58].copy_from_slice(&4096u16.to_le_bytes()); // page_size
    cf[58..60].copy_from_slice(&DYLD_CHAINED_PTR_64_OFFSET.to_le_bytes()); // pointer_format
    cf[60..68].copy_from_slice(&0x2000u64.to_le_bytes()); // segment_offset
    cf[68..72].copy_from_slice(&0u32.to_le_bytes()); // max_valid_pointer
    cf[72..74].copy_from_slice(&1u16.to_le_bytes()); // page_count
    cf[74..76].copy_from_slice(&0u16.to_le_bytes()); // page_starts[0] = 0

    // import[0] at 80: lib_ordinal=1, weak=0, name_offset=0
    let imp0: u32 = 1u32;
    cf[80..84].copy_from_slice(&imp0.to_le_bytes());
    cf[84..90].copy_from_slice(b"_puts\0");

    let mut builder = MachOBuilder::new();
    builder.text_code = code;
    builder.data_bytes = data;
    builder.dylibs.push("/usr/lib/libSystem.B.dylib".to_string());
    builder.chained_fixups = Some(cf);
    let x86_slice = builder.build();

    // Wrap into a Universal/Fat binary with both arm64 (dummy header) and x86_64 (real slice)!
    let mut arm64_dummy = vec![0u8; 0x1000];
    arm64_dummy[0..4].copy_from_slice(&MH_MAGIC_64.to_le_bytes());
    arm64_dummy[4..8].copy_from_slice(&CPU_TYPE_ARM64.to_le_bytes());

    let x86_off = 0x2000u32;
    let mut fat = vec![0u8; x86_off as usize + x86_slice.len()];
    fat[0..4].copy_from_slice(&FAT_MAGIC.to_be_bytes());
    fat[4..8].copy_from_slice(&2u32.to_be_bytes()); // 2 architectures
    // Slice 0: arm64 at 0x1000
    fat[8..12].copy_from_slice(&CPU_TYPE_ARM64.to_be_bytes());
    fat[12..16].copy_from_slice(&0u32.to_be_bytes());
    fat[16..20].copy_from_slice(&0x1000u32.to_be_bytes());
    fat[20..24].copy_from_slice(&(arm64_dummy.len() as u32).to_be_bytes());
    fat[24..28].copy_from_slice(&12u32.to_be_bytes());
    // Slice 1: x86_64 at 0x2000
    fat[28..32].copy_from_slice(&CPU_TYPE_X86_64.to_be_bytes());
    fat[32..36].copy_from_slice(&3u32.to_be_bytes());
    fat[36..40].copy_from_slice(&x86_off.to_be_bytes());
    fat[40..44].copy_from_slice(&(x86_slice.len() as u32).to_be_bytes());
    fat[44..48].copy_from_slice(&12u32.to_be_bytes());

    fat[0x1000..0x2000].copy_from_slice(&arm64_dummy);
    fat[x86_off as usize..].copy_from_slice(&x86_slice);

    // Package inside HelloMac.app bundle
    let dir = temp_dir("app_bundle");
    let app = dir.join("HelloMac.app");
    let macos_dir = app.join("Contents").join("MacOS");
    fs::create_dir_all(&macos_dir).unwrap();
    fs::write(
        app.join("Contents").join("Info.plist"),
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>CFBundleExecutable</key>
    <string>HelloMac</string>
    <key>CFBundleIdentifier</key>
    <string>dev.macrun.hellomac</string>
</dict>
</plist>
"#,
    )
    .unwrap();
    fs::write(macos_dir.join("HelloMac"), &fat).unwrap();

    // 1. Inspect .app bundle
    let inspect = Command::new(macrun_bin())
        .args(["inspect"])
        .arg(&app)
        .output()
        .expect("macrun inspect failed");
    let inspect_out = String::from_utf8_lossy(&inspect.stdout);
    assert!(inspect.status.success());
    assert!(inspect_out.contains("Universal/Fat Mach-O (arm64, x86_64)"), "out={inspect_out}");
    assert!(inspect_out.contains("1/1 resolved"), "out={inspect_out}");

    // 2. Run .app bundle directly!
    let run = Command::new(macrun_bin())
        .args(["run"])
        .arg(&app)
        .output()
        .expect("macrun run failed");
    let run_out = String::from_utf8_lossy(&run.stdout);
    let run_err = String::from_utf8_lossy(&run.stderr);
    assert_eq!(
        run.status.code(),
        Some(0),
        "failed; stdout={run_out:?} stderr={run_err:?}"
    );
    assert_eq!(
        run_out,
        "Chained fixups + Universal Fat + .app bundle works!\n"
    );

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// Test 4: Unimplemented symbol produces clear diagnostic instead of SIGSEGV
// ============================================================================

#[test]
fn test_unresolved_symbol_diagnostic_stub() {
    let asm = r#"
    _main:
        push rbp
        mov rbp, rsp
        lea r10, [rip + 0x1000 - (. + 7 - _main)]
        call [r10]
        xor eax, eax
        leave
        ret
    "#;
    let code = assemble_x86_64(asm);

    let mut binds = Vec::new();
    binds.push(BIND_OPCODE_SET_DYLIB_ORDINAL_IMM | 1);
    binds.push(BIND_OPCODE_SET_TYPE_IMM | BIND_TYPE_POINTER);
    binds.push(BIND_OPCODE_SET_SEGMENT_AND_OFFSET_ULEB | 2);
    encode_uleb128(0x00, &mut binds);
    binds.push(BIND_OPCODE_SET_SYMBOL_TRAILING_FLAGS_IMM);
    binds.extend_from_slice(b"_MacrunUnimplementedTestSymbol\0");
    binds.push(BIND_OPCODE_DO_BIND);
    binds.push(BIND_OPCODE_DONE);

    let mut builder = MachOBuilder::new();
    builder.text_code = code;
    builder.data_bytes = vec![0u8; 16];
    builder.dylibs.push("/System/Library/Frameworks/AppKit.framework/AppKit".to_string());
    builder.bind_opcodes = binds;
    let macho_bytes = builder.build();

    let dir = temp_dir("unresolved");
    let bin_path = dir.join("needs_appkit");
    fs::write(&bin_path, &macho_bytes).unwrap();

    let output = Command::new(macrun_bin())
        .args(["run"])
        .arg(&bin_path)
        .output()
        .expect("macrun run failed");

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(127));
    assert!(
        stderr.contains("called unimplemented macOS symbol '_MacrunUnimplementedTestSymbol'"),
        "stderr={stderr}"
    );

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// Test 5: Bottles / Lutris Wine-compatible runner + prefix + .macrun.exe shortcut
// ============================================================================

#[test]
fn test_bottles_lutris_runner_prefix_and_shortcut_launch() {
    let asm = r#"
    _main:
        .set got_puts, _main + 0x1000
        .set msg_str,  _main + 0x1020
        push rbp
        mov rbp, rsp
        lea rdi, [rip + msg_str]
        lea r10, [rip + got_puts]
        call qword ptr [r10]
        xor eax, eax
        leave
        ret
    "#;
    let code = assemble_x86_64(asm);

    let mut data = vec![0u8; 0x80];
    let msg = b"Launched via Bottles/Lutris macrun runner!\0";
    data[0x20..0x20 + msg.len()].copy_from_slice(msg);

    let mut binds = Vec::new();
    binds.push(BIND_OPCODE_SET_DYLIB_ORDINAL_IMM | 1);
    binds.push(BIND_OPCODE_SET_TYPE_IMM | BIND_TYPE_POINTER);
    binds.push(BIND_OPCODE_SET_SEGMENT_AND_OFFSET_ULEB | 2);
    encode_uleb128(0x00, &mut binds);
    binds.push(BIND_OPCODE_SET_SYMBOL_TRAILING_FLAGS_IMM);
    binds.extend_from_slice(b"_puts\0");
    binds.push(BIND_OPCODE_DO_BIND);
    binds.push(BIND_OPCODE_DONE);

    let mut builder = MachOBuilder::new();
    builder.text_code = code;
    builder.data_bytes = data;
    builder.dylibs.push("/usr/lib/libSystem.B.dylib".to_string());
    builder.bind_opcodes = binds;
    let macho_bytes = builder.build();

    let dir = temp_dir("bottles_runner");
    let runner_dir = dir.join("runner").join("macrun-0.1");
    let prefix_dir = dir.join("bottle_prefix");
    let src_app = dir.join("BottleApp.app");
    fs::create_dir_all(src_app.join("Contents").join("MacOS")).unwrap();
    fs::write(
        src_app.join("Contents").join("Info.plist"),
        "<plist><dict><key>CFBundleExecutable</key><string>BottleApp</string><key>CFBundleName</key><string>BottleApp</string></dict></plist>",
    )
    .unwrap();
    fs::write(src_app.join("Contents").join("MacOS").join("BottleApp"), &macho_bytes).unwrap();

    // 1. Install runner tree
    let st = Command::new(macrun_bin())
        .args(["integrate", "--target"])
        .arg(&runner_dir)
        .status()
        .unwrap();
    assert!(st.success());

    let wine64 = runner_dir.join("bin").join("wine64");
    let wineboot = runner_dir.join("bin").join("wineboot");

    // 2. Simulate Bottles/Lutris prefix creation (`wineboot --init`)
    let st = Command::new(&wineboot)
        .arg("--init")
        .env("WINEPREFIX", &prefix_dir)
        .status()
        .unwrap();
    assert!(st.success());
    assert!(prefix_dir.join("system.reg").is_file());
    assert!(prefix_dir.join("Applications").is_dir());

    // 3. Install `.app` into the bottle prefix
    let st = Command::new(macrun_bin())
        .args(["install", "--prefix"])
        .arg(&prefix_dir)
        .arg(&src_app)
        .status()
        .unwrap();
    assert!(st.success());
    assert!(
        prefix_dir
            .join("drive_c")
            .join("macrun-apps")
            .join("BottleApp.macrun.exe")
            .is_file()
    );

    // 4. Simulate Bottles/Lutris launching the app using a Windows `C:\` path via `wine64`!
    let out = Command::new(&wine64)
        .arg(r"C:\macrun-apps\BottleApp.macrun.exe")
        .env("WINEPREFIX", &prefix_dir)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stdout={stdout:?} stderr={stderr:?}");
    assert_eq!(stdout, "Launched via Bottles/Lutris macrun runner!\n");

    let settings_out = Command::new(macrun_bin())
        .args(["settings", "--prefix"])
        .arg(&prefix_dir)
        .arg("--json")
        .output()
        .unwrap();
    assert!(settings_out.status.success());
    let settings_json = String::from_utf8_lossy(&settings_out.stdout);
    assert!(settings_json.contains("\"layout\": \"native-macos\""));
    assert!(settings_json.contains("\"wine_compat\": true"));
    assert!(settings_json.contains("\"BottleApp\""));

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// Test 6: Runtime Mach-O dlopen + dlsym + dladdr + dynamic SUD syscall in plugin
// ============================================================================

#[test]
fn test_runtime_macho_dlopen_dlsym_dladdr_and_plugin_sud() {
    // 1. Build a real Mach-O MH_DYLIB exporting `_plugin_greet` at offset 0x1000.
    //    `_plugin_greet(int x)` executes a raw Darwin BSD SYS_WRITE (0x2000004)
    //    from inside the dynamically loaded dylib, then returns `x * 3 + 7`.
    let plugin_asm = r#"
    _plugin_greet:
        .set p_msg, _plugin_greet + 0x1000
        push rbp
        mov rbp, rsp
        push rdi                    # save x
        mov eax, 0x2000004          # Darwin BSD SYS_WRITE
        mov edi, 1
        lea rsi, [rip + p_msg]
        mov edx, 34
        syscall
        pop rax                     # restore x
        imul eax, eax, 3
        add eax, 7
        leave
        ret
    "#;
    let plugin_code = assemble_x86_64(plugin_asm);
    let mut plugin_data = vec![0u8; 64];
    let pmsg = b"Hello from dlopen'd Mach-O dylib!\n";
    plugin_data[0..pmsg.len()].copy_from_slice(pmsg);

    // Minimal export trie exporting "_plugin_greet" at image offset 0x1000:
    // Root node at offset 0: terminal_size=0, child_count=1, edge="_plugin_greet\0", child_off=...
    let mut trie = Vec::new();
    trie.push(0u8); // root terminal_size = 0
    trie.push(1u8); // 1 child
    trie.extend_from_slice(b"_plugin_greet\0");
    let child_off = (trie.len() + 1) as u64; // +1 for 1-byte uleb128 child_off
    encode_uleb128(child_off, &mut trie);
    // Child node: terminal_size, flags=0, address=0x1000, child_count=0
    let mut term = Vec::new();
    encode_uleb128(0, &mut term); // flags = REGULAR
    encode_uleb128(0x1000, &mut term); // offset from image base
    encode_uleb128(term.len() as u64, &mut trie);
    trie.extend_from_slice(&term);
    trie.push(0u8); // child_count = 0

    let mut plugin_builder = MachOBuilder::new();
    plugin_builder.filetype = MH_DYLIB;
    plugin_builder.text_code = plugin_code;
    plugin_builder.data_bytes = plugin_data;
    plugin_builder.exports_trie = Some(trie);
    let plugin_bytes = plugin_builder.build();

    // 2. Build main executable that calls:
    //    - _dlopen("@executable_path/libplugin.dylib", 2)
    //    - _dlsym(h, "plugin_greet")
    //    - _dladdr(fn_ptr, &dlinfo) -> verifies return == 1 & strcmp(dlinfo.dli_sname, "plugin_greet") == 0
    //    - fn_ptr(10) -> expects 37
    //    - __dyld_image_count() -> expects 2
    //    - _dlopen("/usr/lib/libSystem.B.dylib", 2) + _dlsym(sys_h, "getpid")() -> expects > 0
    //    - _dlclose(h)
    let host_asm = r#"
    _main:
        .set got_dlopen,     _main + 0x1000
        .set got_dlsym,      _main + 0x1008
        .set got_dlclose,    _main + 0x1010
        .set got_dladdr,     _main + 0x1018
        .set got_img_cnt,    _main + 0x1020
        .set got_strcmp,     _main + 0x1028
        .set str_plugin,     _main + 0x1040
        .set str_sym,        _main + 0x1080
        .set str_syslib,     _main + 0x10a0
        .set str_getpid,     _main + 0x10d0
        .set dlinfo_buf,     _main + 0x1100

        push rbp
        mov rbp, rsp
        sub rsp, 32

        # h = dlopen("@executable_path/libplugin.dylib", 2)
        lea rdi, [rip + str_plugin]
        mov esi, 2
        lea rax, [rip + got_dlopen]
        call qword ptr [rax]
        test rax, rax
        jz fail_dlopen
        mov [rbp-8], rax            # save handle

        # fn_ptr = dlsym(h, "plugin_greet")
        mov rdi, rax
        lea rsi, [rip + str_sym]
        lea rax, [rip + got_dlsym]
        call qword ptr [rax]
        test rax, rax
        jz fail_dlsym
        mov [rbp-16], rax           # save fn_ptr

        # dladdr(fn_ptr, &dlinfo)
        mov rdi, rax
        lea rsi, [rip + dlinfo_buf]
        lea rax, [rip + got_dladdr]
        call qword ptr [rax]
        cmp eax, 1
        jne fail_dladdr

        # strcmp(dlinfo.dli_sname, "plugin_greet") == 0
        lea rax, [rip + dlinfo_buf]
        mov rdi, [rax + 16]         # dli_sname
        lea rsi, [rip + str_sym]
        lea rax, [rip + got_strcmp]
        call qword ptr [rax]
        test eax, eax
        jnz fail_dladdr_name

        # res = fn_ptr(10) -> must return 37
        mov edi, 10
        mov rax, [rbp-16]
        call rax
        mov [rbp-24], eax

        # _dyld_image_count() == 2
        lea rax, [rip + got_img_cnt]
        call qword ptr [rax]
        cmp eax, 2
        jne fail_imgcnt

        # Virtual system dylib dlopen("/usr/lib/libSystem.B.dylib") + dlsym("getpid")
        lea rdi, [rip + str_syslib]
        mov esi, 2
        lea rax, [rip + got_dlopen]
        call qword ptr [rax]
        test rax, rax
        jz fail_sys
        mov rdi, rax
        lea rsi, [rip + str_getpid]
        lea rax, [rip + got_dlsym]
        call qword ptr [rax]
        test rax, rax
        jz fail_sys
        call rax
        test eax, eax
        jle fail_sys

        # dlclose(h)
        mov rdi, [rbp-8]
        lea rax, [rip + got_dlclose]
        call qword ptr [rax]

        mov eax, [rbp-24]           # return 37
        leave
        ret

    fail_dlopen:      mov eax, 101; leave; ret
    fail_dlsym:       mov eax, 102; leave; ret
    fail_dladdr:      mov eax, 103; leave; ret
    fail_dladdr_name: mov eax, 104; leave; ret
    fail_imgcnt:      mov eax, 105; leave; ret
    fail_sys:         mov eax, 106; leave; ret
    "#;
    let host_code = assemble_x86_64(host_asm);

    let mut host_data = vec![0u8; 0x200];
    let s1 = b"@executable_path/libplugin.dylib\0";
    host_data[0x40..0x40 + s1.len()].copy_from_slice(s1);
    let s2 = b"plugin_greet\0";
    host_data[0x80..0x80 + s2.len()].copy_from_slice(s2);
    let s3 = b"/usr/lib/libSystem.B.dylib\0";
    host_data[0xa0..0xa0 + s3.len()].copy_from_slice(s3);
    let s4 = b"getpid\0";
    host_data[0xd0..0xd0 + s4.len()].copy_from_slice(s4);

    let mut binds = Vec::new();
    binds.push(BIND_OPCODE_SET_DYLIB_ORDINAL_IMM | 1);
    binds.push(BIND_OPCODE_SET_TYPE_IMM | BIND_TYPE_POINTER);
    binds.push(BIND_OPCODE_SET_SEGMENT_AND_OFFSET_ULEB | 2);
    encode_uleb128(0x00, &mut binds);
    for sym in [
        "_dlopen",
        "_dlsym",
        "_dlclose",
        "_dladdr",
        "__dyld_image_count",
        "_strcmp",
    ] {
        binds.push(BIND_OPCODE_SET_SYMBOL_TRAILING_FLAGS_IMM);
        binds.extend_from_slice(sym.as_bytes());
        binds.push(0);
        binds.push(BIND_OPCODE_DO_BIND);
    }
    binds.push(BIND_OPCODE_DONE);

    let mut host_builder = MachOBuilder::new();
    host_builder.text_code = host_code;
    host_builder.data_bytes = host_data;
    host_builder.dylibs.push("/usr/lib/libSystem.B.dylib".to_string());
    host_builder.bind_opcodes = binds;
    let host_bytes = host_builder.build();

    let dir = temp_dir("dlopen_plugin");
    let host_path = dir.join("host_app");
    let plugin_path = dir.join("libplugin.dylib");
    fs::write(&host_path, &host_bytes).unwrap();
    fs::write(&plugin_path, &plugin_bytes).unwrap();

    let out = Command::new(macrun_bin())
        .args(["run", "--verbose"])
        .arg(&host_path)
        .output()
        .expect("macrun run failed");

    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(37),
        "unexpected exit code; stdout={stdout:?} stderr={stderr:?}"
    );
    assert_eq!(stdout, "Hello from dlopen'd Mach-O dylib!\n");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn test_independent_macos_versions_and_linked_abstract_libs() {
    let dir = temp_dir("macos_versions");
    let versions_dir = dir.join("versions");
    let prefix_a = dir.join("prefix_ventura");
    let prefix_b = dir.join("prefix_sequoia");

    // 1. Create two independent macOS version environments (Ventura 13.6.9 & Sequoia 15.2.0)
    let out = Command::new(macrun_bin())
        .env("MACRUN_VERSIONS_DIR", &versions_dir)
        .args(["version", "create", "ventura"])
        .output()
        .expect("macrun version create ventura failed");
    assert!(
        out.status.success(),
        "version create ventura failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let out = Command::new(macrun_bin())
        .env("MACRUN_VERSIONS_DIR", &versions_dir)
        .args(["version", "create", "sequoia"])
        .output()
        .expect("macrun version create sequoia failed");
    assert!(
        out.status.success(),
        "version create sequoia failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // 2. Initialize two Wine/Lutris-style prefixes, each linked to its own macOS version + abstract libs
    let out = Command::new(macrun_bin())
        .env("MACRUN_VERSIONS_DIR", &versions_dir)
        .args(["prefix", "init", "--prefix"])
        .arg(&prefix_a)
        .args(["--macos", "macos-13.6"])
        .output()
        .expect("prefix init ventura failed");
    assert!(
        out.status.success(),
        "prefix init ventura failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    let out = Command::new(macrun_bin())
        .env("MACRUN_VERSIONS_DIR", &versions_dir)
        .args(["prefix", "init", "--prefix"])
        .arg(&prefix_b)
        .args(["--macos", "macos-15.2"])
        .output()
        .expect("prefix init sequoia failed");
    assert!(
        out.status.success(),
        "prefix init sequoia failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );

    // Verify abstract frameworks and /usr/lib dylibs are symlinked into independent version roots
    let fw_a = fs::read_link(prefix_a.join("System/Library/Frameworks/AppKit.framework"))
        .expect("AppKit.framework symlink missing in prefix A");
    let fw_b = fs::read_link(prefix_b.join("System/Library/Frameworks/AppKit.framework"))
        .expect("AppKit.framework symlink missing in prefix B");
    assert!(fw_a.starts_with(versions_dir.join("macos-13.6")));
    assert!(fw_b.starts_with(versions_dir.join("macos-15.2")));

    let sys_a = fs::read_link(prefix_a.join("usr/lib/libSystem.B.dylib"))
        .expect("libSystem.B.dylib symlink missing in prefix A");
    assert!(sys_a.starts_with(versions_dir.join("macos-13.6")));

    // 3. Build a real x86_64 Mach-O binary that queries sysctlbyname("kern.osproductversion")
    //    AND reads /System/Library/CoreServices/SystemVersion.plist via raw Darwin syscalls.
    let asm = r#"
    _start:
        sub rsp, 640

        // SYS_SYSCTLBYNAME (0x2000112): ("kern.osproductversion", 21, ver_buf, &oldlen)
        mov qword ptr [rsp], 64
        mov eax, 0x2000112
        lea rdi, [rip + str_sysctl]
        mov esi, 21
        lea rdx, [rsp + 16]
        mov r10, rsp
        xor r8d, r8d
        xor r9d, r9d
        syscall
        jc fail_sysctl

        // write(1, ver_buf, oldlen)
        mov rdx, [rsp]
        mov eax, 0x2000004
        mov edi, 1
        lea rsi, [rsp + 16]
        syscall

        // open("/System/Library/CoreServices/SystemVersion.plist", O_RDONLY)
        mov eax, 0x2000005
        lea rdi, [rip + str_plist]
        xor esi, esi
        xor edx, edx
        syscall
        jc fail_open

        // read(fd, plist_buf, 512)
        mov rdi, rax
        mov eax, 0x2000003
        lea rsi, [rsp + 96]
        mov edx, 512
        syscall
        jc fail_read

        // write(1, plist_buf, nread)
        mov rdx, rax
        mov eax, 0x2000004
        mov edi, 1
        lea rsi, [rsp + 96]
        syscall

        // exit(0)
        mov eax, 0x2000001
        xor edi, edi
        syscall

    fail_sysctl:
        mov eax, 0x2000001
        mov edi, 97
        syscall
    fail_open:
        mov eax, 0x2000001
        mov edi, 98
        syscall
    fail_read:
        mov eax, 0x2000001
        mov edi, 99
        syscall

    str_sysctl:
        .asciz "kern.osproductversion"
    str_plist:
        .asciz "/System/Library/CoreServices/SystemVersion.plist"
    "#;
    let code = assemble_x86_64(asm);

    let mut builder = MachOBuilder::new();
    builder.text_code = code;
    builder.data_bytes = vec![0u8; 64];
    builder.entry_is_unixthread = true;
    let probe_bytes = builder.build();

    let probe_path = dir.join("os_probe");
    fs::write(&probe_path, &probe_bytes).unwrap();

    // 4. Run probe in Prefix A (Ventura 13.6.9) vs Prefix B (Sequoia 15.2.0)
    let out_a = Command::new(macrun_bin())
        .env("MACRUN_VERSIONS_DIR", &versions_dir)
        .args(["run", "--prefix"])
        .arg(&prefix_a)
        .arg(&probe_path)
        .output()
        .expect("probe in prefix A failed");
    assert_eq!(
        out_a.status.code(),
        Some(0),
        "probe A stderr: {}",
        String::from_utf8_lossy(&out_a.stderr)
    );
    let txt_a = String::from_utf8_lossy(&out_a.stdout);
    assert!(txt_a.contains("13.6.9"), "prefix A output missing 13.6.9: {txt_a}");
    assert!(txt_a.contains("22G830"), "prefix A plist missing 22G830: {txt_a}");

    let out_b = Command::new(macrun_bin())
        .env("MACRUN_VERSIONS_DIR", &versions_dir)
        .args(["run", "--prefix"])
        .arg(&prefix_b)
        .arg(&probe_path)
        .output()
        .expect("probe in prefix B failed");
    assert_eq!(out_b.status.code(), Some(0));
    let txt_b = String::from_utf8_lossy(&out_b.stdout);
    assert!(txt_b.contains("15.2.0"), "prefix B output missing 15.2.0: {txt_b}");
    assert!(txt_b.contains("24C101"), "prefix B plist missing 24C101: {txt_b}");

    // 5. Switch Prefix A from Ventura -> Sequoia via `macrun prefix set-version`
    let out_sw = Command::new(macrun_bin())
        .env("MACRUN_VERSIONS_DIR", &versions_dir)
        .args(["prefix", "set-version", "--prefix"])
        .arg(&prefix_a)
        .arg("macos-15.2")
        .output()
        .expect("prefix set-version failed");
    assert!(
        out_sw.status.success(),
        "set-version failed: {}",
        String::from_utf8_lossy(&out_sw.stderr)
    );

    let out_a2 = Command::new(macrun_bin())
        .env("MACRUN_VERSIONS_DIR", &versions_dir)
        .args(["run", "--prefix"])
        .arg(&prefix_a)
        .arg(&probe_path)
        .output()
        .expect("probe in switched prefix A failed");
    assert_eq!(out_a2.status.code(), Some(0));
    let txt_a2 = String::from_utf8_lossy(&out_a2.stdout);
    assert!(txt_a2.contains("15.2.0"), "switched prefix A missing 15.2.0: {txt_a2}");
    assert!(txt_a2.contains("24C101"), "switched prefix A plist missing 24C101: {txt_a2}");

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// Test 8: Bottles 67.11 workflow (`wineboot -i /nogui`, `start /wait /d /unix`, `.lnk`, `WineBridge.exe runExe`)
// ============================================================================

#[test]
fn test_bottles_67_11_start_zip_install_lnk_and_winebridge() {
    let asm = r#"
    _main:
        .set got_puts, _main + 0x1000
        .set msg_str,  _main + 0x1020
        push rbp
        mov rbp, rsp
        lea rdi, [rip + msg_str]
        lea r10, [rip + got_puts]
        call qword ptr [r10]
        xor eax, eax
        leave
        ret
    "#;
    let code = assemble_x86_64(asm);

    let mut data = vec![0u8; 0x80];
    let msg = b"Hello from Bottles 67.11 WineBridge!\0";
    data[0x20..0x20 + msg.len()].copy_from_slice(msg);

    let mut binds = Vec::new();
    binds.push(BIND_OPCODE_SET_DYLIB_ORDINAL_IMM | 1);
    binds.push(BIND_OPCODE_SET_TYPE_IMM | BIND_TYPE_POINTER);
    binds.push(BIND_OPCODE_SET_SEGMENT_AND_OFFSET_ULEB | 2);
    encode_uleb128(0x00, &mut binds);
    binds.push(BIND_OPCODE_SET_SYMBOL_TRAILING_FLAGS_IMM);
    binds.extend_from_slice(b"_puts\0");
    binds.push(BIND_OPCODE_DO_BIND);
    binds.push(BIND_OPCODE_DONE);

    let mut builder = MachOBuilder::new();
    builder.text_code = code;
    builder.data_bytes = data;
    builder.dylibs.push("/usr/lib/libSystem.B.dylib".to_string());
    builder.bind_opcodes = binds;
    let macho_bytes = builder.build();

    let dir = temp_dir("bottles_67_11");
    let runner_dir = dir.join("runner").join("macrun-0.1");
    let prefix_dir = dir.join("bottle");
    let stage_dir = dir.join("stage");
    let src_app = stage_dir.join("TestApp.app");
    fs::create_dir_all(src_app.join("Contents").join("MacOS")).unwrap();
    fs::write(
        src_app.join("Contents").join("Info.plist"),
        "<plist><dict><key>CFBundleExecutable</key><string>TestApp</string><key>CFBundleName</key><string>TestApp</string></dict></plist>",
    )
    .unwrap();
    fs::write(src_app.join("Contents").join("MacOS").join("TestApp"), &macho_bytes).unwrap();

    let zip_path = dir.join("TestApp.zip");
    let py_st = Command::new("python3")
        .arg("-c")
        .arg("import os, sys, zipfile\nsrc, dst = sys.argv[1], sys.argv[2]\nwith zipfile.ZipFile(dst, 'w') as z:\n    for root, _, files in os.walk(src):\n        for f in files:\n            p = os.path.join(root, f)\n            z.write(p, os.path.relpath(p, os.path.dirname(src)))\n")
        .arg(&src_app)
        .arg(&zip_path)
        .status()
        .expect("python3 zipfile creation failed");
    assert!(py_st.success());

    let st = Command::new(macrun_bin())
        .args(["integrate", "--target"])
        .arg(&runner_dir)
        .status()
        .unwrap();
    assert!(st.success());

    let wine64 = runner_dir.join("bin").join("wine64");
    let wineboot = runner_dir.join("bin").join("wineboot");
    let winepath = runner_dir.join("bin").join("winepath");

    // 1. Bottles `WineBoot.init()` invokes `wineboot -i /nogui`
    let st = Command::new(&wineboot)
        .args(["-i", "/nogui"])
        .env("WINEPREFIX", &prefix_dir)
        .status()
        .unwrap();
    assert!(st.success());
    assert!(prefix_dir.join("Applications").is_dir());
    assert!(prefix_dir.join("Library").is_dir());
    assert!(prefix_dir.join("System").is_dir());
    assert!(prefix_dir.join("drive_c").is_dir());
    assert!(prefix_dir.join("drive_c/windows/system32/kernel32.dll").is_file());
    assert!(prefix_dir.join("system.reg").is_file());

    // 2. Verify `winepath -w $WINEPREFIX/drive_c` prints `C:\`
    let wp_out = Command::new(&winepath)
        .args(["-w", &prefix_dir.join("drive_c").to_string_lossy()])
        .env("WINEPREFIX", &prefix_dir)
        .output()
        .unwrap();
    assert!(wp_out.status.success());
    assert_eq!(String::from_utf8_lossy(&wp_out.stdout).trim(), r"C:\");

    // 3. Install `.zip` via Bottles `Start.run()` invocation (`start /wait /d Z:\tmp /unix <zip>`)
    let st = Command::new(&wine64)
        .args(["start", "/wait", "/d", r"Z:\tmp", "/unix"])
        .arg(&zip_path)
        .env("WINEPREFIX", &prefix_dir)
        .status()
        .unwrap();
    assert!(st.success());

    assert!(prefix_dir.join("drive_c/macrun-apps/TestApp.macrun.exe").is_file());
    assert!(
        prefix_dir
            .join("drive_c/users/user/Start Menu/Programs/macrun/TestApp.lnk")
            .is_file()
    );

    // 4. Launch via Bottles `WineBridge.exe runExe "C:\macrun-apps\TestApp.macrun.exe"`
    let out = Command::new(&wine64)
        .args([
            "/app/share/bottles/winebridge/WineBridge.exe",
            "runExe",
            r"C:\macrun-apps\TestApp.macrun.exe",
        ])
        .env("WINEPREFIX", &prefix_dir)
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "stdout={stdout:?} stderr={stderr:?}");
    assert_eq!(stdout, "Hello from Bottles 67.11 WineBridge!\n");

    // 5. Bottles `wineboot -k /nogui` should cleanly no-op
    let st = Command::new(&wineboot)
        .args(["-k", "/nogui"])
        .env("WINEPREFIX", &prefix_dir)
        .status()
        .unwrap();
    assert!(st.success());

    let _ = fs::remove_dir_all(&dir);
}
