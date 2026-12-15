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
            // 16-bit per channel (8 bytes/pixel) -> downscale high byte to 8-bit BGRA
            let need = npix.checked_mul(8)?;
            if raw.len() < need {
                return None;
            }
            let mut out = vec![0u8; npix * 4];
            for i in 0..npix {
                out[i * 4] = raw[i * 8 + 1];
                out[i * 4 + 1] = raw[i * 8 + 3];
                out[i * 4 + 2] = raw[i * 8 + 5];
                out[i * 4 + 3] = raw[i * 8 + 7];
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
            // Deepmap2 ("dmp2"): encoding 0x03 is direct LZFSE-compressed pixel buffer (no palette/plane split)
            let dmp2_pos = payload.windows(4).position(|w| w == b"dmp2")?;
            let enc_kind = *payload.get(dmp2_pos + 4)?;
            if enc_kind != 0x03 {
                return None;
            }
            let bvx_rel = payload[dmp2_pos..]
                .windows(4)
                .position(|w| w == b"bvx2" || w == b"bvxn" || w == b"bvx-" || w == b"bvx1")?;
            let stream = &payload[dmp2_pos + bvx_rel..];
            let raw = crate::lzfse::decompress(stream, expected_raw.saturating_add(4096))?;
            if raw.len() != expected_raw {
                return None;
            }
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

fn insert_car_image(out: &mut HashMap<String, CarImage>, name: &str, img: CarImage) {
    let stem = canonical_stem(name);
    // Prefer @1x (scale=100) or higher-res @2x if not yet present; always keep exact name too
    if !stem.is_empty() && stem != name {
        let replace = out
            .get(&stem)
            .is_none_or(|prev| img.scale == 200 && prev.scale != 200);
        if replace {
            out.insert(stem, img.clone());
        }
    }
    out.entry(name.to_string()).or_insert(img);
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
                let bgra = decode_mlec_pixels(v, mlec, w as usize, h as usize, &pix_fmt)
                    .unwrap_or_else(|| vec![0u8; (w as usize).saturating_mul(h as usize).saturating_mul(4)]);
                let img = CarImage {
                    width: w,
                    height: h,
                    scale,
                    bgra,
                };
                if name.starts_with("ZZZZPackedAsset") {
                    if let Some(kb) = get_block(key_id as usize) {
                        atlases_by_key.insert(kb.to_vec(), img);
                    }
                } else {
                    insert_car_image(&mut out, name, img);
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
        insert_car_image(
            &mut out,
            &link.name,
            CarImage {
                width: link.w,
                height: link.h,
                scale: link.scale,
                bgra,
            },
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
        for key in ["audio", "document-large", "x-circle"] {
            let img = imgs
                .get(key)
                .unwrap_or_else(|| panic!("missing decoded car image '{key}' (total={})", imgs.len()));
            assert!(img.width > 0 && img.height > 0);
            assert_eq!(img.bgra.len(), (img.width * img.height * 4) as usize);
            assert!(img.bgra.iter().any(|&b| b != 0), "image '{key}' decoded all zeros");
        }
    }
}
