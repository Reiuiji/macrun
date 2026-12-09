//! LEB128 decoders used by dyld opcodes and export tries.

use crate::MachOError;

pub fn read_uleb128(data: &[u8], cursor: &mut usize) -> Result<u64, MachOError> {
    let mut result: u64 = 0;
    let mut shift: u32 = 0;
    loop {
        if *cursor >= data.len() {
            return Err(MachOError::UnexpectedEof("uleb128"));
        }
        let byte = data[*cursor];
        *cursor += 1;
        if shift >= 64 {
            return Err(MachOError::Malformed("uleb128 overflow"));
        }
        result |= ((byte & 0x7f) as u64) << shift;
        if (byte & 0x80) == 0 {
            return Ok(result);
        }
        shift += 7;
    }
}

pub fn read_sleb128(data: &[u8], cursor: &mut usize) -> Result<i64, MachOError> {
    let mut result: i64 = 0;
    let mut shift: u32 = 0;
    let mut byte: u8;
    loop {
        if *cursor >= data.len() {
            return Err(MachOError::UnexpectedEof("sleb128"));
        }
        byte = data[*cursor];
        *cursor += 1;
        if shift >= 64 {
            return Err(MachOError::Malformed("sleb128 overflow"));
        }
        result |= ((byte & 0x7f) as i64) << shift;
        shift += 7;
        if (byte & 0x80) == 0 {
            break;
        }
    }
    if shift < 64 && (byte & 0x40) != 0 {
        result |= !0i64 << shift;
    }
    Ok(result)
}

pub fn read_cstr<'a>(data: &'a [u8], cursor: &mut usize) -> Result<&'a str, MachOError> {
    let start = *cursor;
    while *cursor < data.len() && data[*cursor] != 0 {
        *cursor += 1;
    }
    if *cursor >= data.len() {
        return Err(MachOError::UnexpectedEof("c-string"));
    }
    let s = std::str::from_utf8(&data[start..*cursor])
        .map_err(|_| MachOError::Malformed("invalid utf-8 in symbol/string"))?;
    *cursor += 1; // consume NUL
    Ok(s)
}
