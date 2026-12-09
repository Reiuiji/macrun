//! Dyld rebase, bind, lazy-bind, weak-bind opcode parsers and export trie walker.

use crate::constants::*;
use crate::leb128::{read_cstr, read_sleb128, read_uleb128};
use crate::MachOError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RebaseEntry {
    pub segment_index: usize,
    pub segment_offset: u64,
    pub kind: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BindEntry {
    pub segment_index: usize,
    pub segment_offset: u64,
    pub dylib_ordinal: i64,
    pub symbol_name: String,
    pub symbol_flags: u8,
    pub bind_type: u8,
    pub addend: i64,
    pub is_weak: bool,
    pub is_lazy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportedSymbol {
    pub name: String,
    pub flags: u64,
    pub address: u64,
    pub reexport_dylib_ordinal: Option<u64>,
    pub reexport_name: Option<String>,
}

pub fn parse_rebase_opcodes(data: &[u8]) -> Result<Vec<RebaseEntry>, MachOError> {
    let mut entries = Vec::new();
    let mut cursor = 0usize;
    let mut seg_index = 0usize;
    let mut seg_offset = 0u64;
    let mut kind = REBASE_TYPE_POINTER;

    while cursor < data.len() {
        let byte = data[cursor];
        cursor += 1;
        let opcode = byte & REBASE_OPCODE_MASK;
        let imm = byte & REBASE_IMMEDIATE_MASK;

        match opcode {
            REBASE_OPCODE_DONE => break,
            REBASE_OPCODE_SET_TYPE_IMM => {
                kind = imm;
            }
            REBASE_OPCODE_SET_SEGMENT_AND_OFFSET_ULEB => {
                seg_index = imm as usize;
                seg_offset = read_uleb128(data, &mut cursor)?;
            }
            REBASE_OPCODE_ADD_ADDR_ULEB => {
                let delta = read_uleb128(data, &mut cursor)?;
                seg_offset = seg_offset.wrapping_add(delta);
            }
            REBASE_OPCODE_ADD_ADDR_IMM_SCALED => {
                seg_offset = seg_offset.wrapping_add((imm as u64) * 8);
            }
            REBASE_OPCODE_DO_REBASE_IMM_TIMES => {
                for _ in 0..imm {
                    entries.push(RebaseEntry {
                        segment_index: seg_index,
                        segment_offset: seg_offset,
                        kind,
                    });
                    seg_offset = seg_offset.wrapping_add(8);
                }
            }
            REBASE_OPCODE_DO_REBASE_ULEB_TIMES => {
                let count = read_uleb128(data, &mut cursor)?;
                for _ in 0..count {
                    entries.push(RebaseEntry {
                        segment_index: seg_index,
                        segment_offset: seg_offset,
                        kind,
                    });
                    seg_offset = seg_offset.wrapping_add(8);
                }
            }
            REBASE_OPCODE_DO_REBASE_ADD_ADDR_ULEB => {
                entries.push(RebaseEntry {
                    segment_index: seg_index,
                    segment_offset: seg_offset,
                    kind,
                });
                let delta = read_uleb128(data, &mut cursor)?;
                seg_offset = seg_offset.wrapping_add(8).wrapping_add(delta);
            }
            REBASE_OPCODE_DO_REBASE_ULEB_TIMES_SKIPPING_ULEB => {
                let count = read_uleb128(data, &mut cursor)?;
                let skip = read_uleb128(data, &mut cursor)?;
                for _ in 0..count {
                    entries.push(RebaseEntry {
                        segment_index: seg_index,
                        segment_offset: seg_offset,
                        kind,
                    });
                    seg_offset = seg_offset.wrapping_add(8).wrapping_add(skip);
                }
            }
            _ => return Err(MachOError::Malformed("unknown rebase opcode")),
        }
    }
    Ok(entries)
}

pub fn parse_bind_opcodes(
    data: &[u8],
    is_weak: bool,
    is_lazy: bool,
) -> Result<Vec<BindEntry>, MachOError> {
    let mut entries = Vec::new();
    let mut cursor = 0usize;
    let mut seg_index = 0usize;
    let mut seg_offset = 0u64;
    let mut dylib_ordinal: i64 = 0;
    let mut symbol_name = String::new();
    let mut symbol_flags = 0u8;
    let mut bind_type = BIND_TYPE_POINTER;
    let mut addend = 0i64;

    while cursor < data.len() {
        let byte = data[cursor];
        cursor += 1;
        let opcode = byte & BIND_OPCODE_MASK;
        let imm = byte & BIND_IMMEDIATE_MASK;

        match opcode {
            BIND_OPCODE_DONE => {
                if !is_lazy {
                    break;
                }
                // Lazy bind stream has multiple DONE-terminated sub-streams.
            }
            BIND_OPCODE_SET_DYLIB_ORDINAL_IMM => {
                dylib_ordinal = imm as i64;
            }
            BIND_OPCODE_SET_DYLIB_ORDINAL_ULEB => {
                dylib_ordinal = read_uleb128(data, &mut cursor)? as i64;
            }
            BIND_OPCODE_SET_DYLIB_SPECIAL_IMM => {
                dylib_ordinal = if imm == 0 {
                    0
                } else {
                    (imm | 0xf0) as i8 as i64
                };
            }
            BIND_OPCODE_SET_SYMBOL_TRAILING_FLAGS_IMM => {
                symbol_flags = imm;
                symbol_name = read_cstr(data, &mut cursor)?.to_string();
            }
            BIND_OPCODE_SET_TYPE_IMM => {
                bind_type = imm;
            }
            BIND_OPCODE_SET_ADDEND_SLEB => {
                addend = read_sleb128(data, &mut cursor)?;
            }
            BIND_OPCODE_SET_SEGMENT_AND_OFFSET_ULEB => {
                seg_index = imm as usize;
                seg_offset = read_uleb128(data, &mut cursor)?;
            }
            BIND_OPCODE_ADD_ADDR_ULEB => {
                let delta = read_uleb128(data, &mut cursor)?;
                seg_offset = seg_offset.wrapping_add(delta);
            }
            BIND_OPCODE_DO_BIND => {
                entries.push(BindEntry {
                    segment_index: seg_index,
                    segment_offset: seg_offset,
                    dylib_ordinal,
                    symbol_name: symbol_name.clone(),
                    symbol_flags,
                    bind_type,
                    addend,
                    is_weak,
                    is_lazy,
                });
                seg_offset = seg_offset.wrapping_add(8);
            }
            BIND_OPCODE_DO_BIND_ADD_ADDR_ULEB => {
                entries.push(BindEntry {
                    segment_index: seg_index,
                    segment_offset: seg_offset,
                    dylib_ordinal,
                    symbol_name: symbol_name.clone(),
                    symbol_flags,
                    bind_type,
                    addend,
                    is_weak,
                    is_lazy,
                });
                let delta = read_uleb128(data, &mut cursor)?;
                seg_offset = seg_offset.wrapping_add(8).wrapping_add(delta);
            }
            BIND_OPCODE_DO_BIND_ADD_ADDR_IMM_SCALED => {
                entries.push(BindEntry {
                    segment_index: seg_index,
                    segment_offset: seg_offset,
                    dylib_ordinal,
                    symbol_name: symbol_name.clone(),
                    symbol_flags,
                    bind_type,
                    addend,
                    is_weak,
                    is_lazy,
                });
                seg_offset = seg_offset.wrapping_add(8).wrapping_add((imm as u64) * 8);
            }
            BIND_OPCODE_DO_BIND_ULEB_TIMES_SKIPPING_ULEB => {
                let count = read_uleb128(data, &mut cursor)?;
                let skip = read_uleb128(data, &mut cursor)?;
                for _ in 0..count {
                    entries.push(BindEntry {
                        segment_index: seg_index,
                        segment_offset: seg_offset,
                        dylib_ordinal,
                        symbol_name: symbol_name.clone(),
                        symbol_flags,
                        bind_type,
                        addend,
                        is_weak,
                        is_lazy,
                    });
                    seg_offset = seg_offset.wrapping_add(8).wrapping_add(skip);
                }
            }
            BIND_OPCODE_THREADED => {
                // Sub-opcodes 0 (set table size) and 1 (apply). Skip count if sub-opcode 0.
                if imm == 0 {
                    let _table_size = read_uleb128(data, &mut cursor)?;
                }
            }
            _ => return Err(MachOError::Malformed("unknown bind opcode")),
        }
    }
    Ok(entries)
}

pub fn parse_export_trie(data: &[u8]) -> Result<Vec<ExportedSymbol>, MachOError> {
    let mut results = Vec::new();
    if data.is_empty() {
        return Ok(results);
    }
    walk_export_node(data, 0, String::new(), &mut results, 0)?;
    Ok(results)
}

fn walk_export_node(
    data: &[u8],
    offset: usize,
    prefix: String,
    out: &mut Vec<ExportedSymbol>,
    depth: usize,
) -> Result<(), MachOError> {
    if depth > 256 || offset >= data.len() {
        return Err(MachOError::Malformed("export trie overflow or cycle"));
    }
    let mut cursor = offset;
    let terminal_size = read_uleb128(data, &mut cursor)? as usize;
    let children_start = cursor
        .checked_add(terminal_size)
        .ok_or(MachOError::Malformed("export trie terminal overflow"))?;
    if children_start > data.len() {
        return Err(MachOError::UnexpectedEof("export trie terminal"));
    }

    if terminal_size > 0 {
        let mut tcur = cursor;
        let flags = read_uleb128(data, &mut tcur)?;
        if (flags & EXPORT_SYMBOL_FLAGS_REEXPORT) != 0 {
            let ordinal = read_uleb128(data, &mut tcur)?;
            let imported_name = read_cstr(data, &mut tcur)?;
            let reexport_name = if imported_name.is_empty() {
                prefix.clone()
            } else {
                imported_name.to_string()
            };
            out.push(ExportedSymbol {
                name: prefix.clone(),
                flags,
                address: 0,
                reexport_dylib_ordinal: Some(ordinal),
                reexport_name: Some(reexport_name),
            });
        } else {
            let address = read_uleb128(data, &mut tcur)?;
            if (flags & EXPORT_SYMBOL_FLAGS_STUB_AND_RESOLVER) != 0 {
                let _resolver = read_uleb128(data, &mut tcur)?;
            }
            out.push(ExportedSymbol {
                name: prefix.clone(),
                flags,
                address,
                reexport_dylib_ordinal: None,
                reexport_name: None,
            });
        }
    }

    cursor = children_start;
    if cursor >= data.len() {
        return Ok(());
    }
    let child_count = data[cursor];
    cursor += 1;
    for _ in 0..child_count {
        let edge = read_cstr(data, &mut cursor)?;
        let child_off = read_uleb128(data, &mut cursor)? as usize;
        let mut child_prefix = prefix.clone();
        child_prefix.push_str(edge);
        walk_export_node(data, child_off, child_prefix, out, depth + 1)?;
    }
    Ok(())
}
