//! Pure-Rust Apple LZFSE & LZVN decompressor (`bvx-`, `bvxn`, `bvx1`, `bvx2`, `bvx$`).
//!
//! Used to decompress `Assets.car` (`MLEC`/`KCBC`/`dmp2`) bitmap renditions without external
//! native library dependencies.

const MAGIC_EOS: u32 = 0x2478_7662; // "bvx$"
const MAGIC_RAW: u32 = 0x2d78_7662; // "bvx-"
const MAGIC_LZVN: u32 = 0x6e78_7662; // "bvxn"
const MAGIC_V1: u32 = 0x3178_7662; // "bvx1"
const MAGIC_V2: u32 = 0x3278_7662; // "bvx2"

const L_NUM_SYMBOLS: usize = 20;
const M_NUM_SYMBOLS: usize = 20;
const D_NUM_SYMBOLS: usize = 64;
const LIT_NUM_SYMBOLS: usize = 256;

const L_STATES: usize = 64;
const M_STATES: usize = 64;
const D_STATES: usize = 256;
const LIT_STATES: usize = 1024;

const L_EXTRA_BITS: [u8; L_NUM_SYMBOLS] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 2, 3, 5, 8,
];
const L_BASE_VALUE: [i32; L_NUM_SYMBOLS] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 20, 28, 60,
];

const M_EXTRA_BITS: [u8; M_NUM_SYMBOLS] = [
    0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 3, 5, 8, 11,
];
const M_BASE_VALUE: [i32; M_NUM_SYMBOLS] = [
    0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 24, 56, 312,
];

const D_EXTRA_BITS: [u8; D_NUM_SYMBOLS] = [
    0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 6, 6, 6, 6, 7, 7, 7,
    7, 8, 8, 8, 8, 9, 9, 9, 9, 10, 10, 10, 10, 11, 11, 11, 11, 12, 12, 12, 12, 13, 13, 13, 13, 14,
    14, 14, 14, 15, 15, 15, 15,
];
const D_BASE_VALUE: [i32; D_NUM_SYMBOLS] = [
    0, 1, 2, 3, 4, 6, 8, 10, 12, 16, 20, 24, 28, 36, 44, 52, 60, 76, 92, 108, 124, 156, 188, 220,
    252, 316, 380, 444, 508, 636, 764, 892, 1020, 1276, 1532, 1788, 2044, 2556, 3068, 3580, 4092,
    5116, 6140, 7164, 8188, 10236, 12284, 14332, 16380, 20476, 24572, 28668, 32764, 40956, 49148,
    57340, 65532, 81916, 98300, 114684, 131068, 163836, 196604, 229372,
];

#[inline]
fn le_u32(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

#[inline]
fn le_u64(b: &[u8], off: usize) -> Option<u64> {
    let s = b.get(off..off + 8)?;
    Some(u64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

#[inline]
fn le_u16(b: &[u8], off: usize) -> Option<u16> {
    let s = b.get(off..off + 2)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

#[inline]
fn bits_u64(v: u64, offset: u32, width: u32) -> u64 {
    (v >> offset) & ((1u64 << width) - 1)
}

#[derive(Clone, Copy, Default)]
struct LitEntry {
    k: i8,
    symbol: u8,
    delta: i16,
}

#[derive(Clone, Copy, Default)]
struct ValEntry {
    total_bits: u8,
    value_bits: u8,
    delta: i16,
    vbase: i32,
}

fn init_lit_table(freq: &[u16], n_states: usize) -> Option<Vec<LitEntry>> {
    let mut table = vec![LitEntry::default(); n_states];
    let mut idx = 0usize;
    let state_bits = n_states.trailing_zeros() as i32;
    for (sym, &f) in freq.iter().enumerate() {
        let f = f as usize;
        if f == 0 {
            continue;
        }
        let k = (f.leading_zeros() as i32) - (n_states.leading_zeros() as i32);
        let k = k.max(0);
        let j0 = ((2 * n_states) >> k) - f;
        for j in 0..f {
            if idx >= n_states {
                return None;
            }
            let (nbits, delta) = if j < j0 {
                (k as i8, ((f + j) << k) as i32 - n_states as i32)
            } else {
                ((k - 1).max(0) as i8, ((j - j0) << (k - 1).max(0)) as i32)
            };
            let _ = state_bits;
            table[idx] = LitEntry {
                k: nbits,
                symbol: sym as u8,
                delta: delta as i16,
            };
            idx += 1;
        }
    }
    if idx != n_states {
        return None;
    }
    Some(table)
}

fn init_val_table(
    freq: &[u16],
    n_states: usize,
    extra_bits: &[u8],
    base_values: &[i32],
) -> Option<Vec<ValEntry>> {
    let mut table = vec![ValEntry::default(); n_states];
    let mut idx = 0usize;
    for (sym, &f) in freq.iter().enumerate() {
        let f = f as usize;
        if f == 0 {
            continue;
        }
        let k = (f.leading_zeros() as i32) - (n_states.leading_zeros() as i32);
        let k = k.max(0);
        let j0 = ((2 * n_states) >> k) - f;
        let vb = extra_bits[sym];
        let vbase = base_values[sym];
        for j in 0..f {
            if idx >= n_states {
                return None;
            }
            let (nbits, delta) = if j < j0 {
                (k as u8, ((f + j) << k) as i32 - n_states as i32)
            } else {
                ((k - 1).max(0) as u8, ((j - j0) << (k - 1).max(0)) as i32)
            };
            table[idx] = ValEntry {
                total_bits: nbits + vb,
                value_bits: vb,
                delta: delta as i16,
                vbase,
            };
            idx += 1;
        }
    }
    if idx != n_states {
        return None;
    }
    Some(table)
}

/// Backward 64-bit FSE bitstream reader matching Apple's `fse_in_stream_t`.
struct FseBitStream<'a> {
    buf: &'a [u8],
    pos: isize, // byte offset of next byte *after* current chunk (reads backwards)
    accum: u64,
    accum_nbits: i32,
}

impl<'a> FseBitStream<'a> {
    fn init(buf: &'a [u8], end_pos: usize, init_bits: i32) -> Option<Self> {
        let mut s = Self {
            buf,
            pos: end_pos as isize,
            accum: 0,
            accum_nbits: 0,
        };
        if init_bits != 0 {
            s.pos -= 8;
            s.accum = s.read_u64_clamped(s.pos);
            s.accum_nbits = init_bits + 64;
        } else {
            s.pos -= 8;
            s.accum = s.read_u64_clamped(s.pos);
            s.accum_nbits = 64;
        }
        if s.accum_nbits < 56 || s.accum_nbits >= 64 + 1 {
            // Still allow normal range [56, 64]
            if s.accum_nbits < 0 || s.accum_nbits > 64 {
                return None;
            }
        }
        Some(s)
    }

    #[inline]
    fn read_u64_clamped(&self, off: isize) -> u64 {
        let mut bytes = [0u8; 8];
        for (i, slot) in bytes.iter_mut().enumerate() {
            let idx = off + i as isize;
            if idx >= 0 && (idx as usize) < self.buf.len() {
                *slot = self.buf[idx as usize];
            }
        }
        u64::from_le_bytes(bytes)
    }

    #[inline]
    fn flush(&mut self) {
        let nbytes = (63 - self.accum_nbits) >> 3;
        if nbytes > 0 {
            let nbits = nbytes << 3;
            self.pos -= nbytes as isize;
            let incoming = self.read_u64_clamped(self.pos);
            self.accum = (self.accum << nbits) | (incoming & ((1u64 << nbits) - 1));
            self.accum_nbits += nbits;
        }
    }

    #[inline]
    fn pull(&mut self, n: i32) -> u64 {
        if n <= 0 {
            return 0;
        }
        self.accum_nbits -= n;
        let v = (self.accum >> self.accum_nbits) & ((1u64 << n) - 1);
        v
    }
}

fn decode_freq_table_v2(src: &[u8]) -> Option<[u16; L_NUM_SYMBOLS + M_NUM_SYMBOLS + D_NUM_SYMBOLS + LIT_NUM_SYMBOLS]> {
    const TOTAL: usize = L_NUM_SYMBOLS + M_NUM_SYMBOLS + D_NUM_SYMBOLS + LIT_NUM_SYMBOLS;
    const FREQ_NBITS: [u8; 32] = [
        2, 3, 2, 5, 2, 3, 2, 8, 2, 3, 2, 5, 2, 3, 2, 14, 2, 3, 2, 5, 2, 3, 2, 8, 2, 3, 2, 5, 2, 3,
        2, 14,
    ];
    const FREQ_VALUE: [i16; 32] = [
        0, 2, 1, 4, 0, 3, 1, -1, 0, 2, 1, 5, 0, 3, 1, -1, 0, 2, 1, 6, 0, 3, 1, -1, 0, 2, 1, 7, 0,
        3, 1, -1,
    ];

    let mut out = [0u16; TOTAL];
    let mut accum: u32 = 0;
    let mut accum_nbits: i32 = 0;
    let mut pos = 0usize;

    for slot in out.iter_mut() {
        while accum_nbits < 16 && pos < src.len() {
            accum |= (src[pos] as u32) << accum_nbits;
            accum_nbits += 8;
            pos += 1;
        }
        let b = (accum & 0x1f) as usize;
        let n = FREQ_NBITS[b] as i32;
        if n == 8 {
            *slot = (8 + ((accum >> 4) & 0x0f)) as u16;
        } else if n == 14 {
            *slot = (24 + ((accum >> 4) & 0x3ff)) as u16;
        } else {
            *slot = FREQ_VALUE[b] as u16;
        }
        accum >>= n;
        accum_nbits -= n;
    }
    Some(out)
}

fn decode_lzvn(src: &[u8], out: &mut Vec<u8>, expected_raw: usize) -> Option<()> {
    let mut i = 0usize;
    let mut prev_d = 0usize;
    let target_len = out.len().checked_add(expected_raw)?;
    while i < src.len() {
        if out.len() >= target_len {
            break;
        }
        let op = src[i];
        i += 1;
        let (l, m, d): (usize, usize, usize) = match op {
            0x06 => break, // EOS
            0x0e | 0x16 => continue, // NOP
            0xe0 => {
                let l = (*src.get(i)? as usize) + 16;
                i += 1;
                (l, 0, 0)
            }
            0xe1..=0xef => ((op & 0x0f) as usize, 0, 0),
            0xf0 => {
                let m = (*src.get(i)? as usize) + 16;
                i += 1;
                (0, m, prev_d)
            }
            0xf1..=0xff => (0, (op & 0x0f) as usize, prev_d),
            _ => {
                let lo4 = op & 0x0f;
                let hi4 = op >> 4;
                if (op & 0xf0) == 0x70 || (op & 0xf0) == 0xd0 {
                    return None; // invalid opcode
                }
                if lo4 == 0x06 {
                    // pre_d
                    let l = ((op >> 6) & 0x03) as usize;
                    let m = (((op >> 3) & 0x07) as usize) + 3;
                    (l, m, prev_d)
                } else if lo4 == 0x07 {
                    // lrg_d
                    let l = ((op >> 6) & 0x03) as usize;
                    let m = (((op >> 3) & 0x07) as usize) + 3;
                    let d = le_u16(src, i)? as usize;
                    i += 2;
                    (l, m, d)
                } else if (op & 0xe0) == 0xa0 {
                    // med_d: 101LLLMM MMMDDDDD DDDDDDDD
                    let b1 = *src.get(i)? as usize;
                    let b2 = *src.get(i + 1)? as usize;
                    i += 2;
                    let l = ((op >> 3) & 0x03) as usize;
                    let m = (((op as usize & 0x07) << 2) | (b1 & 0x03)) + 3;
                    let d = (b1 >> 2) | (b2 << 6);
                    (l, m, d)
                } else {
                    // sml_d
                    let _ = hi4;
                    let b1 = *src.get(i)? as usize;
                    i += 1;
                    let l = ((op >> 6) & 0x03) as usize;
                    let m = (((op >> 3) & 0x07) as usize) + 3;
                    let d = (((op & 0x07) as usize) << 8) | b1;
                    (l, m, d)
                }
            }
        };

        if l > 0 {
            let lit = src.get(i..i + l)?;
            out.extend_from_slice(lit);
            i += l;
        }
        if m > 0 {
            if d == 0 || d > out.len() {
                return None;
            }
            prev_d = d;
            for _ in 0..m {
                let b = out[out.len() - d];
                out.push(b);
            }
        }
    }
    if out.len() > target_len {
        out.truncate(target_len);
    }
    Some(())
}

struct V1BlockHeader {
    n_raw_bytes: usize,
    n_literals: usize,
    n_matches: usize,
    n_literal_payload_bytes: usize,
    n_lmd_payload_bytes: usize,
    literal_bits: i32,
    literal_state: [u16; 4],
    lmd_bits: i32,
    l_state: u16,
    m_state: u16,
    d_state: u16,
    freq: [u16; L_NUM_SYMBOLS + M_NUM_SYMBOLS + D_NUM_SYMBOLS + LIT_NUM_SYMBOLS],
}

fn decode_fse_block(hdr: &V1BlockHeader, payload: &[u8], out: &mut Vec<u8>) -> Option<()> {
    let l_freq = &hdr.freq[0..L_NUM_SYMBOLS];
    let m_freq = &hdr.freq[L_NUM_SYMBOLS..L_NUM_SYMBOLS + M_NUM_SYMBOLS];
    let d_freq = &hdr.freq[L_NUM_SYMBOLS + M_NUM_SYMBOLS..L_NUM_SYMBOLS + M_NUM_SYMBOLS + D_NUM_SYMBOLS];
    let lit_freq = &hdr.freq[L_NUM_SYMBOLS + M_NUM_SYMBOLS + D_NUM_SYMBOLS..];

    let l_tab = init_val_table(l_freq, L_STATES, &L_EXTRA_BITS, &L_BASE_VALUE)?;
    let m_tab = init_val_table(m_freq, M_STATES, &M_EXTRA_BITS, &M_BASE_VALUE)?;
    let d_tab = init_val_table(d_freq, D_STATES, &D_EXTRA_BITS, &D_BASE_VALUE)?;
    let lit_tab = init_lit_table(lit_freq, LIT_STATES)?;

    if hdr.n_literals > 65536 || hdr.n_literal_payload_bytes > payload.len() {
        return None;
    }
    let lit_payload = &payload[..hdr.n_literal_payload_bytes];
    let lmd_payload = payload.get(
        hdr.n_literal_payload_bytes..hdr.n_literal_payload_bytes.checked_add(hdr.n_lmd_payload_bytes)?,
    )?;

    // Decode 4-way interleaved literals
    let mut literals = vec![0u8; hdr.n_literals + 4];
    {
        let mut s = FseBitStream::init(lit_payload, lit_payload.len(), hdr.literal_bits)?;
        let mut st = [
            hdr.literal_state[0] as i32,
            hdr.literal_state[1] as i32,
            hdr.literal_state[2] as i32,
            hdr.literal_state[3] as i32,
        ];
        let mut idx = 0usize;
        while idx < hdr.n_literals {
            s.flush();
            for lane in 0..4 {
                let e = *lit_tab.get(st[lane] as usize)?;
                st[lane] = (e.delta as i32) + (s.pull(e.k as i32) as i32);
                literals[idx + lane] = e.symbol;
            }
            idx += 4;
        }
    }

    // Decode LMD stream & emit bytes
    let mut s = FseBitStream::init(lmd_payload, lmd_payload.len(), hdr.lmd_bits)?;
    let mut l_st = hdr.l_state as i32;
    let mut m_st = hdr.m_state as i32;
    let mut d_st = hdr.d_state as i32;
    let mut lit_pos = 0usize;
    let mut prev_d = 0usize;
    let start_out = out.len();

    for _ in 0..hdr.n_matches {
        s.flush();
        let le = *l_tab.get(l_st as usize)?;
        let l_bits = s.pull(le.total_bits as i32);
        l_st = (le.delta as i32) + ((l_bits >> le.value_bits) as i32);
        let l_val = (le.vbase + ((l_bits & ((1u64 << le.value_bits) - 1)) as i32)) as usize;

        let me = *m_tab.get(m_st as usize)?;
        let m_bits = s.pull(me.total_bits as i32);
        m_st = (me.delta as i32) + ((m_bits >> me.value_bits) as i32);
        let m_val = (me.vbase + ((m_bits & ((1u64 << me.value_bits) - 1)) as i32)) as usize;

        let de = *d_tab.get(d_st as usize)?;
        let d_bits = s.pull(de.total_bits as i32);
        d_st = (de.delta as i32) + ((d_bits >> de.value_bits) as i32);
        let d_raw = (de.vbase + ((d_bits & ((1u64 << de.value_bits) - 1)) as i32)) as usize;
        let d_val = if d_raw == 0 { prev_d } else { prev_d = d_raw; d_raw };

        if l_val > 0 {
            let end = lit_pos.checked_add(l_val)?;
            if end > literals.len() {
                return None;
            }
            out.extend_from_slice(&literals[lit_pos..end]);
            lit_pos = end;
        }
        if m_val > 0 {
            if d_val == 0 || d_val > out.len() {
                return None;
            }
            for _ in 0..m_val {
                let b = out[out.len() - d_val];
                out.push(b);
            }
        }
    }

    if out.len() - start_out > hdr.n_raw_bytes {
        out.truncate(start_out + hdr.n_raw_bytes);
    }
    Some(())
}

/// Decompress an Apple LZFSE/LZVN stream into a `Vec<u8>`.
pub fn decompress(src: &[u8], max_out: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(max_out.min(4 * 1024 * 1024));
    let mut pos = 0usize;
    while pos + 4 <= src.len() {
        let magic = le_u32(src, pos)?;
        match magic {
            MAGIC_EOS => return Some(out),
            MAGIC_RAW => {
                let n_raw = le_u32(src, pos + 4)? as usize;
                let data = src.get(pos + 8..pos + 8 + n_raw)?;
                if out.len() + n_raw > max_out {
                    return None;
                }
                out.extend_from_slice(data);
                pos += 8 + n_raw;
            }
            MAGIC_LZVN => {
                let n_raw = le_u32(src, pos + 4)? as usize;
                let n_pay = le_u32(src, pos + 8)? as usize;
                if out.len() + n_raw > max_out {
                    return None;
                }
                let pay = src.get(pos + 12..pos + 12 + n_pay)?;
                decode_lzvn(pay, &mut out, n_raw)?;
                pos += 12 + n_pay;
            }
            MAGIC_V2 => {
                if pos + 32 > src.len() {
                    return None;
                }
                let n_raw_bytes = le_u32(src, pos + 4)? as usize;
                if out.len() + n_raw_bytes > max_out {
                    return None;
                }
                let pf0 = le_u64(src, pos + 8)?;
                let pf1 = le_u64(src, pos + 16)?;
                let pf2 = le_u64(src, pos + 24)?;

                let n_literals = bits_u64(pf0, 0, 20) as usize;
                let n_literal_payload_bytes = bits_u64(pf0, 20, 20) as usize;
                let n_matches = bits_u64(pf0, 40, 20) as usize;
                let literal_bits = (bits_u64(pf0, 60, 3) as i32) - 7;

                let literal_state = [
                    bits_u64(pf1, 0, 10) as u16,
                    bits_u64(pf1, 10, 10) as u16,
                    bits_u64(pf1, 20, 10) as u16,
                    bits_u64(pf1, 30, 10) as u16,
                ];
                let n_lmd_payload_bytes = bits_u64(pf1, 40, 20) as usize;
                let lmd_bits = (bits_u64(pf1, 60, 3) as i32) - 7;

                let header_size = bits_u64(pf2, 0, 32) as usize;
                let l_state = bits_u64(pf2, 32, 10) as u16;
                let m_state = bits_u64(pf2, 42, 10) as u16;
                let d_state = bits_u64(pf2, 52, 10) as u16;

                if header_size < 32 || pos + header_size > src.len() {
                    return None;
                }
                let freq = decode_freq_table_v2(&src[pos + 32..pos + header_size])?;
                let pay_start = pos + header_size;
                let pay_len = n_literal_payload_bytes.checked_add(n_lmd_payload_bytes)?;
                let payload = src.get(pay_start..pay_start.checked_add(pay_len)?)?;
                let hdr = V1BlockHeader {
                    n_raw_bytes,
                    n_literals,
                    n_matches,
                    n_literal_payload_bytes,
                    n_lmd_payload_bytes,
                    literal_bits,
                    literal_state,
                    lmd_bits,
                    l_state,
                    m_state,
                    d_state,
                    freq,
                };
                decode_fse_block(&hdr, payload, &mut out)?;
                pos = pay_start + pay_len;
            }
            MAGIC_V1 => {
                // V1 header is 770 bytes (50 bytes fixed + 360 * 2 bytes freq table)
                const V1_HDR_SIZE: usize = 50 + (L_NUM_SYMBOLS + M_NUM_SYMBOLS + D_NUM_SYMBOLS + LIT_NUM_SYMBOLS) * 2;
                if pos + V1_HDR_SIZE > src.len() {
                    return None;
                }
                let n_raw_bytes = le_u32(src, pos + 4)? as usize;
                let n_payload_bytes = le_u32(src, pos + 8)? as usize;
                let n_literals = le_u32(src, pos + 12)? as usize;
                let n_matches = le_u32(src, pos + 16)? as usize;
                let n_literal_payload_bytes = le_u32(src, pos + 20)? as usize;
                let n_lmd_payload_bytes = le_u32(src, pos + 24)? as usize;
                let literal_bits = le_u32(src, pos + 28)? as i32;
                let literal_state = [
                    le_u16(src, pos + 32)?,
                    le_u16(src, pos + 34)?,
                    le_u16(src, pos + 36)?,
                    le_u16(src, pos + 38)?,
                ];
                let lmd_bits = le_u32(src, pos + 40)? as i32;
                let l_state = le_u16(src, pos + 44)?;
                let m_state = le_u16(src, pos + 46)?;
                let d_state = le_u16(src, pos + 48)?;
                let mut freq = [0u16; L_NUM_SYMBOLS + M_NUM_SYMBOLS + D_NUM_SYMBOLS + LIT_NUM_SYMBOLS];
                for (i, slot) in freq.iter_mut().enumerate() {
                    *slot = le_u16(src, pos + 50 + i * 2)?;
                }
                let pay_start = pos + V1_HDR_SIZE;
                let payload = src.get(pay_start..pay_start.checked_add(n_payload_bytes)?)?;
                let hdr = V1BlockHeader {
                    n_raw_bytes,
                    n_literals,
                    n_matches,
                    n_literal_payload_bytes,
                    n_lmd_payload_bytes,
                    literal_bits,
                    literal_state,
                    lmd_bits,
                    l_state,
                    m_state,
                    d_state,
                    freq,
                };
                decode_fse_block(&hdr, payload, &mut out)?;
                pos = pay_start + n_payload_bytes;
            }
            _ => return None,
        }
    }
    Some(out)
}

/// Decompress a raw Apple LZVN stream (no `bvxn` framing header) up to `max_out` bytes.
pub fn decompress_lzvn(src: &[u8], max_out: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(max_out.min(4 * 1024 * 1024));
    decode_lzvn(src, &mut out, max_out)?;
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decompress_raw_block_and_eos() {
        let mut stream = Vec::new();
        stream.extend_from_slice(b"bvx-");
        stream.extend_from_slice(&5u32.to_le_bytes());
        stream.extend_from_slice(b"hello");
        stream.extend_from_slice(b"bvx$");
        let out = decompress(&stream, 64).expect("should decompress");
        assert_eq!(out, b"hello");
    }

    #[test]
    fn decompress_raw_lzvn_stream() {
        let out = decompress_lzvn(&[0xe4, 0, 1, 1, 0, 0x06, 0, 0], 4)
            .expect("should decompress raw LZVN");
        assert_eq!(out, vec![0, 1, 1, 0]);
    }
}
