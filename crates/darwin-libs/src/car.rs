//! Minimal Apple `BOMStore` / `Assets.car` reader for named colors (`+[NSColor colorNamed:]`).
//!
//! Reads the `RENDITIONS` B-tree in `<bundle>/Contents/Resources/Assets.car` and extracts all
//! `RLOC` (`COLR`) color renditions into a `HashMap<String, [f64; 4]>` (RGBA in `0.0..=1.0`).

use std::collections::HashMap;
use std::path::Path;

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_or_invalid_car_returns_empty_map() {
        assert!(parse_car_named_colors(b"").is_empty());
        assert!(parse_car_named_colors(b"NOTABOM!000000000000000000000000").is_empty());
    }
}
