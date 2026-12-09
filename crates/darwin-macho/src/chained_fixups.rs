//! Parser for modern macOS 12+ LC_DYLD_CHAINED_FIXUPS.

use crate::constants::*;
use crate::leb128::read_cstr;
use crate::MachOError;

#[derive(Debug, Clone)]
pub struct ChainedImport {
    pub lib_ordinal: i64,
    pub weak_import: bool,
    pub name: String,
    pub addend: i64,
}

#[derive(Debug, Clone)]
pub struct ChainedSegmentStarts {
    pub segment_index: usize,
    pub page_size: u16,
    pub pointer_format: u16,
    pub segment_offset: u64,
    pub max_valid_pointer: u32,
    /// Per-page start offsets (expanded from both single and `DYLD_CHAINED_PTR_START_MULTI` lists).
    pub page_starts: Vec<Vec<u16>>,
}

#[derive(Debug, Clone)]
pub struct ChainedFixups {
    pub fixups_version: u32,
    pub imports_format: u32,
    pub symbols_format: u32,
    pub imports: Vec<ChainedImport>,
    pub segments: Vec<ChainedSegmentStarts>,
}

fn read_u16_le(data: &[u8], off: usize) -> Result<u16, MachOError> {
    if off + 2 > data.len() {
        return Err(MachOError::UnexpectedEof("chained_fixups u16"));
    }
    Ok(u16::from_le_bytes(data[off..off + 2].try_into().unwrap()))
}

fn read_u32_le(data: &[u8], off: usize) -> Result<u32, MachOError> {
    if off + 4 > data.len() {
        return Err(MachOError::UnexpectedEof("chained_fixups u32"));
    }
    Ok(u32::from_le_bytes(data[off..off + 4].try_into().unwrap()))
}

fn read_i32_le(data: &[u8], off: usize) -> Result<i32, MachOError> {
    if off + 4 > data.len() {
        return Err(MachOError::UnexpectedEof("chained_fixups i32"));
    }
    Ok(i32::from_le_bytes(data[off..off + 4].try_into().unwrap()))
}

fn read_u64_le(data: &[u8], off: usize) -> Result<u64, MachOError> {
    if off + 8 > data.len() {
        return Err(MachOError::UnexpectedEof("chained_fixups u64"));
    }
    Ok(u64::from_le_bytes(data[off..off + 8].try_into().unwrap()))
}

fn read_i64_le(data: &[u8], off: usize) -> Result<i64, MachOError> {
    if off + 8 > data.len() {
        return Err(MachOError::UnexpectedEof("chained_fixups i64"));
    }
    Ok(i64::from_le_bytes(data[off..off + 8].try_into().unwrap()))
}

pub fn parse_chained_fixups(data: &[u8]) -> Result<ChainedFixups, MachOError> {
    if data.len() < 28 {
        return Err(MachOError::UnexpectedEof("dyld_chained_fixups_header"));
    }
    let fixups_version = read_u32_le(data, 0)?;
    let starts_offset = read_u32_le(data, 4)? as usize;
    let imports_offset = read_u32_le(data, 8)? as usize;
    let symbols_offset = read_u32_le(data, 12)? as usize;
    let imports_count = read_u32_le(data, 16)? as usize;
    let imports_format = read_u32_le(data, 20)?;
    let symbols_format = read_u32_le(data, 24)?;

    if symbols_offset > data.len() {
        return Err(MachOError::UnexpectedEof("chained symbols_offset"));
    }
    let symbols_pool = &data[symbols_offset..];

    // Parse imports
    let mut imports = Vec::with_capacity(imports_count);
    for i in 0..imports_count {
        match imports_format {
            DYLD_CHAINED_IMPORT => {
                let raw = read_u32_le(data, imports_offset + i * 4)?;
                let lib_ordinal = (raw & 0xff) as i8 as i64;
                let weak_import = ((raw >> 8) & 1) != 0;
                let name_offset = (raw >> 9) as usize;
                let mut cur = name_offset;
                let name = read_cstr(symbols_pool, &mut cur)?.to_string();
                imports.push(ChainedImport {
                    lib_ordinal,
                    weak_import,
                    name,
                    addend: 0,
                });
            }
            DYLD_CHAINED_IMPORT_ADDEND => {
                let raw = read_u32_le(data, imports_offset + i * 8)?;
                let addend = read_i32_le(data, imports_offset + i * 8 + 4)? as i64;
                let lib_ordinal = (raw & 0xff) as i8 as i64;
                let weak_import = ((raw >> 8) & 1) != 0;
                let name_offset = (raw >> 9) as usize;
                let mut cur = name_offset;
                let name = read_cstr(symbols_pool, &mut cur)?.to_string();
                imports.push(ChainedImport {
                    lib_ordinal,
                    weak_import,
                    name,
                    addend,
                });
            }
            DYLD_CHAINED_IMPORT_ADDEND64 => {
                let raw = read_u64_le(data, imports_offset + i * 16)?;
                let addend = read_i64_le(data, imports_offset + i * 16 + 8)?;
                let lib_ordinal = (raw & 0xffff) as i16 as i64;
                let weak_import = ((raw >> 16) & 1) != 0;
                let name_offset = ((raw >> 32) & 0xffff_ffff) as usize;
                let mut cur = name_offset;
                let name = read_cstr(symbols_pool, &mut cur)?.to_string();
                imports.push(ChainedImport {
                    lib_ordinal,
                    weak_import,
                    name,
                    addend,
                });
            }
            _ => return Err(MachOError::Malformed("unsupported chained imports_format")),
        }
    }

    // Parse starts_in_image
    let mut segments = Vec::new();
    if starts_offset > 0 && starts_offset + 4 <= data.len() {
        let seg_count = read_u32_le(data, starts_offset)? as usize;
        for seg_idx in 0..seg_count {
            let seg_info_rel = read_u32_le(data, starts_offset + 4 + seg_idx * 4)? as usize;
            if seg_info_rel == 0 {
                continue;
            }
            let base = starts_offset + seg_info_rel;
            let _size = read_u32_le(data, base)?;
            let page_size = read_u16_le(data, base + 4)?;
            let pointer_format = read_u16_le(data, base + 6)?;
            let segment_offset = read_u64_le(data, base + 8)?;
            let max_valid_pointer = read_u32_le(data, base + 16)?;
            let page_count = read_u16_le(data, base + 20)? as usize;
            let page_starts_base = base + 22;
            let mut page_starts = Vec::with_capacity(page_count);
            for p in 0..page_count {
                let val = read_u16_le(data, page_starts_base + p * 2)?;
                if val == DYLD_CHAINED_PTR_START_NONE {
                    page_starts.push(Vec::new());
                } else if (val & DYLD_CHAINED_PTR_START_MULTI) != 0 {
                    // Multi-chain overflow list indexed in u16 entries starting at `page_starts_base`
                    let mut list = Vec::new();
                    let mut idx = (val & !DYLD_CHAINED_PTR_START_MULTI) as usize;
                    loop {
                        let entry = read_u16_le(data, page_starts_base + idx * 2)?;
                        let is_last = (entry & 0x8000) != 0;
                        list.push(entry & 0x7fff);
                        if is_last {
                            break;
                        }
                        idx += 1;
                    }
                    page_starts.push(list);
                } else {
                    page_starts.push(vec![val]);
                }
            }
            segments.push(ChainedSegmentStarts {
                segment_index: seg_idx,
                page_size,
                pointer_format,
                segment_offset,
                max_valid_pointer,
                page_starts,
            });
        }
    }

    Ok(ChainedFixups {
        fixups_version,
        imports_format,
        symbols_format,
        imports,
        segments,
    })
}
