//! Mach-O `__TEXT,__unwind_info` -> DWARF `.eh_frame` translator and `libgcc_s` registration.
//!
//! macOS binaries use Apple's compact unwind format (`__TEXT,__unwind_info`) alongside standard
//! Itanium `__TEXT,__gcc_except_tab` LSDAs. Translating compact unwind tables to DWARF `.eh_frame`
//! and registering them via `libgcc_s.so.1`'s `__register_frame` enables native C++ exception
//! propagation (`try`/`catch` and stack unwinding via `libc++abi.so.1`'s `__gxx_personality_v0`).

use std::collections::HashMap;
use std::ffi::{c_char, c_int, c_void};
use std::sync::OnceLock;

use darwin_macho::MachO;

const UNWIND_SECTION_VERSION: u32 = 1;
const UNWIND_SECOND_LEVEL_REGULAR: u32 = 2;
const UNWIND_SECOND_LEVEL_COMPRESSED: u32 = 3;

const UNWIND_X86_64_MODE_MASK: u32 = 0x0f00_0000;
const UNWIND_X86_64_MODE_RBP_FRAME: u32 = 0x0100_0000;
const UNWIND_X86_64_MODE_STACK_IMMD: u32 = 0x0200_0000;
const UNWIND_HAS_LSDA: u32 = 0x4000_0000;

const DW_EH_PE_ABSPTR: u8 = 0x00;
const DW_CFA_NOP: u8 = 0x00;
const DW_CFA_DEF_CFA: u8 = 0x0c;
const DW_CFA_DEF_CFA_OFFSET: u8 = 0x0e;
const DW_CFA_OFFSET_BASE: u8 = 0x80;

unsafe extern "C" {
    fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

struct FrameRegistry {
    register: Option<unsafe extern "C" fn(*const c_void)>,
    deregister: Option<unsafe extern "C" fn(*const c_void)>,
}

static FRAME_REGISTRY: OnceLock<FrameRegistry> = OnceLock::new();

fn frame_registry() -> &'static FrameRegistry {
    FRAME_REGISTRY.get_or_init(|| unsafe {
        const RTLD_LAZY: c_int = 1;
        let handle = dlopen(c"libgcc_s.so.1".as_ptr(), RTLD_LAZY);
        if handle.is_null() {
            return FrameRegistry {
                register: None,
                deregister: None,
            };
        }
        let reg_ptr = dlsym(handle, c"__register_frame".as_ptr());
        let dereg_ptr = dlsym(handle, c"__deregister_frame".as_ptr());
        FrameRegistry {
            register: if reg_ptr.is_null() {
                None
            } else {
                Some(core::mem::transmute::<*mut c_void, unsafe extern "C" fn(*const c_void)>(reg_ptr))
            },
            deregister: if dereg_ptr.is_null() {
                None
            } else {
                Some(core::mem::transmute::<*mut c_void, unsafe extern "C" fn(*const c_void)>(dereg_ptr))
            },
        }
    })
}

/// Register a synthesized `.eh_frame` buffer (terminated by a `0u32` length) with host `libgcc_s`.
pub fn register_eh_frame(buf: &[u8]) {
    if buf.len() >= 8 {
        if let Some(f) = frame_registry().register {
            unsafe { f(buf.as_ptr() as *const c_void) };
        }
    }
}

/// Deregister a synthesized `.eh_frame` buffer before unmapping its Mach-O image.
pub fn deregister_eh_frame(buf: &[u8]) {
    if buf.len() >= 8 {
        if let Some(f) = frame_registry().deregister {
            unsafe { f(buf.as_ptr() as *const c_void) };
        }
    }
}

#[inline]
fn read_u16(data: &[u8], off: usize) -> Option<u16> {
    data.get(off..off + 2)
        .map(|s| u16::from_le_bytes(s.try_into().unwrap()))
}

#[inline]
fn read_u32(data: &[u8], off: usize) -> Option<u32> {
    data.get(off..off + 4)
        .map(|s| u32::from_le_bytes(s.try_into().unwrap()))
}

#[inline]
fn push_uleb128(buf: &mut Vec<u8>, mut val: u64) {
    loop {
        let byte = (val & 0x7f) as u8;
        val >>= 7;
        if val == 0 {
            buf.push(byte);
            break;
        } else {
            buf.push(byte | 0x80);
        }
    }
}

#[inline]
fn pad_align8_and_patch_len(buf: &mut Vec<u8>, record_start: usize) {
    while (buf.len() & 7) != 0 {
        buf.push(DW_CFA_NOP);
    }
    let body_len = (buf.len() - record_start - 4) as u32;
    buf[record_start..record_start + 4].copy_from_slice(&body_len.to_le_bytes());
}

#[inline]
fn apple_reg_to_dwarf(code: u32) -> Option<u8> {
    match code {
        1 => Some(3),  // RBX
        2 => Some(12), // R12
        3 => Some(13), // R13
        4 => Some(14), // R14
        5 => Some(15), // R15
        6 => Some(6),  // RBP
        _ => None,
    }
}

fn emit_cie_basic(buf: &mut Vec<u8>) -> usize {
    let start = buf.len();
    buf.extend_from_slice(&0u32.to_le_bytes()); // length placeholder
    buf.extend_from_slice(&0u32.to_le_bytes()); // CIE id = 0
    buf.push(1); // version = 1
    buf.extend_from_slice(b"zR\0");
    push_uleb128(buf, 1); // code alignment factor
    buf.push(0x78); // data alignment factor (-8 in SLEB128)
    push_uleb128(buf, 16); // return address register = RIP (16)
    push_uleb128(buf, 1); // augmentation data length
    buf.push(DW_EH_PE_ABSPTR); // FDE pointer encoding
    // Initial instructions: CFA = rsp + 8; RIP = *(CFA - 8)
    buf.extend_from_slice(&[DW_CFA_DEF_CFA, 7, 8, DW_CFA_OFFSET_BASE | 16, 1]);
    pad_align8_and_patch_len(buf, start);
    start
}

fn emit_cie_personality(buf: &mut Vec<u8>, pers_ptr: usize) -> usize {
    let start = buf.len();
    buf.extend_from_slice(&0u32.to_le_bytes()); // length placeholder
    buf.extend_from_slice(&0u32.to_le_bytes()); // CIE id = 0
    buf.push(1); // version = 1
    buf.extend_from_slice(b"zPLR\0");
    push_uleb128(buf, 1); // code alignment factor
    buf.push(0x78); // data alignment factor (-8 in SLEB128)
    push_uleb128(buf, 16); // return address register = RIP (16)
    push_uleb128(buf, 11); // augmentation data length (1 + 8 + 1 + 1)
    buf.push(DW_EH_PE_ABSPTR); // personality encoding
    buf.extend_from_slice(&(pers_ptr as u64).to_le_bytes());
    buf.push(DW_EH_PE_ABSPTR); // LSDA encoding
    buf.push(DW_EH_PE_ABSPTR); // FDE pointer encoding
    // Initial instructions: CFA = rsp + 8; RIP = *(CFA - 8)
    buf.extend_from_slice(&[DW_CFA_DEF_CFA, 7, 8, DW_CFA_OFFSET_BASE | 16, 1]);
    pad_align8_and_patch_len(buf, start);
    start
}

/// Translate a Mach-O `__TEXT,__unwind_info` section into a DWARF `.eh_frame` buffer.
pub fn build_eh_frame_from_macho(
    macho: &MachO<'_>,
    image_base: usize,
    slide: i64,
) -> Option<Box<[u8]>> {
    let unwind_sec = macho
        .segments
        .iter()
        .flat_map(|s| s.sections.iter())
        .find(|sec| sec.segname == "__TEXT" && sec.sectname == "__unwind_info")?;

    let start = unwind_sec.offset as usize;
    let end = start.checked_add(unwind_sec.size as usize)?;
    let ui = macho.raw.get(start..end)?;
    let text_base = macho
        .text_segment()
        .map(|s| s.vmaddr.wrapping_add(slide as u64) as usize)
        .unwrap_or(image_base);

    build_eh_frame_from_unwind_info(ui, text_base, |slot_addr| unsafe {
        core::ptr::read_unaligned(slot_addr as *const usize)
    })
}

/// Translate raw `__unwind_info` bytes into an `.eh_frame` table.
pub fn build_eh_frame_from_unwind_info(
    ui: &[u8],
    text_base: usize,
    read_got_ptr: impl Fn(usize) -> usize,
) -> Option<Box<[u8]>> {
    if ui.len() < 28 {
        return None;
    }
    let version = read_u32(ui, 0)?;
    if version != UNWIND_SECTION_VERSION {
        return None;
    }
    let common_off = read_u32(ui, 4)? as usize;
    let common_cnt = read_u32(ui, 8)? as usize;
    let pers_off = read_u32(ui, 12)? as usize;
    let pers_cnt = read_u32(ui, 16)? as usize;
    let idx_off = read_u32(ui, 20)? as usize;
    let idx_cnt = read_u32(ui, 24)? as usize;
    if idx_cnt < 2 {
        return None;
    }

    let mut common_encodings = Vec::with_capacity(common_cnt);
    for i in 0..common_cnt {
        common_encodings.push(read_u32(ui, common_off + i * 4)?);
    }

    let mut personalities = Vec::with_capacity(pers_cnt);
    for i in 0..pers_cnt {
        let got_off = read_u32(ui, pers_off + i * 4)? as usize;
        let resolved_ptr = if got_off != 0 {
            read_got_ptr(text_base.wrapping_add(got_off))
        } else {
            0
        };
        personalities.push(resolved_ptr);
    }

    // Parse LSDA index table spanning [index[0].lsda_off .. index[idx_cnt - 1].lsda_off).
    let lsda_start = read_u32(ui, idx_off + 8)? as usize;
    let lsda_end = read_u32(ui, idx_off + (idx_cnt - 1) * 12 + 8)? as usize;
    let mut lsdas: HashMap<u32, u32> = HashMap::new();
    if lsda_start <= lsda_end && lsda_end <= ui.len() {
        let mut off = lsda_start;
        while off + 8 <= lsda_end {
            let func_off = read_u32(ui, off)?;
            let lsda_off = read_u32(ui, off + 4)?;
            lsdas.insert(func_off, lsda_off);
            off += 8;
        }
    }

    // Expand all first-level pages into `(functionOffset, encoding)` entries.
    let mut entries: Vec<(u32, u32)> = Vec::new();
    for i in 0..(idx_cnt - 1) {
        let base_func_off = read_u32(ui, idx_off + i * 12)?;
        let p2_off = read_u32(ui, idx_off + i * 12 + 4)? as usize;
        if p2_off == 0 {
            continue;
        }
        let kind = read_u32(ui, p2_off)?;
        match kind {
            UNWIND_SECOND_LEVEL_REGULAR => {
                let entry_page_off = read_u16(ui, p2_off + 4)? as usize;
                let entry_cnt = read_u16(ui, p2_off + 6)? as usize;
                for j in 0..entry_cnt {
                    let e_off = p2_off + entry_page_off + j * 8;
                    let func_off = read_u32(ui, e_off)?;
                    let enc = read_u32(ui, e_off + 4)?;
                    entries.push((func_off, enc));
                }
            }
            UNWIND_SECOND_LEVEL_COMPRESSED => {
                let entry_page_off = read_u16(ui, p2_off + 4)? as usize;
                let entry_cnt = read_u16(ui, p2_off + 6)? as usize;
                let enc_page_off = read_u16(ui, p2_off + 8)? as usize;
                let enc_cnt = read_u16(ui, p2_off + 10)? as usize;
                for j in 0..entry_cnt {
                    let word = read_u32(ui, p2_off + entry_page_off + j * 4)?;
                    let func_off = base_func_off + (word & 0x00ff_ffff);
                    let eidx = ((word >> 24) & 0xff) as usize;
                    let enc = if eidx < common_cnt {
                        common_encodings[eidx]
                    } else {
                        let pidx = eidx - common_cnt;
                        if pidx < enc_cnt {
                            read_u32(ui, p2_off + enc_page_off + pidx * 4)?
                        } else {
                            0
                        }
                    };
                    entries.push((func_off, enc));
                }
            }
            _ => {}
        }
    }

    let end_func_off = read_u32(ui, idx_off + (idx_cnt - 1) * 12)?;
    if entries.is_empty() {
        return None;
    }

    let mut buf: Vec<u8> = Vec::with_capacity(64 + entries.len() * 48);
    let basic_cie_off = emit_cie_basic(&mut buf);
    let mut pers_cie_offs: Vec<Option<usize>> = Vec::with_capacity(personalities.len());
    for &pers_ptr in &personalities {
        if pers_ptr != 0 {
            pers_cie_offs.push(Some(emit_cie_personality(&mut buf, pers_ptr)));
        } else {
            pers_cie_offs.push(None);
        }
    }

    let mut fde_count = 0usize;
    for j in 0..entries.len() {
        let (func_off, enc) = entries[j];
        let next_off = entries.get(j + 1).map(|x| x.0).unwrap_or(end_func_off);
        let func_len = next_off.saturating_sub(func_off);
        let mode = enc & UNWIND_X86_64_MODE_MASK;
        if func_len == 0
            || (mode != UNWIND_X86_64_MODE_RBP_FRAME && mode != UNWIND_X86_64_MODE_STACK_IMMD)
        {
            continue;
        }

        let pers_idx = ((enc >> 28) & 0x3) as usize;
        let use_pers_cie = if pers_idx > 0 {
            pers_cie_offs.get(pers_idx - 1).copied().flatten()
        } else {
            None
        };
        let cie_off = use_pers_cie.unwrap_or(basic_cie_off);

        let fde_start = buf.len();
        buf.extend_from_slice(&0u32.to_le_bytes()); // length placeholder
        let cie_ptr = (fde_start + 4 - cie_off) as u32;
        buf.extend_from_slice(&cie_ptr.to_le_bytes());

        let pc_begin = text_base.wrapping_add(func_off as usize) as u64;
        buf.extend_from_slice(&pc_begin.to_le_bytes());
        buf.extend_from_slice(&(func_len as u64).to_le_bytes());

        if use_pers_cie.is_some() {
            let has_lsda = (enc & UNWIND_HAS_LSDA) != 0;
            let lsda_addr = if has_lsda {
                lsdas
                    .get(&func_off)
                    .map(|&lo| text_base.wrapping_add(lo as usize) as u64)
                    .unwrap_or(0)
            } else {
                0
            };
            push_uleb128(&mut buf, 8);
            buf.extend_from_slice(&lsda_addr.to_le_bytes());
        } else {
            push_uleb128(&mut buf, 0);
        }

        match mode {
            UNWIND_X86_64_MODE_RBP_FRAME => {
                // CFA = RBP + 16, saved RBP at CFA - 16
                buf.extend_from_slice(&[DW_CFA_DEF_CFA, 6, 16, DW_CFA_OFFSET_BASE | 6, 2]);
                let rbp_off = ((enc >> 16) & 0xff) as usize;
                for k in 0..5usize {
                    let reg_code = (enc >> (k * 3)) & 0x7;
                    if let Some(dwarf_reg) = apple_reg_to_dwarf(reg_code) {
                        if rbp_off >= k {
                            buf.push(DW_CFA_OFFSET_BASE | dwarf_reg);
                            push_uleb128(&mut buf, (2 + rbp_off - k) as u64);
                        }
                    }
                }
            }
            UNWIND_X86_64_MODE_STACK_IMMD => {
                let stack_size = (((enc >> 16) & 0xff) as u64) * 8;
                if stack_size > 0 {
                    buf.push(DW_CFA_DEF_CFA_OFFSET);
                    push_uleb128(&mut buf, stack_size);
                }
            }
            _ => {}
        }

        pad_align8_and_patch_len(&mut buf, fde_start);
        fde_count += 1;
    }

    if fde_count == 0 {
        return None;
    }

    // Zero length terminator
    buf.extend_from_slice(&0u32.to_le_bytes());
    Some(buf.into_boxed_slice())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_u32(v: &mut Vec<u8>, x: u32) {
        v.extend_from_slice(&x.to_le_bytes());
    }
    fn push_u16(v: &mut Vec<u8>, x: u16) {
        v.extend_from_slice(&x.to_le_bytes());
    }

    #[test]
    fn translates_compact_unwind_rbp_frame_and_lsda() {
        // Synthetic __unwind_info:
        //   common[0] = 0x5105_58d1 (mode=1 RBP_FRAME, pers=1, has_lsda=1, rbp_off=5, slots=RBX,R12,R13,R14,R15)
        //   personality[0] GOT off = 0x2000 -> resolved personality ptr 0xdead_beef_1234_5678
        //   index[0] = { func_off=0x1000, p2_off=68, lsda_off=60 }
        //   index[1] = { func_off=0x10a0, p2_off=0,  lsda_off=68 }
        let mut ui = Vec::new();
        // Header (28 bytes @ 0)
        push_u32(&mut ui, 1); // version
        push_u32(&mut ui, 28); // common_off
        push_u32(&mut ui, 1); // common_cnt
        push_u32(&mut ui, 32); // pers_off
        push_u32(&mut ui, 1); // pers_cnt
        push_u32(&mut ui, 36); // idx_off
        push_u32(&mut ui, 2); // idx_cnt
        assert_eq!(ui.len(), 28);

        push_u32(&mut ui, 0x5105_58d1); // @ 28: common[0]
        push_u32(&mut ui, 0x2000); // @ 32: pers[0] GOT off
        assert_eq!(ui.len(), 36);

        // Index (24 bytes @ 36..60)
        push_u32(&mut ui, 0x1000);
        push_u32(&mut ui, 68);
        push_u32(&mut ui, 60);
        push_u32(&mut ui, 0x10a0);
        push_u32(&mut ui, 0);
        push_u32(&mut ui, 68);
        assert_eq!(ui.len(), 60);

        // LSDA entry (8 bytes @ 60..68): func=0x1000 -> lsda=0x1800
        push_u32(&mut ui, 0x1000);
        push_u32(&mut ui, 0x1800);
        assert_eq!(ui.len(), 68);

        // Compressed second-level page @ 68: 12B header + 1 entry word
        push_u32(&mut ui, UNWIND_SECOND_LEVEL_COMPRESSED);
        push_u16(&mut ui, 12); // entryPageOffset
        push_u16(&mut ui, 1); // entryCount
        push_u16(&mut ui, 16); // encodingsPageOffset
        push_u16(&mut ui, 0); // encodingsCount
        // entry word: eidx=0 | rel_func_off=0
        push_u32(&mut ui, 0);

        let text_base = 0x4000_0000usize;
        let pers_fn = 0xdead_beef_1234_5678usize;
        let eh = build_eh_frame_from_unwind_info(&ui, text_base, |slot| {
            assert_eq!(slot, text_base + 0x2000);
            pers_fn
        })
        .expect("should build .eh_frame");

        // Verify terminator at end
        assert_eq!(&eh[eh.len() - 4..], &[0, 0, 0, 0]);

        // Walk CIE 0, CIE 1 (zPLR), FDE 0
        let len0 = u32::from_le_bytes(eh[0..4].try_into().unwrap()) as usize;
        assert_eq!(u32::from_le_bytes(eh[4..8].try_into().unwrap()), 0);
        assert!(eh[9..12] == *b"zR\0");

        let cie1_off = 4 + len0;
        let len1 = u32::from_le_bytes(eh[cie1_off..cie1_off + 4].try_into().unwrap()) as usize;
        assert_eq!(u32::from_le_bytes(eh[cie1_off + 4..cie1_off + 8].try_into().unwrap()), 0);
        assert!(eh[cie1_off + 9..cie1_off + 14] == *b"zPLR\0");

        let fde_off = cie1_off + 4 + len1;
        let fde_len = u32::from_le_bytes(eh[fde_off..fde_off + 4].try_into().unwrap()) as usize;
        let cie_ptr = u32::from_le_bytes(eh[fde_off + 4..fde_off + 8].try_into().unwrap()) as usize;
        assert_eq!(fde_off + 4 - cie_ptr, cie1_off);

        let pc_begin = u64::from_le_bytes(eh[fde_off + 8..fde_off + 16].try_into().unwrap());
        let pc_range = u64::from_le_bytes(eh[fde_off + 16..fde_off + 24].try_into().unwrap());
        assert_eq!(pc_begin, (text_base + 0x1000) as u64);
        assert_eq!(pc_range, 0xa0);

        // Aug len = 8, LSDA = text_base + 0x1800
        assert_eq!(eh[fde_off + 24], 8);
        let lsda_ptr = u64::from_le_bytes(eh[fde_off + 25..fde_off + 33].try_into().unwrap());
        assert_eq!(lsda_ptr, (text_base + 0x1800) as u64);

        // CFA ops: DEF_CFA(6, 16), OFFSET(6, 2), RBX(3)=7, R12(12)=6, R13(13)=5, R14(14)=4, R15(15)=3
        let cfi = &eh[fde_off + 33..fde_off + 4 + fde_len];
        let expected_prefix = [
            DW_CFA_DEF_CFA, 6, 16,
            DW_CFA_OFFSET_BASE | 6, 2,
            DW_CFA_OFFSET_BASE | 3, 7,
            DW_CFA_OFFSET_BASE | 12, 6,
            DW_CFA_OFFSET_BASE | 13, 5,
            DW_CFA_OFFSET_BASE | 14, 4,
            DW_CFA_OFFSET_BASE | 15, 3,
        ];
        assert!(cfi.starts_with(&expected_prefix));
    }
}
