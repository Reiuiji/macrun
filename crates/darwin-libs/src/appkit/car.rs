//! Apple `BOMStore` / `Assets.car` reader for named colors (`+[NSColor colorNamed:]`)
//! and bitmap/packed-atlas image renditions (`+[NSImage imageNamed:]`).
//!
//! Reads the `RENDITIONS` & `KEYFORMAT` blocks in `<bundle>/Contents/Resources/Assets.car`:
//! - `RLOC` (`COLR`) named color renditions -> `HashMap<String, [f64; 4]>` (RGBA `0.0..=1.0`)
//! - `MLEC` (`CELM`) bitmap renditions (raw, `KCBC` chunked LZFSE/LZVN, `dmp2` LZFSE) and
//!   `INLK` (`0x3f2`) packed-atlas sub-image references -> `HashMap<String, CarImage>` (BGRA8).

use std::collections::HashMap;
use std::path::Path;

#[derive(Debug, Clone)]
pub struct CarImage {
    pub width: u32,
    pub height: u32,
    pub scale: u32,
    /// Top-down 32-bit BGRA pixels (`width * height * 4` bytes).
    pub bgra: Vec<u8>,
}

fn le_u16(b: &[u8], off: usize) -> Option<u16> {
    let s = b.get(off..off + 2)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

fn be_u32(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off + 4)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn be_u16(b: &[u8], off: usize) -> Option<u16> {
    let s = b.get(off..off + 2)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

fn le_u32(b: &[u8], off: usize) -> Option<u32> {
    let s = b.get(off..off + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

fn le_u64(b: &[u8], off: usize) -> Option<u64> {
    let s = b.get(off..off + 8)?;
    Some(u64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

#[inline]
fn wide_to_u8(v: u16) -> u8 {
    let s = v as i16;
    if s <= 0 {
        0
    } else if s >= 10000 {
        255
    } else {
        (((s as u32) * 255 + 5000) / 10000) as u8
    }
}

#[derive(Clone, Copy)]
struct Dmp2Layout {
    components: usize,
    bytes_per_component: usize,
    has_alpha: bool,
}

impl Dmp2Layout {
    fn from_pixel_format(pf: u8) -> Option<Self> {
        match pf {
            1 => Some(Self {
                components: 1,
                bytes_per_component: 1,
                has_alpha: false,
            }),
            2 => Some(Self {
                components: 2,
                bytes_per_component: 1,
                has_alpha: true,
            }),
            3 => Some(Self {
                components: 3,
                bytes_per_component: 1,
                has_alpha: false,
            }),
            4 => Some(Self {
                components: 4,
                bytes_per_component: 1,
                has_alpha: true,
            }),
            20 => Some(Self {
                components: 4,
                bytes_per_component: 2,
                has_alpha: true,
            }),
            _ => None,
        }
    }

    #[inline]
    fn bytes_per_pixel(self) -> usize {
        self.components * self.bytes_per_component
    }
}

fn decompress_dmp2_segment(src: &[u8], expected_bytes: usize, max_lzfse: usize) -> Option<Vec<u8>> {
    if src.len() >= 4
        && matches!(&src[..4], b"bvx2" | b"bvx-" | b"bvxn" | b"bvx1")
    {
        crate::lzfse::decompress(src, max_lzfse)
    } else if expected_bytes > 0 {
        crate::lzfse::decompress_lzvn(src, expected_bytes)
    } else {
        None
    }
}

fn default_encoded_bytes(width: usize, height: usize, layout: Dmp2Layout) -> Option<usize> {
    let residual_components = if layout.has_alpha {
        layout.components - 1
    } else {
        layout.components
    };
    let pixel_count = width.checked_mul(height)?;
    let alpha_bytes = if layout.has_alpha { pixel_count } else { 0 };
    let needed = alpha_bytes
        .checked_add(height)?
        .checked_add(pixel_count.checked_mul(residual_components)?.checked_mul(2)?)?;
    Some((needed + 15) & !15)
}

fn default_row_count(decoded_bytes: usize, width: usize, layout: Dmp2Layout) -> Option<usize> {
    let residual_components = if layout.has_alpha {
        layout.components - 1
    } else {
        layout.components
    };
    let alpha_per_row = if layout.has_alpha { width } else { 0 };
    let bytes_per_row = alpha_per_row
        .checked_add(1)?
        .checked_add(width.checked_mul(residual_components)?.checked_mul(2)?)?;
    if bytes_per_row == 0 {
        return None;
    }
    let rows = decoded_bytes / bytes_per_row;
    if rows == 0 || decoded_bytes - rows * bytes_per_row >= 16 {
        return None;
    }
    Some(rows)
}

#[inline]
fn scale_wide(v: i16) -> u16 {
    if v < 0 {
        0
    } else if v >= 512 {
        10000
    } else {
        (((v as u32) * 10000 + 256) / 512) as u16
    }
}

fn unpredict_dmp2_row(row: &mut [i16], prev: &[i16], predictor: u8) {
    match predictor {
        0 => {}
        1 => {
            for c in 0..3.min(row.len()).min(prev.len()) {
                row[c] = row[c].wrapping_add(prev[c]);
            }
            for i in (3..row.len()).step_by(3) {
                let left_y = row[i - 3] as i32;
                let up_y = prev[i] as i32;
                let up_left_y = prev[i - 3] as i32;
                let use_up = (up_y - up_left_y).abs() > (left_y - up_left_y).abs();
                for c in 0..3 {
                    let p = if use_up { prev[i + c] } else { row[i - 3 + c] };
                    row[i + c] = row[i + c].wrapping_add(p);
                }
            }
        }
        2 => {
            for i in 3..row.len() {
                row[i] = row[i].wrapping_add(row[i - 3]);
            }
        }
        3 => {
            for i in 0..row.len() {
                row[i] = row[i].wrapping_add(prev[i]);
            }
        }
        4 => {
            for c in 0..3.min(row.len()).min(prev.len()) {
                row[c] = row[c].wrapping_add(prev[c]);
            }
            for i in 3..row.len() {
                let mut sum = (row[i - 3] as i32) + (prev[i] as i32) + 1;
                if sum < 0 {
                    sum += 1;
                }
                row[i] = row[i].wrapping_add((sum >> 1) as i16);
            }
        }
        _ => {}
    }
}

fn decode_dmp2_default_pixels(
    src: &[u8],
    width: usize,
    height: usize,
    layout: Dmp2Layout,
) -> Option<Vec<u8>> {
    let pixel_count = width.checked_mul(height)?;
    let residual_components = if layout.has_alpha {
        layout.components - 1
    } else {
        layout.components
    };
    let alpha_bytes = if layout.has_alpha { pixel_count } else { 0 };
    let residual_bytes = pixel_count.checked_mul(residual_components)?;
    let needed = alpha_bytes
        .checked_add(height)?
        .checked_add(residual_bytes.checked_mul(2)?)?;
    if src.len() < needed || src.len() - needed >= 16 {
        return None;
    }
    let alpha = &src[..alpha_bytes];
    let predictors = &src[alpha_bytes..alpha_bytes + height];
    let first_plane = &src[alpha_bytes + height..alpha_bytes + height + residual_bytes];
    let second_plane = &src[alpha_bytes + height + residual_bytes..needed];
    let mut previous = vec![0i16; width * 3];
    let mut current = vec![0i16; width * 3];
    let bpp = layout.bytes_per_pixel();
    let mut pixels = vec![0u8; pixel_count.checked_mul(bpp)?];
    for row in 0..height {
        current.fill(0);
        for col in 0..width {
            for comp in 0..residual_components {
                let idx = (row * width + col) * residual_components + comp;
                let encoded = (second_plane[idx] as u16) | ((first_plane[idx] as u16) << 8);
                let mut val = (encoded >> 1) as i16;
                if (encoded & 1) != 0 {
                    val = val.wrapping_neg();
                }
                current[col * 3 + comp] = val;
            }
        }
        unpredict_dmp2_row(&mut current, &previous, predictors[row]);
        for col in 0..width {
            let src_i = col * 3;
            let dst_i = (row * width + col) * bpp;
            if residual_components == 1 {
                pixels[dst_i] = current[src_i] as u8;
                if layout.has_alpha {
                    pixels[dst_i + 1] = alpha[row * width + col];
                }
            } else {
                let y = current[src_i] as i32;
                let co = ((current[src_i + 1] as u16) << 1) as i16 as i32;
                let cg = ((current[src_i + 2] as u16) << 1) as i16 as i32;
                let tmp = ((y - cg / 2) as i16) as i32;
                let green = (tmp + cg) as i16;
                let blue = (tmp - co / 2) as i16;
                let red = (blue as i32 + co) as i16;
                if layout.bytes_per_component == 1 {
                    pixels[dst_i] = red as u8;
                    pixels[dst_i + 1] = green as u8;
                    pixels[dst_i + 2] = blue as u8;
                    if layout.has_alpha {
                        pixels[dst_i + 3] = alpha[row * width + col];
                    }
                } else {
                    let wide_alpha = (((alpha[row * width + col] as u32) * 10000 + 127) / 255) as u16;
                    pixels[dst_i..dst_i + 2].copy_from_slice(&scale_wide(blue).to_le_bytes());
                    pixels[dst_i + 2..dst_i + 4].copy_from_slice(&scale_wide(green).to_le_bytes());
                    pixels[dst_i + 4..dst_i + 6].copy_from_slice(&scale_wide(red).to_le_bytes());
                    pixels[dst_i + 6..dst_i + 8].copy_from_slice(&wide_alpha.to_le_bytes());
                }
            }
        }
        std::mem::swap(&mut previous, &mut current);
    }
    Some(pixels)
}

fn decode_dmp2_container(
    src: &[u8],
    expected_total_height: usize,
) -> Option<(usize, usize, u8, Vec<u8>)> {
    if src.len() < 28 || le_u32(src, 0)? != 1 {
        return None;
    }
    let outer_len = le_u64(src, 8)? as usize;
    let container_end = 16usize.checked_add(outer_len)?;
    if container_end > src.len() || container_end < 28 || &src[16..20] != b"dmp2" {
        return None;
    }
    let method = src[20];
    let blob_ver = src[21];
    if blob_ver != 1 {
        return None;
    }
    let pf = src[23];
    let layout = Dmp2Layout::from_pixel_format(pf)?;
    let w = le_u16(src, 24)? as usize;
    let h = le_u16(src, 26)? as usize;
    if w == 0 || h == 0 {
        return None;
    }
    let bpp = layout.bytes_per_pixel();
    if method == 1 {
        let need = w.checked_mul(h)?.checked_mul(bpp)?;
        let raw = &src[28..container_end];
        if raw.len() != need {
            return None;
        }
        return Some((w, h, pf, raw.to_vec()));
    }
    if container_end < 32 {
        return None;
    }
    let descriptor = le_u32(src, 28)?;
    let mut remaining = &src[32..container_end];
    match method {
        2 => {
            let mut seg_len = descriptor as usize;
            let mut pixels = Vec::with_capacity(w.saturating_mul(expected_total_height.max(h)).saturating_mul(bpp));
            let mut total_rows = 0usize;
            let expected_seg = default_encoded_bytes(w, h, layout)?;
            let max_lzfse = default_encoded_bytes(w, h.max(expected_total_height), layout)?
                .saturating_add(4096);
            loop {
                if seg_len == 0 {
                    return None;
                }
                let encoded = remaining.get(..seg_len)?;
                remaining = &remaining[seg_len..];
                let dec = decompress_dmp2_segment(encoded, expected_seg, max_lzfse)?;
                let rows = default_row_count(dec.len(), w, layout)?;
                let seg_pixels = decode_dmp2_default_pixels(&dec, w, rows, layout)?;
                pixels.extend_from_slice(&seg_pixels);
                total_rows = total_rows.checked_add(rows)?;
                if remaining.is_empty() {
                    break;
                }
                seg_len = le_u32(remaining, 0)? as usize;
                remaining = &remaining[4..];
            }
            Some((w, total_rows, pf, pixels))
        }
        3 => {
            let expected_total = w
                .checked_mul(expected_total_height.max(h))?
                .checked_mul(bpp)?;
            let mut seg_len = descriptor as usize;
            let mut decoded_all = Vec::with_capacity(expected_total);
            loop {
                if seg_len == 0 {
                    return None;
                }
                let encoded = remaining.get(..seg_len)?;
                remaining = &remaining[seg_len..];
                let rem_expected = expected_total.saturating_sub(decoded_all.len());
                let dec = decompress_dmp2_segment(
                    encoded,
                    rem_expected,
                    expected_total.saturating_add(4096),
                )?;
                decoded_all.extend_from_slice(&dec);
                if remaining.is_empty() {
                    break;
                }
                seg_len = le_u32(remaining, 0)? as usize;
                remaining = &remaining[4..];
            }
            let row_bytes = w.checked_mul(bpp)?;
            if row_bytes == 0 || decoded_all.len() % row_bytes != 0 {
                return None;
            }
            let total_rows = decoded_all.len() / row_bytes;
            if total_rows == 0 || total_rows > 0xffff {
                return None;
            }
            Some((w, total_rows, pf, decoded_all))
        }
        4 => {
            let palette_count = (descriptor & 0xffff) as usize;
            let palette_components = (descriptor >> 16) as usize;
            if palette_count == 0
                || palette_count > 256
                || palette_components == 0
                || palette_components > layout.components
            {
                return None;
            }
            let palette_bytes = palette_count.checked_mul(bpp)?;
            let palette = remaining.get(..palette_bytes)?;
            let encoded_bytes = le_u32(remaining, palette_bytes)? as usize;
            let encoded_start = palette_bytes.checked_add(4)?;
            let encoded_end = encoded_start.checked_add(encoded_bytes)?;
            let encoded_indices = remaining.get(encoded_start..encoded_end)?;
            let pixel_count = w.checked_mul(h)?;
            let sep = layout.components - palette_components;
            let plane_bytes = pixel_count
                .checked_mul(sep)?
                .checked_mul(layout.bytes_per_component)?;
            let decoded_bytes = plane_bytes.checked_add(pixel_count)?;
            let planes_and_indices = decompress_dmp2_segment(
                encoded_indices,
                decoded_bytes,
                decoded_bytes.saturating_add(4096),
            )?;
            if planes_and_indices.len() != decoded_bytes {
                return None;
            }
            let indices = &planes_and_indices[plane_bytes..];
            let mut pixels = vec![0u8; pixel_count.checked_mul(bpp)?];
            let bpc = layout.bytes_per_component;
            for (i, &idx) in indices.iter().enumerate() {
                let idx = idx as usize;
                if idx >= palette_count {
                    return None;
                }
                let dst = i * bpp;
                pixels[dst..dst + bpp].copy_from_slice(&palette[idx * bpp..(idx + 1) * bpp]);
                for comp in 0..sep {
                    let src_off = comp * pixel_count * bpc + i * bpc;
                    let dst_off = dst + (palette_components + comp) * bpc;
                    pixels[dst_off..dst_off + bpc]
                        .copy_from_slice(&planes_and_indices[src_off..src_off + bpc]);
                }
            }
            Some((w, h, pf, pixels))
        }
        _ => None,
    }
}

fn decode_deepmap2(payload: &[u8], width: usize, height: usize) -> Option<Vec<u8>> {
    if payload.starts_with(b"KCBC") {
        let mut off = 0usize;
        let mut full_raw = Vec::new();
        let mut total_rows = 0usize;
        while off < payload.len() {
            if off + 20 > payload.len() || &payload[off..off + 4] != b"KCBC" {
                return None;
            }
            let chunk_rows = le_u32(payload, off + 12)? as usize;
            let chunk_len = le_u32(payload, off + 16)? as usize;
            let chunk_end = off.checked_add(20)?.checked_add(chunk_len)?;
            let chunk = payload.get(off + 20..chunk_end)?;
            off = chunk_end;
            let (cw, ch, _pf, seg_pixels) = decode_dmp2_container(chunk, chunk_rows)?;
            if cw != width || ch != chunk_rows {
                return None;
            }
            full_raw.extend_from_slice(&seg_pixels);
            total_rows = total_rows.checked_add(ch)?;
        }
        if total_rows != height {
            return None;
        }
        Some(full_raw)
    } else {
        let (cw, ch, _pf, raw) = decode_dmp2_container(payload, height)?;
        if cw != width || ch != height {
            return None;
        }
        Some(raw)
    }
}

fn le_f64(b: &[u8], off: usize) -> Option<f64> {
    let s = b.get(off..off + 8)?;
    Some(f64::from_le_bytes([
        s[0], s[1], s[2], s[3], s[4], s[5], s[6], s[7],
    ]))
}

/// Parse an `Assets.car` (`BOMStore`) buffer and return all named `RLOC` colors (`name -> [r, g, b, a]`).
pub fn parse_car_named_colors(data: &[u8]) -> HashMap<String, [f64; 4]> {
    let mut out = HashMap::new();
    if data.len() < 32 || &data[0..8] != b"BOMStore" {
        return out;
    }
    let Some(idx_off) = be_u32(data, 16).map(|v| v as usize) else {
        return out;
    };
    let Some(vars_off) = be_u32(data, 24).map(|v| v as usize) else {
        return out;
    };
    let Some(vcount) = be_u32(data, vars_off).map(|v| v as usize) else {
        return out;
    };

    let mut pos = vars_off + 4;
    let mut renditions_bid: Option<usize> = None;
    for _ in 0..vcount.min(256) {
        let Some(bid) = be_u32(data, pos) else { break };
        let Some(&nlen) = data.get(pos + 4) else { break };
        let nend = pos + 5 + (nlen as usize);
        let Some(name_bytes) = data.get(pos + 5..nend) else { break };
        if name_bytes == b"RENDITIONS" {
            renditions_bid = Some(bid as usize);
        }
        pos = nend;
    }
    let Some(rend_bid) = renditions_bid else {
        return out;
    };

    let get_block = |bid: usize| -> Option<&[u8]> {
        let entry_off = idx_off.checked_add(4)?.checked_add(bid.checked_mul(8)?)?;
        let boff = be_u32(data, entry_off)? as usize;
        let blen = be_u32(data, entry_off + 4)? as usize;
        data.get(boff..boff.checked_add(blen)?)
    };

    let Some(tree_hdr) = get_block(rend_bid) else {
        return out;
    };
    if tree_hdr.len() < 20 || &tree_hdr[0..4] != b"tree" {
        return out;
    }
    let Some(root_id) = be_u32(tree_hdr, 8).map(|v| v as usize) else {
        return out;
    };

    let mut stack = vec![root_id];
    let mut visited = 0usize;
    while let Some(nid) = stack.pop() {
        visited += 1;
        if visited > 4096 {
            break;
        }
        let Some(nb) = get_block(nid) else { continue };
        let (Some(is_leaf), Some(count)) = (be_u16(nb, 0), be_u16(nb, 2)) else {
            continue;
        };
        let mut p = 12usize;
        for _ in 0..(count as usize) {
            let (Some(val_id), Some(_key_id)) = (be_u32(nb, p), be_u32(nb, p + 4)) else {
                break;
            };
            p += 8;
            if is_leaf != 0 {
                let Some(v) = get_block(val_id as usize) else { continue };
                if v.len() < 180 || &v[0..4] != b"ISTC" {
                    continue;
                }
                let name_slice = &v[40..168];
                let nul = name_slice.iter().position(|&b| b == 0).unwrap_or(name_slice.len());
                let Ok(name) = std::str::from_utf8(&name_slice[..nul]) else { continue };
                if name.is_empty() {
                    continue;
                }
                if let Some(rloc_rel) = v[168..].windows(4).position(|w| w == b"RLOC") {
                    let rloc = 168 + rloc_rel;
                    if let Some(cnt) = le_u32(v, rloc + 12) {
                        let rgba = match cnt {
                            4 => {
                                if let (Some(r), Some(g), Some(b), Some(a)) = (
                                    le_f64(v, rloc + 16),
                                    le_f64(v, rloc + 24),
                                    le_f64(v, rloc + 32),
                                    le_f64(v, rloc + 40),
                                ) {
                                    Some([r.clamp(0.0, 1.0), g.clamp(0.0, 1.0), b.clamp(0.0, 1.0), a.clamp(0.0, 1.0)])
                                } else {
                                    None
                                }
                            }
                            2 => {
                                if let (Some(w), Some(a)) = (le_f64(v, rloc + 16), le_f64(v, rloc + 24)) {
                                    let wc = w.clamp(0.0, 1.0);
                                    Some([wc, wc, wc, a.clamp(0.0, 1.0)])
                                } else {
                                    None
                                }
                            }
                            _ => None,
                        };
                        if let Some(c) = rgba {
                            // Prefer dark-mode variant if multiple appearances exist, or first seen
                            out.entry(name.to_string()).or_insert(c);
                        }
                    }
                }
            } else {
                stack.push(val_id as usize);
            }
        }
    }
    out
}

/// Load named colors from `<bundle_root>/Contents/Resources/Assets.car`.
pub fn load_bundle_car_colors(bundle_root: &Path) -> HashMap<String, [f64; 4]> {
    let path = bundle_root.join("Contents/Resources/Assets.car");
    match std::fs::read(path) {
        Ok(bytes) => parse_car_named_colors(&bytes),
        Err(_) => HashMap::new(),
    }
}

fn convert_raw_to_bgra(raw: &[u8], width: usize, height: usize, pix_fmt: &[u8; 4]) -> Option<Vec<u8>> {
    let npix = width.checked_mul(height)?;
    match pix_fmt {
        b"BGRA" | b"ARGB" => {
            let need = npix.checked_mul(4)?;
            if raw.len() < need {
                return None;
            }
            Some(raw[..need].to_vec())
        }
        b" 8AG" | b"GA8 " => {
            // 2 bytes per pixel: (gray, alpha) -> BGRA.
            // macOS template icons in GA8 are often black (g=0) with alpha; tint dark templates
            // to light gray so they remain crisp on QLab's dark UI.
            let need = npix.checked_mul(2)?;
            if raw.len() < need {
                return None;
            }
            let mut sum_g = 0u64;
            let mut cnt_a = 0u64;
            for i in 0..npix {
                if raw[i * 2 + 1] > 32 {
                    sum_g += raw[i * 2] as u64;
                    cnt_a += 1;
                }
            }
            let dark_template = cnt_a > 0 && (sum_g / cnt_a) < 48;
            let mut out = vec![0u8; npix * 4];
            for i in 0..npix {
                let g = if dark_template { 0xDC } else { raw[i * 2] };
                let a = raw[i * 2 + 1];
                out[i * 4] = g;
                out[i * 4 + 1] = g;
                out[i * 4 + 2] = g;
                out[i * 4 + 3] = a;
            }
            Some(out)
        }
        b"WBGR" => {
            // 16-bit per channel fixed-point 0..=10000 (8 bytes/pixel) -> 8-bit BGRA
            let need = npix.checked_mul(8)?;
            if raw.len() < need {
                return None;
            }
            let mut out = vec![0u8; npix * 4];
            for i in 0..npix {
                let s = i * 8;
                out[i * 4] = wide_to_u8(u16::from_le_bytes([raw[s], raw[s + 1]]));
                out[i * 4 + 1] = wide_to_u8(u16::from_le_bytes([raw[s + 2], raw[s + 3]]));
                out[i * 4 + 2] = wide_to_u8(u16::from_le_bytes([raw[s + 4], raw[s + 5]]));
                out[i * 4 + 3] = wide_to_u8(u16::from_le_bytes([raw[s + 6], raw[s + 7]]));
            }
            Some(out)
        }
        _ => None,
    }
}

fn decode_mlec_pixels(v: &[u8], mlec: usize, width: usize, height: usize, pix_fmt: &[u8; 4]) -> Option<Vec<u8>> {
    if mlec + 16 > v.len() || width == 0 || height == 0 || width > 4096 || height > 4096 {
        return None;
    }
    let bpp: usize = match pix_fmt {
        b" 8AG" | b"GA8 " => 2,
        b"WBGR" => 8,
        _ => 4,
    };
    let expected_raw = width.checked_mul(height)?.checked_mul(bpp)?;
    let enc = le_u32(v, mlec + 8)?;
    let dlen = le_u32(v, mlec + 12)? as usize;
    let payload = v.get(mlec + 16..)?;

    match enc {
        0 => {
            // Uncompressed raw pixels
            convert_raw_to_bgra(payload.get(..dlen.min(payload.len()))?, width, height, pix_fmt)
        }
        2 | 3 => {
            // Single LZFSE/LZVN stream
            let raw = crate::lzfse::decompress(payload, expected_raw.saturating_add(4096))?;
            convert_raw_to_bgra(&raw, width, height, pix_fmt)
        }
        4 => {
            // Chunked KCBC (CBKC) LZFSE/LZVN strips (rows are 32-byte aligned in CoreUI)
            let mut full_raw = vec![0u8; expected_raw];
            let row_bytes = width * bpp;
            let mut off = 0usize;
            let nchunks = dlen.min(4096);
            for _ in 0..nchunks {
                if off + 20 > payload.len() || &payload[off..off + 4] != b"KCBC" {
                    break;
                }
                let start_row = le_u32(payload, off + 8)? as usize;
                let row_count = le_u32(payload, off + 12)? as usize;
                let comp_len = le_u32(payload, off + 16)? as usize;
                let chunk_data = payload.get(off + 20..off + 20 + comp_len)?;
                off += 20 + comp_len;
                if row_count == 0 {
                    continue;
                }
                let max_stride = (row_bytes + 63) & !63;
                let max_chunk = row_count.checked_mul(max_stride)?.saturating_add(4096);
                let dec = crate::lzfse::decompress(chunk_data, max_chunk)?;
                let stride = dec.len() / row_count;
                if stride < row_bytes {
                    continue;
                }
                for r in 0..row_count {
                    let dst_row = start_row + r;
                    if dst_row >= height {
                        break;
                    }
                    let src_off = r * stride;
                    let dst_off = dst_row * row_bytes;
                    if src_off + row_bytes <= dec.len() && dst_off + row_bytes <= full_raw.len() {
                        full_raw[dst_off..dst_off + row_bytes]
                            .copy_from_slice(&dec[src_off..src_off + row_bytes]);
                    }
                }
            }
            convert_raw_to_bgra(&full_raw, width, height, pix_fmt)
        }
        11 => {
            let raw = decode_deepmap2(payload, width, height)?;
            convert_raw_to_bgra(&raw, width, height, pix_fmt)
        }
        _ => None,
    }
}

fn canonical_stem(name: &str) -> String {
    let mut s = name.strip_suffix(".png").unwrap_or(name);
    s = s.strip_suffix("@3x").or_else(|| s.strip_suffix("@2x")).or_else(|| s.strip_suffix("@1x")).unwrap_or(s);
    s.to_string()
}

fn insert_car_image(out: &mut HashMap<String, CarImage>, name: &str, img: CarImage, decoded: bool) {
    let is_blank = |c: &CarImage| c.bgra.iter().all(|&b| b == 0);
    let should_replace = |prev: &CarImage| -> bool {
        let prev_blank = is_blank(prev);
        if decoded && prev_blank {
            return true;
        }
        if !decoded && !prev_blank {
            return false;
        }
        img.scale == 200 && prev.scale != 200
    };
    let stem = canonical_stem(name);
    if !stem.is_empty() && stem != name {
        let replace = out.get(&stem).is_none_or(should_replace);
        if replace {
            out.insert(stem, img.clone());
        }
    }
    let replace_exact = out.get(name).is_none_or(should_replace);
    if replace_exact {
        out.insert(name.to_string(), img);
    }
}

/// Parse an `Assets.car` (`BOMStore`) buffer and decode bitmap & packed-atlas image renditions.
pub fn parse_car_images(data: &[u8]) -> HashMap<String, CarImage> {
    let mut out = HashMap::new();
    if data.len() < 32 || &data[0..8] != b"BOMStore" {
        return out;
    }
    let (Some(idx_off), Some(vars_off)) = (
        be_u32(data, 16).map(|v| v as usize),
        be_u32(data, 24).map(|v| v as usize),
    ) else {
        return out;
    };
    let Some(vcount) = be_u32(data, vars_off).map(|v| v as usize) else {
        return out;
    };

    let mut pos = vars_off + 4;
    let mut renditions_bid: Option<usize> = None;
    let mut keyfmt_bid: Option<usize> = None;
    for _ in 0..vcount.min(256) {
        let Some(bid) = be_u32(data, pos) else { break };
        let Some(&nlen) = data.get(pos + 4) else { break };
        let nend = pos + 5 + (nlen as usize);
        let Some(name_bytes) = data.get(pos + 5..nend) else { break };
        if name_bytes == b"RENDITIONS" {
            renditions_bid = Some(bid as usize);
        } else if name_bytes == b"KEYFORMAT" {
            keyfmt_bid = Some(bid as usize);
        }
        pos = nend;
    }
    let Some(rend_bid) = renditions_bid else {
        return out;
    };

    let get_block = |bid: usize| -> Option<&[u8]> {
        let entry_off = idx_off.checked_add(4)?.checked_add(bid.checked_mul(8)?)?;
        let boff = be_u32(data, entry_off)? as usize;
        let blen = be_u32(data, entry_off + 4)? as usize;
        data.get(boff..boff.checked_add(blen)?)
    };

    // Parse KEYFORMAT attribute IDs so we can match INLK (attr, val) pairs against RENDITIONS keys
    let mut key_attrs: Vec<u16> = Vec::new();
    if let Some(kfb) = keyfmt_bid.and_then(get_block) {
        if kfb.len() >= 12 && &kfb[0..4] == b"tmfk" {
            let cnt = le_u32(kfb, 8).unwrap_or(0) as usize;
            for i in 0..cnt.min(64) {
                if let Some(attr) = le_u32(kfb, 12 + i * 4) {
                    key_attrs.push(attr as u16);
                }
            }
        }
    }

    let Some(tree_hdr) = get_block(rend_bid) else {
        return out;
    };
    if tree_hdr.len() < 20 || &tree_hdr[0..4] != b"tree" {
        return out;
    }
    let Some(root_id) = be_u32(tree_hdr, 8).map(|v| v as usize) else {
        return out;
    };

    struct PendingLink {
        name: String,
        scale: u32,
        x: u32,
        y: u32,
        w: u32,
        h: u32,
        target_key: Vec<u8>,
    }

    let mut atlases_by_key: HashMap<Vec<u8>, CarImage> = HashMap::new();
    let mut pending_links: Vec<PendingLink> = Vec::new();

    let mut stack = vec![root_id];
    let mut visited = 0usize;
    while let Some(nid) = stack.pop() {
        visited += 1;
        if visited > 4096 {
            break;
        }
        let Some(nb) = get_block(nid) else { continue };
        let (Some(is_leaf), Some(count)) = (be_u16(nb, 0), be_u16(nb, 2)) else {
            continue;
        };
        let mut p = 12usize;
        for _ in 0..(count as usize) {
            let (Some(val_id), Some(key_id)) = (be_u32(nb, p), be_u32(nb, p + 4)) else {
                break;
            };
            p += 8;
            if is_leaf == 0 {
                stack.push(val_id as usize);
                continue;
            }
            let Some(v) = get_block(val_id as usize) else { continue };
            if v.len() < 184 || &v[0..4] != b"ISTC" {
                continue;
            }
            let (Some(w), Some(h), Some(scale), Some(pf_u32)) = (
                le_u32(v, 12),
                le_u32(v, 16),
                le_u32(v, 20),
                le_u32(v, 24),
            ) else {
                continue;
            };
            if w == 0 || h == 0 {
                continue;
            }
            let pix_fmt = pf_u32.to_le_bytes();
            let name_slice = &v[40..168];
            let nul = name_slice.iter().position(|&b| b == 0).unwrap_or(name_slice.len());
            let Ok(name) = std::str::from_utf8(&name_slice[..nul]) else { continue };
            if name.is_empty() {
                continue;
            }

            if let Some(mlec_rel) = v[168..].windows(4).position(|win| win == b"MLEC") {
                let mlec = 168 + mlec_rel;
                let decoded_opt = decode_mlec_pixels(v, mlec, w as usize, h as usize, &pix_fmt);
                let decoded = decoded_opt.is_some();
                if name.starts_with("ZZZZPackedAsset") {
                    let bgra = decoded_opt.unwrap_or_else(|| {
                        vec![0u8; (w as usize).saturating_mul(h as usize).saturating_mul(4)]
                    });
                    let img = CarImage {
                        width: w,
                        height: h,
                        scale,
                        bgra,
                    };
                    if let Some(kb) = get_block(key_id as usize) {
                        let key_vec = kb.to_vec();
                        let should_insert = atlases_by_key
                            .get(&key_vec)
                            .is_none_or(|prev| decoded && prev.bgra.iter().all(|&b| b == 0));
                        if should_insert {
                            atlases_by_key.insert(key_vec, img);
                        }
                    }
                } else {
                    let bgra = decoded_opt.unwrap_or_else(|| {
                        vec![0u8; (w as usize).saturating_mul(h as usize).saturating_mul(4)]
                    });
                    let img = CarImage {
                        width: w,
                        height: h,
                        scale,
                        bgra,
                    };
                    insert_car_image(&mut out, name, img, decoded);
                }
            } else if let Some(inlk_rel) = v[168..].windows(4).position(|win| win == b"KLNI") {
                // Packed-atlas internal link ('INLK' little-endian = "KLNI")
                let inlk = 168 + inlk_rel;
                if inlk + 28 <= v.len() && !key_attrs.is_empty() {
                    let (Some(rx), Some(ry), Some(rw), Some(rh)) = (
                        le_u32(v, inlk + 8),
                        le_u32(v, inlk + 12),
                        le_u32(v, inlk + 16),
                        le_u32(v, inlk + 20),
                    ) else {
                        continue;
                    };
                    let ref_len = le_u16(v, inlk + 26).unwrap_or(0) as usize;
                    let pairs_start = inlk + 30;
                    if pairs_start + ref_len <= v.len() {
                        let mut attr_vals: HashMap<u16, u16> = HashMap::new();
                        let mut q = pairs_start;
                        while q + 4 <= pairs_start + ref_len {
                            let a = le_u16(v, q).unwrap_or(0);
                            let val = le_u16(v, q + 2).unwrap_or(0);
                            if a == 0 && val == 0 {
                                break;
                            }
                            attr_vals.insert(a, val);
                            q += 4;
                        }
                        let mut target_key = Vec::with_capacity(key_attrs.len() * 2);
                        for &attr in &key_attrs {
                            let val = attr_vals.get(&attr).copied().unwrap_or(0);
                            target_key.extend_from_slice(&val.to_le_bytes());
                        }
                        pending_links.push(PendingLink {
                            name: name.to_string(),
                            scale,
                            x: rx,
                            y: ry,
                            w: rw,
                            h: rh,
                            target_key,
                        });
                    }
                }
            }
        }
    }

    // Resolve packed-atlas sub-images
    for link in pending_links {
        let Some(atlas) = atlases_by_key.get(&link.target_key) else {
            continue;
        };
        let (x, y_cg, w, h) = (link.x as usize, link.y as usize, link.w as usize, link.h as usize);
        if w == 0
            || h == 0
            || x + w > atlas.width as usize
            || y_cg + h > atlas.height as usize
        {
            continue;
        }
        // CoreUI INLK rect origin is bottom-left (CoreGraphics y-up); convert to top-down row index.
        let y_top = (atlas.height as usize) - (y_cg + h);
        let mut bgra = vec![0u8; w * h * 4];
        let aw = atlas.width as usize;
        for row in 0..h {
            let src_off = ((y_top + row) * aw + x) * 4;
            let dst_off = row * w * 4;
            bgra[dst_off..dst_off + w * 4].copy_from_slice(&atlas.bgra[src_off..src_off + w * 4]);
        }
        let link_decoded = !bgra.iter().all(|&b| b == 0);
        insert_car_image(
            &mut out,
            &link.name,
            CarImage {
                width: link.w,
                height: link.h,
                scale: link.scale,
                bgra,
            },
            link_decoded,
        );
    }

    out
}

/// Load decoded bitmap/packed-atlas images from `<bundle_root>/Contents/Resources/Assets.car`.
pub fn load_bundle_car_images(bundle_root: &Path) -> HashMap<String, CarImage> {
    let path = bundle_root.join("Contents/Resources/Assets.car");
    match std::fs::read(path) {
        Ok(bytes) => parse_car_images(&bytes),
        Err(_) => HashMap::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_or_invalid_car_returns_empty_map() {
        assert!(parse_car_named_colors(b"").is_empty());
        assert!(parse_car_named_colors(b"NOTABOM!000000000000000000000000").is_empty());
        assert!(parse_car_images(b"").is_empty());
        assert!(parse_car_images(b"NOTABOM!000000000000000000000000").is_empty());
    }

    fn raw_lzfse_stream(data: &[u8]) -> Vec<u8> {
        let mut s = Vec::with_capacity(data.len() + 12);
        s.extend_from_slice(b"bvx-");
        s.extend_from_slice(&(data.len() as u32).to_le_bytes());
        s.extend_from_slice(data);
        s.extend_from_slice(b"bvx$");
        s
    }

    fn dmp2_fixture(method: u8, w: u16, h: u16, pf: u8, desc: Option<u32>, body: &[u8]) -> Vec<u8> {
        let outer_len = (12 + if desc.is_some() { 4 } else { 0 } + body.len()) as u64;
        let mut out = Vec::new();
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&(pf as u32).to_le_bytes());
        out.extend_from_slice(&outer_len.to_le_bytes());
        out.extend_from_slice(b"dmp2");
        out.push(method);
        out.push(1);
        out.push(10);
        out.push(pf);
        out.extend_from_slice(&w.to_le_bytes());
        out.extend_from_slice(&h.to_le_bytes());
        if let Some(d) = desc {
            out.extend_from_slice(&d.to_le_bytes());
        }
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn wide_to_u8_clamps_and_scales() {
        assert_eq!(wide_to_u8((-50i16) as u16), 0);
        assert_eq!(wide_to_u8(0), 0);
        assert_eq!(wide_to_u8(5000), 128);
        assert_eq!(wide_to_u8(10000), 255);
        assert_eq!(wide_to_u8(12000), 255);
    }

    #[test]
    fn dmp2_raw_lossless_default_and_palette() {
        // Method 1: Raw
        let raw_src = dmp2_fixture(1, 1, 1, 2, None, &[0x12, 0x34]);
        assert_eq!(decode_deepmap2(&raw_src, 1, 1).unwrap(), vec![0x12, 0x34]);

        // Method 3: Lossless
        let px = [1u8, 2, 3, 4, 5, 6, 7, 8];
        let lzfse_px = raw_lzfse_stream(&px);
        let lossless_src = dmp2_fixture(3, 2, 1, 4, Some(lzfse_px.len() as u32), &lzfse_px);
        assert_eq!(decode_deepmap2(&lossless_src, 2, 1).unwrap(), px);

        // Method 2: Default (8-bit BGRA)
        let def_raw = [
            255u8, 255, // alpha
            0, // predictor 0
            0, 0, 0, 0, 0, 0, // high-byte plane
            20, 0, 0, 40, 0, 0, // low/sign plane: Y=10 and Y=20
            0, // <16-byte alignment padding
        ];
        let lzfse_def = raw_lzfse_stream(&def_raw);
        let def_src = dmp2_fixture(2, 2, 1, 4, Some(lzfse_def.len() as u32), &lzfse_def);
        assert_eq!(
            decode_deepmap2(&def_src, 2, 1).unwrap(),
            vec![10, 10, 10, 255, 20, 20, 20, 255]
        );

        // Method 2: Default (16-bit WBGR / pf=20)
        let def_wbgr = [
            255u8, 255,
            0,
            2, 1, 0, 2, 1, 0,
            0x10, 0xfd, 0x14, 0x10, 0xfd, 0x14,
            0,
        ];
        let lzfse_wbgr = raw_lzfse_stream(&def_wbgr);
        let wbgr_src = dmp2_fixture(2, 2, 1, 20, Some(lzfse_wbgr.len() as u32), &lzfse_wbgr);
        let got_wbgr = decode_deepmap2(&wbgr_src, 2, 1).unwrap();
        let px0 = [
            u16::from_le_bytes([got_wbgr[0], got_wbgr[1]]),
            u16::from_le_bytes([got_wbgr[2], got_wbgr[3]]),
            u16::from_le_bytes([got_wbgr[4], got_wbgr[5]]),
            u16::from_le_bytes([got_wbgr[6], got_wbgr[7]]),
        ];
        assert_eq!(px0, [9922, 5352, 0, 10000]);

        // Method 4: Palette (raw LZVN indices)
        let indices = [0xe4u8, 0, 1, 1, 0, 0x06, 0, 0];
        let mut pal_body = vec![10, 20, 30, 40, 50, 60, 70, 80];
        pal_body.extend_from_slice(&(indices.len() as u32).to_le_bytes());
        pal_body.extend_from_slice(&indices);
        let pal_src = dmp2_fixture(4, 2, 2, 4, Some(2 | (4 << 16)), &pal_body);
        assert_eq!(
            decode_deepmap2(&pal_src, 2, 2).unwrap(),
            vec![10, 20, 30, 40, 50, 60, 70, 80, 50, 60, 70, 80, 10, 20, 30, 40]
        );

        // Method 4: Palette with separate alpha plane
        let sep_stream = raw_lzfse_stream(&[255, 128, 0, 1]);
        let mut sep_body = vec![10, 20, 30, 0, 40, 50, 60, 0];
        sep_body.extend_from_slice(&(sep_stream.len() as u32).to_le_bytes());
        sep_body.extend_from_slice(&sep_stream);
        let sep_src = dmp2_fixture(4, 2, 1, 4, Some(2 | (3 << 16)), &sep_body);
        assert_eq!(
            decode_deepmap2(&sep_src, 2, 1).unwrap(),
            vec![10, 20, 30, 255, 40, 50, 60, 128]
        );
    }

    #[test]
    fn decode_qlab_assets_car_if_present() {
        let p = Path::new("/home/okuu/distroshelf/archeon/.local/share/macrun/prefixes/streaming/Applications/QLab.app");
        if !p.join("Contents/Resources/Assets.car").exists() {
            return;
        }
        let imgs = load_bundle_car_images(p);
        assert!(
            imgs.len() >= 100,
            "expected >=100 decoded images from QLab Assets.car, got {}",
            imgs.len()
        );
        for key in ["audio", "document-large", "x-circle", "AppIconNoSquircle", "AppIconDevNoSquircle"] {
            let img = imgs
                .get(key)
                .unwrap_or_else(|| panic!("missing decoded car image '{key}' (total={})", imgs.len()));
            assert!(img.width > 0 && img.height > 0);
            if key.starts_with("AppIcon") {
                assert_eq!((img.width, img.height), (1024, 1024), "unexpected size for '{key}'");
            }
            assert_eq!(img.bgra.len(), (img.width * img.height * 4) as usize);
            assert!(img.bgra.iter().any(|&b| b != 0), "image '{key}' decoded all zeros");
        }
    }
}
