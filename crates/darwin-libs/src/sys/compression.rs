//! Real Apple `libcompression.dylib` (`<compression.h>`) implementation.
//!
//! Supports `COMPRESSION_LZFSE` (Apple `bvxn` LZVN encoder + full `lzfse::decompress`),
//! `COMPRESSION_LZ4` / `COMPRESSION_LZ4_RAW` (`liblz4.so.1` with Apple `bv41`/`bv4$` framing),
//! `COMPRESSION_ZLIB` (`libz.so.1` raw deflate/inflate `windowBits = -15`), and
//! `COMPRESSION_LZMA` (`liblzma.so.5` XZ container encode/decode), plus streaming
//! `compression_stream_init` / `compression_stream_process` / `compression_stream_destroy`.

use std::collections::HashMap;
use std::ffi::{CStr, c_int, c_uint, c_ulong, c_void};
use std::sync::OnceLock;

use crate::sys::lzfse;

pub const COMPRESSION_LZ4: u32 = 0x100;
pub const COMPRESSION_LZ4_RAW: u32 = 0x101;
pub const COMPRESSION_ZLIB: u32 = 0x205;
pub const COMPRESSION_LZMA: u32 = 0x306;
pub const COMPRESSION_LZFSE: u32 = 0x801;

pub const COMPRESSION_STREAM_ENCODE: u32 = 0;
pub const COMPRESSION_STREAM_DECODE: u32 = 1;

pub const COMPRESSION_STREAM_FINALIZE: i32 = 1;

pub const COMPRESSION_STATUS_OK: i32 = 0;
pub const COMPRESSION_STATUS_ERROR: i32 = -1;
pub const COMPRESSION_STATUS_END: i32 = 1;

#[repr(C)]
pub struct CompressionStream {
    pub dst_ptr: *mut u8,
    pub dst_size: usize,
    pub src_ptr: *const u8,
    pub src_size: usize,
    pub state: *mut c_void,
}

struct StreamState {
    operation: u32,
    algorithm: u32,
    in_buf: Vec<u8>,
    out_buf: Vec<u8>,
    out_pos: usize,
    finalized: bool,
}

unsafe extern "C" {
    fn dlopen(filename: *const core::ffi::c_char, flags: c_int) -> *mut c_void;
    fn dlsym(handle: *mut c_void, symbol: *const core::ffi::c_char) -> *mut c_void;
}

fn dlopen_any(names: &[&CStr]) -> *mut c_void {
    const RTLD_LAZY: c_int = 1;
    const RTLD_LOCAL: c_int = 0;
    for name in names {
        let h = unsafe { dlopen(name.as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
        if !h.is_null() {
            return h;
        }
    }
    core::ptr::null_mut()
}

// ============================================================================
// LZVN Encoder (for Apple LZFSE `bvxn` blocks — decodable by both Apple & lzfse.rs)
// ============================================================================

fn emit_lzvn_literals(out: &mut Vec<u8>, lits: &[u8]) {
    let mut pos = 0usize;
    while pos < lits.len() {
        let rem = lits.len() - pos;
        if rem <= 15 {
            // sml_l: 1110LLLL (1..15 literals)
            out.push(0xE0 | (rem as u8));
            out.extend_from_slice(&lits[pos..pos + rem]);
            pos += rem;
        } else {
            // lrg_l: 11100000, (len - 16) as u8 (max 271 bytes per op)
            let chunk = rem.min(271);
            out.push(0xE0);
            out.push((chunk - 16) as u8);
            out.extend_from_slice(&lits[pos..pos + chunk]);
            pos += chunk;
        }
    }
}

fn encode_lzfse_bvxn(src: &[u8]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(src.len() + 32);
    let mut hash_table = [u32::MAX; 4096];
    let mut lit_start = 0usize;
    let mut pos = 0usize;

    while pos + 4 <= src.len() {
        let h = ((u32::from_le_bytes([src[pos], src[pos + 1], src[pos + 2], src[pos + 3]])
            .wrapping_mul(2654435761))
            >> 20) as usize
            & 4095;
        let prev = hash_table[h] as usize;
        hash_table[h] = pos as u32;

        if prev != u32::MAX as usize && pos > prev && pos - prev <= 65535 && src[prev..prev + 3] == src[pos..pos + 3] {
            let mut mlen = 3usize;
            let max_m = (src.len() - pos).min(271);
            while mlen < max_m && src[prev + mlen] == src[pos + mlen] {
                mlen += 1;
            }
            let dist = pos - prev;

            // Emit all pending literals before match, then emit lrg_d with L=0 and odd M in {3,5,7,9}
            // so `op = ((M-3) << 3) | 0x07` is in {0x07, 0x17, 0x27, 0x37} (lo4 == 0x07 always).
            if pos > lit_start {
                emit_lzvn_literals(&mut payload, &src[lit_start..pos]);
            }

            let m_emit = if mlen >= 9 {
                9
            } else if mlen >= 7 {
                7
            } else if mlen >= 5 {
                5
            } else {
                3
            };
            let op = (((m_emit - 3) as u8) << 3) | 0x07;
            payload.push(op);
            payload.extend_from_slice(&(dist as u16).to_le_bytes());

            pos += m_emit;
            lit_start = pos;
        } else {
            pos += 1;
        }
    }

    if lit_start < src.len() {
        emit_lzvn_literals(&mut payload, &src[lit_start..]);
    }
    // LZVN EOS opcode (0x06)
    payload.push(0x06);

    let mut out = Vec::with_capacity(payload.len() + 20);
    if payload.len() < src.len() {
        out.extend_from_slice(b"bvxn");
        out.extend_from_slice(&(src.len() as u32).to_le_bytes());
        out.extend_from_slice(&(payload.len() as u32).to_le_bytes());
        out.extend_from_slice(&payload);
    } else {
        out.extend_from_slice(b"bvx-");
        out.extend_from_slice(&(src.len() as u32).to_le_bytes());
        out.extend_from_slice(src);
    }
    out.extend_from_slice(b"bvx$");
    out
}

// ============================================================================
// Host liblz4.so.1 bridge
// ============================================================================

struct Lz4Fns {
    compress_default: unsafe extern "C" fn(*const u8, *mut u8, c_int, c_int) -> c_int,
    decompress_safe: unsafe extern "C" fn(*const u8, *mut u8, c_int, c_int) -> c_int,
    compress_bound: unsafe extern "C" fn(c_int) -> c_int,
}

static LZ4_FNS: OnceLock<Option<Lz4Fns>> = OnceLock::new();

fn lz4_fns() -> Option<&'static Lz4Fns> {
    LZ4_FNS
        .get_or_init(|| {
            let h = dlopen_any(&[c"liblz4.so.1", c"liblz4.so"]);
            if h.is_null() {
                return None;
            }
            unsafe {
                let c = dlsym(h, c"LZ4_compress_default".as_ptr());
                let d = dlsym(h, c"LZ4_decompress_safe".as_ptr());
                let b = dlsym(h, c"LZ4_compressBound".as_ptr());
                if c.is_null() || d.is_null() || b.is_null() {
                    return None;
                }
                Some(Lz4Fns {
                    compress_default: core::mem::transmute(c),
                    decompress_safe: core::mem::transmute(d),
                    compress_bound: core::mem::transmute(b),
                })
            }
        })
        .as_ref()
}

fn encode_lz4(src: &[u8], raw: bool) -> Option<Vec<u8>> {
    let fns = lz4_fns()?;
    let bound = unsafe { (fns.compress_bound)(src.len() as c_int) }.max(0) as usize;
    let mut comp = vec![0u8; bound];
    let n = unsafe {
        (fns.compress_default)(
            src.as_ptr(),
            comp.as_mut_ptr(),
            src.len() as c_int,
            bound as c_int,
        )
    };
    if n <= 0 {
        return None;
    }
    comp.truncate(n as usize);
    if raw {
        return Some(comp);
    }
    let mut out = Vec::with_capacity(comp.len() + 16);
    out.extend_from_slice(b"bv41");
    out.extend_from_slice(&(src.len() as u32).to_le_bytes());
    out.extend_from_slice(&(comp.len() as u32).to_le_bytes());
    out.extend_from_slice(&comp);
    out.extend_from_slice(b"bv4$");
    Some(out)
}

fn decode_lz4(src: &[u8], dst_cap: usize, raw: bool) -> Option<Vec<u8>> {
    let fns = lz4_fns()?;
    if !raw && src.len() >= 12 && &src[0..4] == b"bv41" {
        let mut out = Vec::new();
        let mut pos = 0usize;
        while pos + 4 <= src.len() {
            match &src[pos..pos + 4] {
                b"bv4$" => break,
                b"bv41" => {
                    if pos + 12 > src.len() {
                        return None;
                    }
                    let raw_len = u32::from_le_bytes(src[pos + 4..pos + 8].try_into().ok()?) as usize;
                    let cmp_len = u32::from_le_bytes(src[pos + 8..pos + 12].try_into().ok()?) as usize;
                    let block = src.get(pos + 12..pos + 12 + cmp_len)?;
                    let start = out.len();
                    out.resize(start + raw_len, 0);
                    let n = unsafe {
                        (fns.decompress_safe)(
                            block.as_ptr(),
                            out[start..].as_mut_ptr(),
                            cmp_len as c_int,
                            raw_len as c_int,
                        )
                    };
                    if n < 0 {
                        return None;
                    }
                    out.truncate(start + n as usize);
                    pos += 12 + cmp_len;
                }
                b"bv4-" => {
                    if pos + 8 > src.len() {
                        return None;
                    }
                    let raw_len = u32::from_le_bytes(src[pos + 4..pos + 8].try_into().ok()?) as usize;
                    let block = src.get(pos + 8..pos + 8 + raw_len)?;
                    out.extend_from_slice(block);
                    pos += 8 + raw_len;
                }
                _ => return None,
            }
        }
        return Some(out);
    }
    let mut out = vec![0u8; dst_cap];
    let n = unsafe {
        (fns.decompress_safe)(
            src.as_ptr(),
            out.as_mut_ptr(),
            src.len() as c_int,
            dst_cap as c_int,
        )
    };
    if n < 0 {
        return None;
    }
    out.truncate(n as usize);
    Some(out)
}

// ============================================================================
// Host libz.so.1 bridge (raw deflate / inflate, windowBits = -15)
// ============================================================================

#[repr(C)]
struct ZStream {
    next_in: *const u8,
    avail_in: c_uint,
    total_in: c_ulong,
    next_out: *mut u8,
    avail_out: c_uint,
    total_out: c_ulong,
    msg: *const core::ffi::c_char,
    state: *mut c_void,
    zalloc: *mut c_void,
    zfree: *mut c_void,
    opaque: *mut c_void,
    data_type: c_int,
    adler: c_ulong,
    reserved: c_ulong,
}

struct ZlibFns {
    deflate_init2: unsafe extern "C" fn(*mut ZStream, c_int, c_int, c_int, c_int, c_int, *const core::ffi::c_char, c_int) -> c_int,
    deflate: unsafe extern "C" fn(*mut ZStream, c_int) -> c_int,
    deflate_end: unsafe extern "C" fn(*mut ZStream) -> c_int,
    inflate_init2: unsafe extern "C" fn(*mut ZStream, c_int, *const core::ffi::c_char, c_int) -> c_int,
    inflate: unsafe extern "C" fn(*mut ZStream, c_int) -> c_int,
    inflate_end: unsafe extern "C" fn(*mut ZStream) -> c_int,
    zlib_version: unsafe extern "C" fn() -> *const core::ffi::c_char,
}

static ZLIB_FNS: OnceLock<Option<ZlibFns>> = OnceLock::new();

fn zlib_fns() -> Option<&'static ZlibFns> {
    ZLIB_FNS
        .get_or_init(|| {
            let h = dlopen_any(&[c"libz.so.1", c"libz.so"]);
            if h.is_null() {
                return None;
            }
            unsafe {
                let di = dlsym(h, c"deflateInit2_".as_ptr());
                let d = dlsym(h, c"deflate".as_ptr());
                let de = dlsym(h, c"deflateEnd".as_ptr());
                let ii = dlsym(h, c"inflateInit2_".as_ptr());
                let i = dlsym(h, c"inflate".as_ptr());
                let ie = dlsym(h, c"inflateEnd".as_ptr());
                let zv = dlsym(h, c"zlibVersion".as_ptr());
                if di.is_null() || d.is_null() || de.is_null() || ii.is_null() || i.is_null() || ie.is_null() || zv.is_null() {
                    return None;
                }
                Some(ZlibFns {
                    deflate_init2: core::mem::transmute(di),
                    deflate: core::mem::transmute(d),
                    deflate_end: core::mem::transmute(de),
                    inflate_init2: core::mem::transmute(ii),
                    inflate: core::mem::transmute(i),
                    inflate_end: core::mem::transmute(ie),
                    zlib_version: core::mem::transmute(zv),
                })
            }
        })
        .as_ref()
}

fn encode_zlib_raw(src: &[u8]) -> Option<Vec<u8>> {
    let fns = zlib_fns()?;
    let mut zs: ZStream = unsafe { core::mem::zeroed() };
    let ver = unsafe { (fns.zlib_version)() };
    if unsafe { (fns.deflate_init2)(&mut zs, 5, 8, -15, 8, 0, ver, core::mem::size_of::<ZStream>() as c_int) } != 0 {
        return None;
    }
    let mut out = vec![0u8; src.len() + 64];
    zs.next_in = src.as_ptr();
    zs.avail_in = src.len() as c_uint;
    zs.next_out = out.as_mut_ptr();
    zs.avail_out = out.len() as c_uint;
    let rc = unsafe { (fns.deflate)(&mut zs, 4 /* Z_FINISH */) };
    let written = zs.total_out as usize;
    unsafe { (fns.deflate_end)(&mut zs) };
    if rc != 1 /* Z_STREAM_END */ {
        return None;
    }
    out.truncate(written);
    Some(out)
}

fn decode_zlib_raw(src: &[u8], dst_cap: usize) -> Option<Vec<u8>> {
    let fns = zlib_fns()?;
    let mut zs: ZStream = unsafe { core::mem::zeroed() };
    let ver = unsafe { (fns.zlib_version)() };
    if unsafe { (fns.inflate_init2)(&mut zs, -15, ver, core::mem::size_of::<ZStream>() as c_int) } != 0 {
        return None;
    }
    let mut out = vec![0u8; dst_cap.max(src.len() * 4).max(64)];
    zs.next_in = src.as_ptr();
    zs.avail_in = src.len() as c_uint;
    zs.next_out = out.as_mut_ptr();
    zs.avail_out = out.len() as c_uint;
    let rc = unsafe { (fns.inflate)(&mut zs, 4 /* Z_FINISH */) };
    let written = zs.total_out as usize;
    unsafe { (fns.inflate_end)(&mut zs) };
    if rc != 1 /* Z_STREAM_END */ && rc != 0 /* Z_OK */ {
        return None;
    }
    out.truncate(written);
    Some(out)
}

// ============================================================================
// Host liblzma.so.5 bridge (XZ format)
// ============================================================================

struct LzmaFns {
    easy_buffer_encode: unsafe extern "C" fn(
        u32,           // preset
        u32,           // check (LZMA_CHECK_CRC64 = 4)
        *const c_void, // allocator
        *const u8,     // in
        usize,         // in_size
        *mut u8,       // out
        *mut usize,    // out_pos
        usize,         // out_size
    ) -> u32,
    stream_buffer_decode: unsafe extern "C" fn(
        *mut u64,      // memlimit
        u32,           // flags
        *const c_void, // allocator
        *const u8,     // in
        *mut usize,    // in_pos
        usize,         // in_size
        *mut u8,       // out
        *mut usize,    // out_pos
        usize,         // out_size
    ) -> u32,
}

static LZMA_FNS: OnceLock<Option<LzmaFns>> = OnceLock::new();

fn lzma_fns() -> Option<&'static LzmaFns> {
    LZMA_FNS
        .get_or_init(|| {
            let h = dlopen_any(&[c"liblzma.so.5", c"liblzma.so"]);
            if h.is_null() {
                return None;
            }
            unsafe {
                let enc = dlsym(h, c"lzma_easy_buffer_encode".as_ptr());
                let dec = dlsym(h, c"lzma_stream_buffer_decode".as_ptr());
                if enc.is_null() || dec.is_null() {
                    return None;
                }
                Some(LzmaFns {
                    easy_buffer_encode: core::mem::transmute(enc),
                    stream_buffer_decode: core::mem::transmute(dec),
                })
            }
        })
        .as_ref()
}

fn encode_lzma(src: &[u8]) -> Option<Vec<u8>> {
    let fns = lzma_fns()?;
    let mut out = vec![0u8; src.len() + 1024];
    let mut out_pos = 0usize;
    let rc = unsafe {
        (fns.easy_buffer_encode)(
            6,
            4, // LZMA_CHECK_CRC64
            core::ptr::null(),
            src.as_ptr(),
            src.len(),
            out.as_mut_ptr(),
            &mut out_pos,
            out.len(),
        )
    };
    if rc != 0 {
        return None;
    }
    out.truncate(out_pos);
    Some(out)
}

fn decode_lzma(src: &[u8], dst_cap: usize) -> Option<Vec<u8>> {
    let fns = lzma_fns()?;
    let mut memlimit = u64::MAX;
    let mut in_pos = 0usize;
    let mut out_pos = 0usize;
    let mut out = vec![0u8; dst_cap.max(64)];
    let rc = unsafe {
        (fns.stream_buffer_decode)(
            &mut memlimit,
            0,
            core::ptr::null(),
            src.as_ptr(),
            &mut in_pos,
            src.len(),
            out.as_mut_ptr(),
            &mut out_pos,
            out.len(),
        )
    };
    if rc != 0 {
        return None;
    }
    out.truncate(out_pos);
    Some(out)
}

// ============================================================================
// Unified encode / decode helpers + C ABI entrypoints
// ============================================================================

fn encode_all(algorithm: u32, src: &[u8]) -> Option<Vec<u8>> {
    match algorithm {
        COMPRESSION_LZFSE => Some(encode_lzfse_bvxn(src)),
        COMPRESSION_LZ4 => encode_lz4(src, false),
        COMPRESSION_LZ4_RAW => encode_lz4(src, true),
        COMPRESSION_ZLIB => encode_zlib_raw(src),
        COMPRESSION_LZMA => encode_lzma(src),
        _ => None,
    }
}

fn decode_all(algorithm: u32, src: &[u8], dst_cap: usize) -> Option<Vec<u8>> {
    match algorithm {
        COMPRESSION_LZFSE => lzfse::decompress(src, dst_cap.max(src.len() * 8).max(4096)),
        COMPRESSION_LZ4 => decode_lz4(src, dst_cap, false),
        COMPRESSION_LZ4_RAW => decode_lz4(src, dst_cap, true),
        COMPRESSION_ZLIB => decode_zlib_raw(src, dst_cap),
        COMPRESSION_LZMA => decode_lzma(src, dst_cap),
        _ => None,
    }
}

pub extern "C" fn darwin_compression_encode_buffer(
    dst_buffer: *mut u8,
    dst_size: usize,
    src_buffer: *const u8,
    src_size: usize,
    _scratch_buffer: *mut c_void,
    algorithm: u32,
) -> usize {
    if dst_buffer.is_null() || (src_buffer.is_null() && src_size > 0) {
        return 0;
    }
    let src = if src_size == 0 {
        &[]
    } else {
        unsafe { core::slice::from_raw_parts(src_buffer, src_size) }
    };
    let Some(encoded) = encode_all(algorithm, src) else {
        return 0;
    };
    if encoded.len() > dst_size {
        return 0;
    }
    unsafe {
        core::ptr::copy_nonoverlapping(encoded.as_ptr(), dst_buffer, encoded.len());
    }
    encoded.len()
}

pub extern "C" fn darwin_compression_decode_buffer(
    dst_buffer: *mut u8,
    dst_size: usize,
    src_buffer: *const u8,
    src_size: usize,
    _scratch_buffer: *mut c_void,
    algorithm: u32,
) -> usize {
    if dst_buffer.is_null() || src_buffer.is_null() || src_size == 0 {
        return 0;
    }
    let src = unsafe { core::slice::from_raw_parts(src_buffer, src_size) };
    let Some(decoded) = decode_all(algorithm, src, dst_size) else {
        return 0;
    };
    let n = decoded.len().min(dst_size);
    unsafe {
        core::ptr::copy_nonoverlapping(decoded.as_ptr(), dst_buffer, n);
    }
    n
}

pub extern "C" fn darwin_compression_scratch_size(_algorithm: u32) -> usize {
    65536
}

pub extern "C" fn darwin_compression_stream_init(
    stream: *mut CompressionStream,
    operation: u32,
    algorithm: u32,
) -> i32 {
    if stream.is_null() {
        return COMPRESSION_STATUS_ERROR;
    }
    let st = Box::new(StreamState {
        operation,
        algorithm,
        in_buf: Vec::new(),
        out_buf: Vec::new(),
        out_pos: 0,
        finalized: false,
    });
    unsafe {
        (*stream).dst_ptr = core::ptr::null_mut();
        (*stream).dst_size = 0;
        (*stream).src_ptr = core::ptr::null();
        (*stream).src_size = 0;
        (*stream).state = Box::into_raw(st) as *mut c_void;
    }
    COMPRESSION_STATUS_OK
}

pub extern "C" fn darwin_compression_stream_process(
    stream: *mut CompressionStream,
    flags: i32,
) -> i32 {
    if stream.is_null() {
        return COMPRESSION_STATUS_ERROR;
    }
    let s = unsafe { &mut *stream };
    if s.state.is_null() {
        return COMPRESSION_STATUS_ERROR;
    }
    let st = unsafe { &mut *(s.state as *mut StreamState) };

    if !s.src_ptr.is_null() && s.src_size > 0 {
        let slice = unsafe { core::slice::from_raw_parts(s.src_ptr, s.src_size) };
        st.in_buf.extend_from_slice(slice);
        s.src_ptr = unsafe { s.src_ptr.add(s.src_size) };
        s.src_size = 0;
    }

    let finalize = (flags & COMPRESSION_STREAM_FINALIZE) != 0;
    if finalize && !st.finalized {
        let res = if st.operation == COMPRESSION_STREAM_ENCODE {
            encode_all(st.algorithm, &st.in_buf)
        } else {
            decode_all(st.algorithm, &st.in_buf, s.dst_size.max(st.in_buf.len() * 8))
        };
        let Some(data) = res else {
            return COMPRESSION_STATUS_ERROR;
        };
        st.out_buf = data;
        st.out_pos = 0;
        st.finalized = true;
    }

    if st.finalized {
        let rem = st.out_buf.len().saturating_sub(st.out_pos);
        let to_copy = rem.min(s.dst_size);
        if to_copy > 0 && !s.dst_ptr.is_null() {
            unsafe {
                core::ptr::copy_nonoverlapping(st.out_buf[st.out_pos..].as_ptr(), s.dst_ptr, to_copy);
                s.dst_ptr = s.dst_ptr.add(to_copy);
            }
            s.dst_size -= to_copy;
            st.out_pos += to_copy;
        }
        return if st.out_pos >= st.out_buf.len() {
            COMPRESSION_STATUS_END
        } else {
            COMPRESSION_STATUS_OK
        };
    }

    COMPRESSION_STATUS_OK
}

pub extern "C" fn darwin_compression_stream_destroy(stream: *mut CompressionStream) -> i32 {
    if stream.is_null() {
        return COMPRESSION_STATUS_ERROR;
    }
    let s = unsafe { &mut *stream };
    if !s.state.is_null() {
        unsafe {
            let _ = Box::from_raw(s.state as *mut StreamState);
        }
        s.state = core::ptr::null_mut();
    }
    COMPRESSION_STATUS_OK
}

pub fn register_symbols(reg: &mut HashMap<&'static str, usize>) {
    reg.insert("_compression_encode_buffer", darwin_compression_encode_buffer as *const () as usize);
    reg.insert("_compression_decode_buffer", darwin_compression_decode_buffer as *const () as usize);
    reg.insert("_compression_encode_scratch_buffer_size", darwin_compression_scratch_size as *const () as usize);
    reg.insert("_compression_decode_scratch_buffer_size", darwin_compression_scratch_size as *const () as usize);
    reg.insert("_compression_stream_init", darwin_compression_stream_init as *const () as usize);
    reg.insert("_compression_stream_process", darwin_compression_stream_process as *const () as usize);
    reg.insert("_compression_stream_destroy", darwin_compression_stream_destroy as *const () as usize);
}
