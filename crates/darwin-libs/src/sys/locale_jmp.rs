use super::*;

// ============================================================================
// Darwin <runetype.h> locale table (`__DefaultRuneLocale`, `___maskrune`)
// ============================================================================

pub(crate) const DARWIN_CTYPE_A: u32 = 0x0000_0100;
pub(crate) const DARWIN_CTYPE_C: u32 = 0x0000_0200;
pub(crate) const DARWIN_CTYPE_D: u32 = 0x0000_0400;
pub(crate) const DARWIN_CTYPE_G: u32 = 0x0000_0800;
pub(crate) const DARWIN_CTYPE_L: u32 = 0x0000_1000;
pub(crate) const DARWIN_CTYPE_P: u32 = 0x0000_2000;
pub(crate) const DARWIN_CTYPE_S: u32 = 0x0000_4000;
pub(crate) const DARWIN_CTYPE_U: u32 = 0x0000_8000;
pub(crate) const DARWIN_CTYPE_X: u32 = 0x0001_0000;
pub(crate) const DARWIN_CTYPE_B: u32 = 0x0002_0000;
pub(crate) const DARWIN_CTYPE_R: u32 = 0x0004_0000;

#[repr(C)]
pub(crate) struct DarwinRuneLocale {
    pub(crate) magic: [u8; 8],
    pub(crate) encoding: [u8; 32],
    pub(crate) sgetrune: usize,
    pub(crate) sputrune: usize,
    pub(crate) invalid_rune: i32,
    pub(crate) runetype: [u32; 256],
    pub(crate) maplower: [i32; 256],
    pub(crate) mapupper: [i32; 256],
    pub(crate) trailing: [u32; 256],
}

pub(crate) const fn build_default_rune_locale() -> DarwinRuneLocale {
    let mut loc = DarwinRuneLocale {
        magic: *b"RuneMagA",
        encoding: [0u8; 32],
        sgetrune: 0,
        sputrune: 0,
        invalid_rune: -3,
        runetype: [0u32; 256],
        maplower: [0i32; 256],
        mapupper: [0i32; 256],
        trailing: [0u32; 256],
    };
    loc.encoding[0] = b'N';
    loc.encoding[1] = b'O';
    loc.encoding[2] = b'N';
    loc.encoding[3] = b'E';

    let mut i = 0usize;
    while i < 256 {
        loc.maplower[i] = i as i32;
        loc.mapupper[i] = i as i32;
        if i < 128 {
            let b = i as u8;
            let mut flags = 0u32;
            if b < 0x20 || b == 0x7f {
                flags |= DARWIN_CTYPE_C;
            }
            if (b >= 0x09 && b <= 0x0d) || b == b' ' {
                flags |= DARWIN_CTYPE_S;
            }
            if b == b'\t' || b == b' ' {
                flags |= DARWIN_CTYPE_B;
            }
            if b >= 0x20 && b <= 0x7e {
                flags |= DARWIN_CTYPE_R;
            }
            if b >= b'0' && b <= b'9' {
                flags |= DARWIN_CTYPE_D | DARWIN_CTYPE_G | DARWIN_CTYPE_X | ((b - b'0') as u32);
            } else if b >= b'A' && b <= b'Z' {
                flags |= DARWIN_CTYPE_A | DARWIN_CTYPE_G | DARWIN_CTYPE_U;
                if b <= b'F' {
                    flags |= DARWIN_CTYPE_X | ((b - b'A' + 10) as u32);
                }
                loc.maplower[i] = (b + 32) as i32;
            } else if b >= b'a' && b <= b'z' {
                flags |= DARWIN_CTYPE_A | DARWIN_CTYPE_G | DARWIN_CTYPE_L;
                if b <= b'f' {
                    flags |= DARWIN_CTYPE_X | ((b - b'a' + 10) as u32);
                }
                loc.mapupper[i] = (b - 32) as i32;
            } else if b > 0x20 && b <= 0x7e {
                flags |= DARWIN_CTYPE_G | DARWIN_CTYPE_P;
            }
            loc.runetype[i] = flags;
        }
        i += 1;
    }
    loc
}

pub(crate) static DEFAULT_RUNE_LOCALE: DarwinRuneLocale = build_default_rune_locale();

pub(crate) extern "C" fn darwin_maskrune(c: c_int, f: c_ulong) -> c_int {
    if (c as u32) >= 256 {
        return 0;
    }
    let bits = DEFAULT_RUNE_LOCALE.runetype[c as usize] as u64 & f;
    bits as c_int
}

pub(crate) extern "C" fn darwin_tolower(c: c_int) -> c_int {
    if (c as u32) < 256 {
        DEFAULT_RUNE_LOCALE.maplower[c as usize]
    } else {
        c
    }
}

pub(crate) extern "C" fn darwin_toupper(c: c_int) -> c_int {
    if (c as u32) < 256 {
        DEFAULT_RUNE_LOCALE.mapupper[c as usize]
    } else {
        c
    }
}

// ============================================================================
// Darwin-sized naked x86_64 `setjmp` / `longjmp` (<= 148-byte `jmp_buf`)
// ============================================================================

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
pub(crate) unsafe extern "C" fn darwin_setjmp(_env: *mut u64) -> c_int {
    core::arch::naked_asm!(
        "mov [rdi + 0], rbx",
        "mov [rdi + 8], rbp",
        "mov [rdi + 16], r12",
        "mov [rdi + 24], r13",
        "mov [rdi + 32], r14",
        "mov [rdi + 40], r15",
        "lea rax, [rsp + 8]",
        "mov [rdi + 48], rax",
        "mov rax, [rsp]",
        "mov [rdi + 56], rax",
        "xor eax, eax",
        "ret",
    );
}

#[cfg(target_arch = "x86_64")]
#[unsafe(naked)]
pub(crate) unsafe extern "C" fn darwin_longjmp(_env: *const u64, _val: c_int) -> ! {
    core::arch::naked_asm!(
        "mov eax, esi",
        "test eax, eax",
        "jnz 2f",
        "mov eax, 1",
        "2:",
        "mov rbx, [rdi + 0]",
        "mov rbp, [rdi + 8]",
        "mov r12, [rdi + 16]",
        "mov r13, [rdi + 24]",
        "mov r14, [rdi + 32]",
        "mov r15, [rdi + 40]",
        "mov rsp, [rdi + 48]",
        "jmp qword ptr [rdi + 56]",
    );
}
