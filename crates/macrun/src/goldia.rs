//! `macrun goldia` — Golden macOS API Conformance Runner & JSON/PNG Diff Engine.
//!
//! Executes a real Xcode-compiled `Goldia.app` (`x86_64-apple-macos11.0`) on Linux under `macrun`,
//! then diffs every recorded JSON probe metric (ABI struct sizes/offsets, integer/float/string/hex
//! outputs, ordered callback traces) and rendered PNG frame (pixel RMSE + 8×8-block SSIM + diff
//! heatmap PNGs) against the ground-truth `golden-baseline/` recorded on a real x86_64 Mac.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::{Duration, Instant};

use darwin_gui::coregraphics::decode_png_bgra;

// ============================================================================
// 1. Minimal RFC-8259 JSON Parser (Zero External Crate Dependencies)
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
pub enum JsonVal {
    Null,
    Bool(bool),
    Number(f64),
    Str(String),
    Array(Vec<JsonVal>),
    Object(BTreeMap<String, JsonVal>),
}

impl JsonVal {
    pub fn as_obj(&self) -> Option<&BTreeMap<String, JsonVal>> {
        match self {
            Self::Object(m) => Some(m),
            _ => None,
        }
    }

    pub fn as_arr(&self) -> Option<&[JsonVal]> {
        match self {
            Self::Array(a) => Some(a),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Self::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Number(n) => Some(*n as i64),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

struct JsonParser<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> JsonParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.src.len() && matches!(self.src[self.pos], b' ' | b'\t' | b'\r' | b'\n') {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.src.get(self.pos).copied()
    }

    fn parse_value(&mut self) -> Result<JsonVal, String> {
        let Some(ch) = self.peek() else {
            return Err("unexpected EOF in JSON".to_string());
        };
        match ch {
            b'{' => self.parse_object(),
            b'[' => self.parse_array(),
            b'"' => self.parse_string().map(JsonVal::Str),
            b't' => self.expect_ident(b"true", JsonVal::Bool(true)),
            b'f' => self.expect_ident(b"false", JsonVal::Bool(false)),
            b'n' => self.expect_ident(b"null", JsonVal::Null),
            b'-' | b'0'..=b'9' => self.parse_number(),
            other => Err(format!("unexpected byte '{}' at offset {}", other as char, self.pos)),
        }
    }

    fn expect_ident(&mut self, kw: &[u8], val: JsonVal) -> Result<JsonVal, String> {
        if self.src.get(self.pos..self.pos + kw.len()) == Some(kw) {
            self.pos += kw.len();
            Ok(val)
        } else {
            Err(format!("invalid JSON literal at offset {}", self.pos))
        }
    }

    fn parse_string(&mut self) -> Result<String, String> {
        self.skip_ws();
        if self.src.get(self.pos) != Some(&b'"') {
            return Err(format!("expected '\"' at offset {}", self.pos));
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.src.len() {
            let b = self.src[self.pos];
            self.pos += 1;
            if b == b'"' {
                return Ok(out);
            }
            if b == b'\\' {
                let Some(&esc) = self.src.get(self.pos) else {
                    return Err("unterminated escape in JSON string".to_string());
                };
                self.pos += 1;
                match esc {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000c}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hex_slice = self
                            .src
                            .get(self.pos..self.pos + 4)
                            .ok_or_else(|| "short \\uXXXX escape".to_string())?;
                        let hex_str = std::str::from_utf8(hex_slice)
                            .map_err(|_| "invalid hex in \\uXXXX".to_string())?;
                        let cp = u32::from_str_radix(hex_str, 16)
                            .map_err(|_| "invalid hex digits in \\uXXXX".to_string())?;
                        self.pos += 4;
                        if let Some(c) = char::from_u32(cp) {
                            out.push(c);
                        } else {
                            out.push('\u{FFFD}');
                        }
                    }
                    other => out.push(other as char),
                }
            } else {
                // Reconstruct full UTF-8 codepoint starting at `b`
                let start = self.pos - 1;
                let width = if b < 0x80 {
                    1
                } else if (b & 0xE0) == 0xC0 {
                    2
                } else if (b & 0xF0) == 0xE0 {
                    3
                } else {
                    4
                };
                let end = (start + width).min(self.src.len());
                let s = String::from_utf8_lossy(&self.src[start..end]);
                out.push_str(&s);
                self.pos = end;
            }
        }
        Err("unterminated JSON string".to_string())
    }

    fn parse_number(&mut self) -> Result<JsonVal, String> {
        let start = self.pos;
        if self.src.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        while self.pos < self.src.len()
            && matches!(self.src[self.pos], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
        {
            self.pos += 1;
        }
        let s = std::str::from_utf8(&self.src[start..self.pos])
            .map_err(|_| "invalid UTF-8 in number".to_string())?;
        let n = s
            .parse::<f64>()
            .map_err(|e| format!("invalid JSON number '{s}': {e}"))?;
        Ok(JsonVal::Number(n))
    }

    fn parse_array(&mut self) -> Result<JsonVal, String> {
        self.pos += 1; // '['
        let mut arr = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(JsonVal::Array(arr));
        }
        loop {
            arr.push(self.parse_value()?);
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(JsonVal::Array(arr));
                }
                _ => return Err(format!("expected ',' or ']' at offset {}", self.pos)),
            }
        }
    }

    fn parse_object(&mut self) -> Result<JsonVal, String> {
        self.pos += 1; // '{'
        let mut map = BTreeMap::new();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(JsonVal::Object(map));
        }
        loop {
            let key = self.parse_string()?;
            if self.peek() != Some(b':') {
                return Err(format!("expected ':' after key '{key}' at offset {}", self.pos));
            }
            self.pos += 1;
            let val = self.parse_value()?;
            map.insert(key, val);
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(JsonVal::Object(map));
                }
                _ => return Err(format!("expected ',' or '}}' at offset {}", self.pos)),
            }
        }
    }
}

pub fn parse_json(text: &str) -> Result<JsonVal, String> {
    let mut p = JsonParser {
        src: text.as_bytes(),
        pos: 0,
    };
    let v = p.parse_value()?;
    p.skip_ws();
    if p.pos != p.src.len() {
        return Err(format!("trailing characters at offset {}", p.pos));
    }
    Ok(v)
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

// ============================================================================
// 2. PNG Frame Decoder, Pure-Rust Heatmap PNG Encoder, RMSE & Block-SSIM
// ============================================================================

#[derive(Debug, Clone)]
pub struct FrameDiffMetrics {
    pub scene: String,
    pub width: u32,
    pub height: u32,
    pub rmse: f64,
    pub ssim: f64,
    pub max_channel_delta: u8,
    pub passed: bool,
    pub heatmap_path: Option<PathBuf>,
}

fn crc32_png(chunk_type: &[u8; 4], data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &b in chunk_type.iter().chain(data.iter()) {
        crc ^= b as u32;
        for _ in 0..8 {
            if (crc & 1) != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn adler32_zlib(data: &[u8]) -> u32 {
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn write_png_chunk(out: &mut Vec<u8>, chunk_type: &[u8; 4], payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(chunk_type);
    out.extend_from_slice(payload);
    out.extend_from_slice(&crc32_png(chunk_type, payload).to_be_bytes());
}

/// Pure-Rust valid RGBA8 PNG encoder using RFC-1950 stored deflate blocks (zero external deps).
pub fn encode_png_rgba(width: u32, height: u32, rgba: &[u8]) -> Vec<u8> {
    let row_bytes = (width as usize) * 4;
    assert!(rgba.len() >= row_bytes * (height as usize));

    let mut raw_scanlines = Vec::with_capacity((row_bytes + 1) * (height as usize));
    for y in 0..(height as usize) {
        raw_scanlines.push(0u8); // Filter type 0 (None)
        let start = y * row_bytes;
        raw_scanlines.extend_from_slice(&rgba[start..start + row_bytes]);
    }

    // Wrap in zlib stream (CMF=0x78, FLG=0x01) + stored deflate blocks (max 65535 bytes each) + Adler32
    let mut zlib = Vec::with_capacity(raw_scanlines.len() + 64);
    zlib.extend_from_slice(&[0x78, 0x01]);
    let chunks: Vec<&[u8]> = if raw_scanlines.is_empty() {
        vec![&[][..]]
    } else {
        raw_scanlines.chunks(65_535).collect()
    };
    for (idx, blk) in chunks.iter().enumerate() {
        let is_last = idx + 1 == chunks.len();
        zlib.push(if is_last { 0x01 } else { 0x00 });
        let len = blk.len() as u16;
        zlib.extend_from_slice(&len.to_le_bytes());
        zlib.extend_from_slice(&(!len).to_le_bytes());
        zlib.extend_from_slice(blk);
    }
    zlib.extend_from_slice(&adler32_zlib(&raw_scanlines).to_be_bytes());

    let mut png = Vec::with_capacity(zlib.len() + 64);
    png.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit Truecolor with alpha (RGBA)
    write_png_chunk(&mut png, b"IHDR", &ihdr);
    write_png_chunk(&mut png, b"IDAT", &zlib);
    write_png_chunk(&mut png, b"IEND", &[]);
    png
}

/// Pure-Rust fallback decoder for stored-deflate RGBA8 PNGs (when libpng is absent or in unit tests).
fn decode_stored_png_bgra(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.len() < 33 || &bytes[0..8] != b"\x89PNG\r\n\x1a\n" {
        return None;
    }
    let mut off = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut idat = Vec::new();
    while off + 12 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[off..off + 4].try_into().ok()?) as usize;
        let ctype = &bytes[off + 4..off + 8];
        let data_start = off + 8;
        let data_end = data_start.checked_add(len)?;
        if data_end + 4 > bytes.len() {
            return None;
        }
        let payload = &bytes[data_start..data_end];
        if ctype == b"IHDR" && payload.len() >= 13 {
            width = u32::from_be_bytes(payload[0..4].try_into().ok()?);
            height = u32::from_be_bytes(payload[4..8].try_into().ok()?);
            if payload[8] != 8 || payload[9] != 6 {
                return None;
            }
        } else if ctype == b"IDAT" {
            idat.extend_from_slice(payload);
        } else if ctype == b"IEND" {
            break;
        }
        off = data_end + 4;
    }
    if width == 0 || height == 0 || idat.len() < 7 {
        return None;
    }
    let mut zpos = 2usize;
    let mut raw = Vec::new();
    while zpos < idat.len().saturating_sub(4) {
        let hdr = idat[zpos];
        if (hdr & 0x06) != 0 {
            return None; // compressed block — handled by libpng path
        }
        if zpos + 5 > idat.len() {
            return None;
        }
        let blen = u16::from_le_bytes([idat[zpos + 1], idat[zpos + 2]]) as usize;
        zpos += 5;
        if zpos + blen > idat.len() {
            return None;
        }
        raw.extend_from_slice(&idat[zpos..zpos + blen]);
        zpos += blen;
        if (hdr & 1) != 0 {
            break;
        }
    }
    let row = (width as usize) * 4;
    if raw.len() < (row + 1) * (height as usize) {
        return None;
    }
    let mut bgra = Vec::with_capacity(row * (height as usize));
    for y in 0..(height as usize) {
        let base = y * (row + 1);
        if raw[base] != 0 {
            return None;
        }
        for px in raw[base + 1..base + 1 + row].chunks_exact(4) {
            bgra.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
    }
    Some((width, height, bgra))
}

pub fn decode_png_any_bgra(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    decode_png_bgra(bytes).or_else(|| decode_stored_png_bgra(bytes))
}

/// Compute luminance 8×8-block SSIM (`0.0..=1.0`), RGB RMSE (`0.0..=255.0`), and optional diff heatmap PNG.
pub fn compare_png_frames(
    scene: &str,
    golden_png: &[u8],
    actual_png: &[u8],
    ssim_min: f64,
    heatmap_out: Option<&Path>,
) -> Result<FrameDiffMetrics, String> {
    let (gw, gh, g_bgra) = decode_png_any_bgra(golden_png)
        .ok_or_else(|| format!("failed to decode golden PNG for '{scene}'"))?;
    let (aw, ah, a_bgra) = decode_png_any_bgra(actual_png)
        .ok_or_else(|| format!("failed to decode actual PNG for '{scene}'"))?;

    if gw != aw || gh != ah {
        return Ok(FrameDiffMetrics {
            scene: scene.to_string(),
            width: aw,
            height: ah,
            rmse: 255.0,
            ssim: 0.0,
            max_channel_delta: 255,
            passed: false,
            heatmap_path: None,
        });
    }

    let w = gw as usize;
    let h = gh as usize;
    let npix = (w * h).max(1);
    let mut sq_err_sum = 0.0f64;
    let mut max_delta = 0u8;
    let mut g_luma = vec![0.0f64; npix];
    let mut a_luma = vec![0.0f64; npix];
    let mut heat_rgba = if heatmap_out.is_some() {
        vec![0u8; npix * 4]
    } else {
        Vec::new()
    };

    for i in 0..npix {
        let gb = g_bgra[i * 4];
        let gg = g_bgra[i * 4 + 1];
        let gr = g_bgra[i * 4 + 2];
        let ab = a_bgra[i * 4];
        let ag = a_bgra[i * 4 + 1];
        let ar = a_bgra[i * 4 + 2];

        let dr = gr.abs_diff(ar);
        let dg = gg.abs_diff(ag);
        let db = gb.abs_diff(ab);
        let dmax = dr.max(dg).max(db);
        max_delta = max_delta.max(dmax);
        sq_err_sum += (dr as f64).powi(2) + (dg as f64).powi(2) + (db as f64).powi(2);

        g_luma[i] = 0.299 * (gr as f64) + 0.587 * (gg as f64) + 0.114 * (gb as f64);
        a_luma[i] = 0.299 * (ar as f64) + 0.587 * (ag as f64) + 0.114 * (ab as f64);

        if !heat_rgba.is_empty() {
            if dmax <= 2 {
                // Dim grayscale preview of matching pixels
                let gray = (g_luma[i] * 0.35) as u8;
                heat_rgba[i * 4] = gray;
                heat_rgba[i * 4 + 1] = gray;
                heat_rgba[i * 4 + 2] = gray;
                heat_rgba[i * 4 + 3] = 255;
            } else {
                // Amplified hot red/amber heatmap for differing pixels
                let amp = (dmax as u16 * 4).min(255) as u8;
                heat_rgba[i * 4] = 255;
                heat_rgba[i * 4 + 1] = 255u8.saturating_sub(amp);
                heat_rgba[i * 4 + 2] = 0;
                heat_rgba[i * 4 + 3] = 255;
            }
        }
    }

    let rmse = (sq_err_sum / ((npix * 3) as f64)).sqrt();

    // 8×8 window SSIM over luminance plane (Wang et al. 2004: C1=(0.01*255)^2, C2=(0.03*255)^2)
    let c1 = 6.5025f64;
    let c2 = 58.5225f64;
    let mut ssim_sum = 0.0f64;
    let mut blocks = 0usize;
    let step = 8usize;
    let mut by = 0usize;
    while by < h {
        let bh = (by + step).min(h) - by;
        let mut bx = 0usize;
        while bx < w {
            let bw = (bx + step).min(w) - bx;
            let n = (bw * bh) as f64;
            let mut sum_x = 0.0;
            let mut sum_y = 0.0;
            for yy in by..by + bh {
                for xx in bx..bx + bw {
                    let idx = yy * w + xx;
                    sum_x += g_luma[idx];
                    sum_y += a_luma[idx];
                }
            }
            let mx = sum_x / n;
            let my = sum_y / n;
            let mut var_x = 0.0;
            let mut var_y = 0.0;
            let mut cov = 0.0;
            for yy in by..by + bh {
                for xx in bx..bx + bw {
                    let idx = yy * w + xx;
                    let dx = g_luma[idx] - mx;
                    let dy = a_luma[idx] - my;
                    var_x += dx * dx;
                    var_y += dy * dy;
                    cov += dx * dy;
                }
            }
            var_x /= n;
            var_y /= n;
            cov /= n;
            let num = (2.0 * mx * my + c1) * (2.0 * cov + c2);
            let den = (mx * mx + my * my + c1) * (var_x + var_y + c2);
            ssim_sum += if den > 0.0 { num / den } else { 1.0 };
            blocks += 1;
            bx += step;
        }
        by += step;
    }
    let ssim = if blocks > 0 {
        (ssim_sum / (blocks as f64)).clamp(-1.0, 1.0)
    } else {
        1.0
    };

    let passed = ssim >= ssim_min;
    let mut saved_heatmap = None;
    if let Some(dir) = heatmap_out {
        if max_delta > 0 {
            let _ = fs::create_dir_all(dir);
            let hp = dir.join(format!("{scene}_diff.png"));
            let png_bytes = encode_png_rgba(gw, gh, &heat_rgba);
            if fs::write(&hp, png_bytes).is_ok() {
                saved_heatmap = Some(hp);
            }
        }
    }

    Ok(FrameDiffMetrics {
        scene: scene.to_string(),
        width: gw,
        height: gh,
        rmse,
        ssim,
        max_channel_delta: max_delta,
        passed,
        heatmap_path: saved_heatmap,
    })
}

// ============================================================================
// 3. Probe & Suite Ground-Truth Conformance Diff Engine
// ============================================================================

#[derive(Debug, Clone)]
pub struct ProbeDiffResult {
    pub suite: String,
    pub name: String,
    pub passed: bool,
    pub actual_status: String,
    pub metric_count: usize,
    pub mismatches: Vec<String>,
    pub frame_diffs: Vec<FrameDiffMetrics>,
}

#[derive(Debug, Clone)]
pub struct SuiteDiffResult {
    pub suite: String,
    pub total_probes: usize,
    pub passed_probes: usize,
    pub failed_probes: usize,
    pub probes: Vec<ProbeDiffResult>,
}

#[derive(Debug, Clone)]
pub struct ConformanceReport {
    pub baseline_dir: PathBuf,
    pub actual_dir: PathBuf,
    pub baseline_os: String,
    pub actual_os: String,
    pub total_probes: usize,
    pub passed_probes: usize,
    pub failed_probes: usize,
    pub suites: Vec<SuiteDiffResult>,
}

impl ConformanceReport {
    pub fn pass_rate_pct(&self) -> f64 {
        if self.total_probes == 0 {
            0.0
        } else {
            100.0 * (self.passed_probes as f64) / (self.total_probes as f64)
        }
    }

    pub fn all_passed(&self) -> bool {
        self.total_probes > 0 && self.failed_probes == 0
    }
}

fn diff_single_metric(
    metric_key: &str,
    g_m: &BTreeMap<String, JsonVal>,
    a_m: &BTreeMap<String, JsonVal>,
    baseline_root: &Path,
    actual_root: &Path,
    ssim_min: f64,
    heatmap_dir: Option<&Path>,
    mismatches: &mut Vec<String>,
    frame_diffs: &mut Vec<FrameDiffMetrics>,
) {
    let g_type = g_m.get("type").and_then(JsonVal::as_str).unwrap_or("unknown");
    let a_type = a_m.get("type").and_then(JsonVal::as_str).unwrap_or("unknown");
    if g_type != a_type {
        mismatches.push(format!("metric '{metric_key}': type mismatch (macOS={g_type}, Linux={a_type})"));
        return;
    }

    match g_type {
        "int" | "uint" => {
            let gv = g_m.get("value").and_then(JsonVal::as_i64);
            let av = a_m.get("value").and_then(JsonVal::as_i64);
            if gv != av {
                mismatches.push(format!("metric '{metric_key}': macOS={gv:?}, Linux={av:?}"));
            }
        }
        "float" => {
            let gv = g_m.get("value").and_then(JsonVal::as_f64).unwrap_or(0.0);
            let av = a_m.get("value").and_then(JsonVal::as_f64).unwrap_or(0.0);
            let eps = g_m.get("eps").and_then(JsonVal::as_f64).unwrap_or(1e-5).max(1e-12);
            if !av.is_finite() || (gv - av).abs() > eps {
                mismatches.push(format!(
                    "metric '{metric_key}': macOS={gv:.6}, Linux={av:.6} (|diff|={:.6} > eps={eps:.6})",
                    (gv - av).abs()
                ));
            }
        }
        "bool" => {
            let gv = g_m.get("value").and_then(JsonVal::as_bool);
            let av = a_m.get("value").and_then(JsonVal::as_bool);
            if gv != av {
                mismatches.push(format!("metric '{metric_key}': macOS={gv:?}, Linux={av:?}"));
            }
        }
        "string" | "hex" => {
            let gv = g_m.get("value").and_then(JsonVal::as_str).unwrap_or("");
            let av = a_m.get("value").and_then(JsonVal::as_str).unwrap_or("");
            if gv != av {
                mismatches.push(format!("metric '{metric_key}': macOS=\"{gv}\", Linux=\"{av}\""));
            }
        }
        "trace" => {
            let ga: Vec<&str> = g_m
                .get("value")
                .and_then(JsonVal::as_arr)
                .map(|v| v.iter().filter_map(JsonVal::as_str).collect())
                .unwrap_or_default();
            let aa: Vec<&str> = a_m
                .get("value")
                .and_then(JsonVal::as_arr)
                .map(|v| v.iter().filter_map(JsonVal::as_str).collect())
                .unwrap_or_default();
            if ga != aa {
                mismatches.push(format!("trace '{metric_key}': macOS={ga:?}, Linux={aa:?}"));
            }
        }
        "image" => {
            let rel = g_m.get("value").and_then(JsonVal::as_str).unwrap_or("");
            let scene = Path::new(rel)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(metric_key);
            let gp = baseline_root.join(rel);
            let ap = actual_root.join(a_m.get("value").and_then(JsonVal::as_str).unwrap_or(rel));
            match (fs::read(&gp), fs::read(&ap)) {
                (Ok(gb), Ok(ab)) => match compare_png_frames(scene, &gb, &ab, ssim_min, heatmap_dir) {
                    Ok(fm) => {
                        if !fm.passed {
                            mismatches.push(format!(
                                "frame '{scene}': SSIM {:.4} < {:.4} (RMSE={:.2}, max_delta={})",
                                fm.ssim, ssim_min, fm.rmse, fm.max_channel_delta
                            ));
                        }
                        frame_diffs.push(fm);
                    }
                    Err(e) => mismatches.push(format!("frame '{scene}': {e}")),
                },
                (Err(e), _) => mismatches.push(format!("missing golden frame {}: {e}", gp.display())),
                (_, Err(e)) => mismatches.push(format!("missing Linux frame {}: {e}", ap.display())),
            }
        }
        _ => {}
    }
}

pub fn verify_directories(
    baseline_dir: &Path,
    actual_dir: &Path,
    suite_filter: Option<&str>,
    probe_filter: Option<&str>,
    ssim_min: f64,
    heatmap_dir: Option<&Path>,
) -> Result<ConformanceReport, String> {
    let base_probes_dir = baseline_dir.join("probes");
    if !base_probes_dir.is_dir() {
        return Err(format!(
            "golden baseline probes directory not found at {}",
            base_probes_dir.display()
        ));
    }

    let read_os = |dir: &Path| -> String {
        fs::read_to_string(dir.join("manifest.json"))
            .ok()
            .and_then(|t| parse_json(&t).ok())
            .and_then(|j| {
                let o = j.as_obj()?;
                let sys = o.get("sysname").and_then(JsonVal::as_str).unwrap_or("unknown");
                let ver = o.get("os_version").and_then(JsonVal::as_str).unwrap_or("");
                Some(format!("{sys} ({ver})"))
            })
            .unwrap_or_else(|| "unknown".to_string())
    };

    let mut suite_files: Vec<PathBuf> = fs::read_dir(&base_probes_dir)
        .map_err(|e| format!("failed to read {}: {e}", base_probes_dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
        .collect();
    suite_files.sort();

    let mut suites = Vec::new();
    let mut total_probes = 0usize;
    let mut passed_probes = 0usize;
    let mut failed_probes = 0usize;

    for g_path in suite_files {
        let suite_name = g_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown")
            .to_string();
        if let Some(sf) = suite_filter {
            if !sf.is_empty() && sf != "all" && !suite_name.contains(sf) {
                continue;
            }
        }

        let g_text = fs::read_to_string(&g_path)
            .map_err(|e| format!("failed to read {}: {e}", g_path.display()))?;
        let g_doc = parse_json(&g_text)?;
        let g_probes = g_doc
            .as_obj()
            .and_then(|o| o.get("probes"))
            .and_then(JsonVal::as_arr)
            .ok_or_else(|| format!("malformed golden suite JSON {}", g_path.display()))?;

        let a_path = actual_dir.join("probes").join(format!("{suite_name}.json"));
        let a_doc_opt = fs::read_to_string(&a_path).ok().and_then(|t| parse_json(&t).ok());
        let mut actual_map: BTreeMap<String, &BTreeMap<String, JsonVal>> = BTreeMap::new();
        let mut suite_crash_msg: Option<String> = None;

        if let Some(ref ad) = a_doc_opt {
            if let Some(ao) = ad.as_obj() {
                if let Some(code) = ao.get("crash_exit_code").and_then(JsonVal::as_i64) {
                    suite_crash_msg = Some(format!("Linux suite child crashed with exit code {code}"));
                }
                if let Some(arr) = ao.get("probes").and_then(JsonVal::as_arr) {
                    for item in arr {
                        if let Some(po) = item.as_obj() {
                            if let Some(n) = po.get("name").and_then(JsonVal::as_str) {
                                actual_map.insert(n.to_string(), po);
                            }
                        }
                    }
                }
            }
        }

        let mut suite_probe_results = Vec::new();
        let mut s_passed = 0usize;
        let mut s_failed = 0usize;

        for gp in g_probes {
            let Some(g_obj) = gp.as_obj() else { continue };
            let pname = g_obj.get("name").and_then(JsonVal::as_str).unwrap_or("?");
            if pname == "_suite_process_" {
                continue;
            }
            if let Some(pf) = probe_filter {
                if !pf.is_empty() && !pname.contains(pf) {
                    continue;
                }
            }

            let mut mismatches = Vec::new();
            let mut frame_diffs = Vec::new();
            let g_metrics = g_obj.get("metrics").and_then(JsonVal::as_obj);
            let metric_count = g_metrics.map_or(0, BTreeMap::len);

            let actual_status = if let Some(a_obj) = actual_map.get(pname) {
                let st = a_obj
                    .get("status")
                    .and_then(JsonVal::as_str)
                    .unwrap_or("fail")
                    .to_string();
                if st != "pass" {
                    if let Some(fails) = a_obj.get("failures").and_then(JsonVal::as_arr) {
                        for f in fails {
                            if let Some(fs_str) = f.as_str() {
                                mismatches.push(format!("assertion failed on Linux: {fs_str}"));
                            }
                        }
                    }
                    if mismatches.is_empty() {
                        mismatches.push(format!("probe status on Linux was '{st}'"));
                    }
                }

                let a_metrics = a_obj.get("metrics").and_then(JsonVal::as_obj);
                if let Some(gm) = g_metrics {
                    for (mkey, gval) in gm {
                        let Some(gm_obj) = gval.as_obj() else { continue };
                        // Ignore pixels_fnv1a raw byte checksums when an image SSIM metric exists on the same probe
                        if mkey == "pixels_fnv1a" && gm.values().any(|v| {
                            v.as_obj().and_then(|o| o.get("type")).and_then(JsonVal::as_str) == Some("image")
                        }) {
                            continue;
                        }
                        match a_metrics.and_then(|am| am.get(mkey)).and_then(JsonVal::as_obj) {
                            Some(am_obj) => diff_single_metric(
                                mkey,
                                gm_obj,
                                am_obj,
                                baseline_dir,
                                actual_dir,
                                ssim_min,
                                heatmap_dir,
                                &mut mismatches,
                                &mut frame_diffs,
                            ),
                            None => mismatches.push(format!("missing recorded metric '{mkey}' on Linux")),
                        }
                    }
                }
                st
            } else {
                let reason = suite_crash_msg
                    .clone()
                    .unwrap_or_else(|| format!("missing from Linux output ({})", a_path.display()));
                mismatches.push(reason);
                "missing".to_string()
            };

            let passed = mismatches.is_empty() && actual_status == "pass";
            if passed {
                s_passed += 1;
            } else {
                s_failed += 1;
            }
            suite_probe_results.push(ProbeDiffResult {
                suite: suite_name.clone(),
                name: pname.to_string(),
                passed,
                actual_status,
                metric_count,
                mismatches,
                frame_diffs,
            });
        }

        total_probes += s_passed + s_failed;
        passed_probes += s_passed;
        failed_probes += s_failed;
        suites.push(SuiteDiffResult {
            suite: suite_name,
            total_probes: s_passed + s_failed,
            passed_probes: s_passed,
            failed_probes: s_failed,
            probes: suite_probe_results,
        });
    }

    Ok(ConformanceReport {
        baseline_dir: baseline_dir.to_path_buf(),
        actual_dir: actual_dir.to_path_buf(),
        baseline_os: read_os(baseline_dir),
        actual_os: read_os(actual_dir),
        total_probes,
        passed_probes,
        failed_probes,
        suites,
    })
}

// ============================================================================
// 4. Markdown & JSON Report Formatters + CLI Runner (`macrun goldia`)
// ============================================================================

pub fn render_markdown_report(rep: &ConformanceReport) -> String {
    let mut md = String::new();
    md.push_str("# Goldia — macOS vs Linux Golden API Conformance Report\n\n");
    md.push_str(&format!("- **macOS Golden Baseline**: `{}` (`{}`)\n", rep.baseline_dir.display(), rep.baseline_os));
    md.push_str(&format!("- **Linux `macrun` Actual**: `{}` (`{}`)\n", rep.actual_dir.display(), rep.actual_os));
    md.push_str(&format!(
        "- **Overall Conformance**: **{}/{} probes passed ({:.1}%)** ({} failed)\n\n",
        rep.passed_probes,
        rep.total_probes,
        rep.pass_rate_pct(),
        rep.failed_probes
    ));

    md.push_str("## Per-Suite Scorecard\n\n");
    md.push_str("| Suite | Passed | Total | Pass % | Status |\n");
    md.push_str("|---|---:|---:|---:|---|\n");
    for s in &rep.suites {
        let pct = if s.total_probes == 0 {
            100.0
        } else {
            100.0 * (s.passed_probes as f64) / (s.total_probes as f64)
        };
        let badge = if s.failed_probes == 0 { "PASS" } else { "DIFF" };
        md.push_str(&format!(
            "| `{}` | {} | {} | {:.1}% | **{}** |\n",
            s.suite, s.passed_probes, s.total_probes, pct, badge
        ));
    }

    let mut any_frames = false;
    for s in &rep.suites {
        for p in &s.probes {
            for f in &p.frame_diffs {
                if !any_frames {
                    md.push_str("\n## Visual Frame SSIM & RMSE Comparison\n\n");
                    md.push_str("| Scene | Size | SSIM | RMSE | Max Channel Delta | Status |\n");
                    md.push_str("|---|---|---:|---:|---:|---|\n");
                    any_frames = true;
                }
                md.push_str(&format!(
                    "| `{}` | {}×{} | {:.4} | {:.2} | {} | **{}** |\n",
                    f.scene,
                    f.width,
                    f.height,
                    f.ssim,
                    f.rmse,
                    f.max_channel_delta,
                    if f.passed { "PASS" } else { "DIFF" }
                ));
            }
        }
    }

    if rep.failed_probes > 0 {
        md.push_str("\n## Discrepancies & Failures\n\n");
        for s in &rep.suites {
            for p in &s.probes {
                if !p.passed {
                    md.push_str(&format!("### `{}::{}` (`{}`)\n", s.suite, p.name, p.actual_status));
                    for m in &p.mismatches {
                        md.push_str(&format!("- {}\n", m));
                    }
                    md.push('\n');
                }
            }
        }
    }
    md
}

pub fn render_json_report(rep: &ConformanceReport) -> String {
    let mut out = String::from("{\n");
    out.push_str(&format!("  \"baseline_dir\": {},\n", json_escape(&rep.baseline_dir.display().to_string())));
    out.push_str(&format!("  \"actual_dir\": {},\n", json_escape(&rep.actual_dir.display().to_string())));
    out.push_str(&format!("  \"total_probes\": {},\n", rep.total_probes));
    out.push_str(&format!("  \"passed_probes\": {},\n", rep.passed_probes));
    out.push_str(&format!("  \"failed_probes\": {},\n", rep.failed_probes));
    out.push_str(&format!("  \"pass_rate_pct\": {:.3},\n", rep.pass_rate_pct()));
    out.push_str("  \"suites\": [\n");
    for (si, s) in rep.suites.iter().enumerate() {
        out.push_str("    {\n");
        out.push_str(&format!("      \"suite\": {},\n", json_escape(&s.suite)));
        out.push_str(&format!("      \"total_probes\": {},\n", s.total_probes));
        out.push_str(&format!("      \"passed_probes\": {},\n", s.passed_probes));
        out.push_str(&format!("      \"failed_probes\": {}\n", s.failed_probes));
        out.push_str(if si + 1 == rep.suites.len() { "    }\n" } else { "    },\n" });
    }
    out.push_str("  ]\n}\n");
    out
}

fn goldia_usage() {
    eprintln!(
        "macrun goldia — Golden macOS API Conformance Runner & Diff Verifier\n\
         \n\
         USAGE:\n\
         \tmacrun goldia verify [--bundle <dir-or-tar.gz>] [--app <Goldia.app>] [--baseline <golden-baseline/>]\n\
         \t                     [--actual-out <dir>] [--suite <name>] [--probe <substr>] [--no-isolate]\n\
         \t                     [--prefix <dir>] [--macos <ver>] [--timeout <secs>] [--ssim-min <0.92>]\n\
         \t                     [--out <report.md>] [--json]\n\
         \tmacrun goldia diff   --baseline <golden-baseline/> --actual <linux-actual/> [--suite <name>]\n\
         \t                     [--probe <substr>] [--ssim-min <0.92>] [--out <report.md>] [--json]\n"
    );
}

fn unpack_bundle_tarball(tar_path: &Path) -> Result<PathBuf, String> {
    let dest = env::temp_dir().join(format!("macrun_goldia_bundle_{}", std::process::id()));
    let _ = fs::remove_dir_all(&dest);
    fs::create_dir_all(&dest).map_err(|e| format!("failed to create {}: {e}", dest.display()))?;
    let st = Command::new("tar")
        .args(["-xzf", &tar_path.display().to_string(), "-C", &dest.display().to_string()])
        .status()
        .map_err(|e| format!("failed to invoke tar on {}: {e}", tar_path.display()))?;
    if !st.success() {
        return Err(format!("tar extraction failed for {}", tar_path.display()));
    }
    Ok(dest)
}

pub fn discover_goldia_bundle(explicit_bundle: Option<&Path>) -> Option<(PathBuf, PathBuf)> {
    let mut roots = Vec::new();
    if let Some(b) = explicit_bundle {
        if b.is_file() {
            if let Ok(unpacked) = unpack_bundle_tarball(b) {
                roots.push(unpacked);
            }
        } else {
            roots.push(b.to_path_buf());
        }
    }
    if let Ok(env_dir) = env::var("MACRUN_GOLDIA_DIR") {
        if !env_dir.trim().is_empty() {
            let p = PathBuf::from(env_dir.trim());
            if p.is_file() {
                if let Ok(unpacked) = unpack_bundle_tarball(&p) {
                    roots.push(unpacked);
                }
            } else {
                roots.push(p);
            }
        }
    }
    let default_tar = PathBuf::from("../goldia/dist/Goldia-x86_64-golden.tar.gz");
    if explicit_bundle.is_none() && default_tar.is_file() {
        if let Ok(unpacked) = unpack_bundle_tarball(&default_tar) {
            roots.push(unpacked);
        }
    }
    roots.push(PathBuf::from("../goldia/dist"));
    roots.push(PathBuf::from("../goldia"));

    for root in &roots {
        let app_candidates = [root.join("Goldia.app"), root.join("dist/Goldia.app")];
        let base_candidates = [
            root.join("golden-baseline"),
            root.parent().map(|p| p.join("golden-baseline")).unwrap_or_default(),
        ];
        if let Some(app) = app_candidates.into_iter().find(|p| p.is_dir()) {
            if let Some(base) = base_candidates.into_iter().find(|p| p.join("probes").is_dir()) {
                return Some((app, base));
            }
        }
    }
    None
}

pub fn cmd_goldia(mut args: Vec<String>) -> ExitCode {
    if args.first().is_some_and(|a| matches!(a.as_str(), "-h" | "--help" | "help")) {
        goldia_usage();
        return ExitCode::SUCCESS;
    }

    let sub = if args.first().is_some_and(|a| !a.starts_with('-')) {
        args.remove(0)
    } else {
        "verify".to_string()
    };

    let mut bundle: Option<PathBuf> = None;
    let mut app_path: Option<PathBuf> = None;
    let mut baseline_dir: Option<PathBuf> = None;
    let mut actual_dir: Option<PathBuf> = None;
    let mut suite_filter: Option<String> = None;
    let mut probe_filter: Option<String> = None;
    let mut prefix_dir: Option<PathBuf> = None;
    let mut macos_ver: Option<String> = None;
    let mut timeout_secs: u64 = 180;
    let mut isolate = true;
    let mut ssim_min: f64 = 0.92;
    let mut out_report: Option<PathBuf> = None;
    let mut json_mode = false;

    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--bundle" if i + 1 < args.len() => {
                bundle = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--app" if i + 1 < args.len() => {
                app_path = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--baseline" if i + 1 < args.len() => {
                baseline_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--actual" | "--actual-out" if i + 1 < args.len() => {
                actual_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--suite" if i + 1 < args.len() => {
                suite_filter = Some(args[i + 1].clone());
                i += 2;
            }
            "--probe" if i + 1 < args.len() => {
                probe_filter = Some(args[i + 1].clone());
                i += 2;
            }
            "--prefix" if i + 1 < args.len() => {
                prefix_dir = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--macos" if i + 1 < args.len() => {
                macos_ver = Some(args[i + 1].clone());
                i += 2;
            }
            "--timeout" if i + 1 < args.len() => {
                timeout_secs = args[i + 1].parse::<u64>().unwrap_or(180);
                i += 2;
            }
            "--ssim-min" if i + 1 < args.len() => {
                ssim_min = args[i + 1].parse::<f64>().unwrap_or(0.92);
                i += 2;
            }
            "--out" if i + 1 < args.len() => {
                out_report = Some(PathBuf::from(&args[i + 1]));
                i += 2;
            }
            "--no-isolate" => {
                isolate = false;
                i += 1;
            }
            "--json" => {
                json_mode = true;
                i += 1;
            }
            other => {
                eprintln!("macrun goldia: unknown option '{other}'");
                goldia_usage();
                return ExitCode::FAILURE;
            }
        }
    }

    if sub == "verify" {
        if app_path.is_none() || baseline_dir.is_none() {
            if let Some((disc_app, disc_base)) = discover_goldia_bundle(bundle.as_deref()) {
                app_path.get_or_insert(disc_app);
                baseline_dir.get_or_insert(disc_base);
            }
        }
        let Some(app) = app_path else {
            eprintln!(
                "macrun goldia verify: Goldia.app not found.\n\
                 Build & record on an x86_64 Mac (`./scripts/build_and_record_on_mac.sh` in the `goldia` repo),\n\
                 then pass `--bundle <Goldia-x86_64-golden.tar.gz>` or set `MACRUN_GOLDIA_DIR`."
            );
            return ExitCode::FAILURE;
        };
        let act = actual_dir.unwrap_or_else(|| {
            env::temp_dir().join(format!("macrun_goldia_actual_{}", std::process::id()))
        });
        let _ = fs::remove_dir_all(&act);
        let _ = fs::create_dir_all(&act);

        let self_exe = env::current_exe().unwrap_or_else(|_| PathBuf::from("macrun"));
        if !json_mode {
            eprintln!("==> Executing {} on Linux via macrun...", app.display());
        }
        let t0 = Instant::now();

        // Discover suite list from golden-baseline/probes/*.json so host Rust isolates each suite
        // in its own clean `macrun run` OS process (avoiding nested guest posix_spawn overhead).
        let mut suites_to_run: Vec<String> = Vec::new();
        if isolate && suite_filter.is_none() {
            if let Some(ref base) = baseline_dir {
                if let Ok(rd) = fs::read_dir(base.join("probes")) {
                    for entry in rd.flatten() {
                        let p = entry.path();
                        if p.extension().and_then(|s| s.to_str()) == Some("json") {
                            if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                                suites_to_run.push(stem.to_string());
                            }
                        }
                    }
                }
            }
            suites_to_run.sort();
        }

        let per_suite_timeout = (timeout_secs / 3).clamp(15, 45);
        if suites_to_run.is_empty() {
            let mut cmd = Command::new(&self_exe);
            cmd.arg("run");
            if let Some(ref p) = prefix_dir {
                cmd.arg("--prefix").arg(p);
            }
            if let Some(ref m) = macos_ver {
                cmd.arg("--macos").arg(m);
            }
            cmd.arg("--timeout").arg(timeout_secs.to_string());
            cmd.arg(&app);
            cmd.arg("--headless");
            if let Some(ref sf) = suite_filter {
                cmd.arg("--suite").arg(sf);
            }
            if let Some(ref pf) = probe_filter {
                cmd.arg("--probe").arg(pf);
            }
            cmd.arg("--out").arg(&act);
            if let Err(e) = cmd.status() {
                eprintln!("macrun goldia verify: failed to execute {}: {e}", self_exe.display());
                return ExitCode::FAILURE;
            }
        } else {
            for sname in &suites_to_run {
                let mut cmd = Command::new(&self_exe);
                cmd.arg("run");
                if let Some(ref p) = prefix_dir {
                    cmd.arg("--prefix").arg(p);
                }
                if let Some(ref m) = macos_ver {
                    cmd.arg("--macos").arg(m);
                }
                cmd.arg("--timeout").arg(per_suite_timeout.to_string());
                cmd.arg(&app);
                cmd.arg("--headless");
                cmd.arg("--suite").arg(sname);
                if let Some(ref pf) = probe_filter {
                    cmd.arg("--probe").arg(pf);
                }
                cmd.arg("--out").arg(&act);
                let _ = cmd.status();
            }
        }
        if !json_mode {
            eprintln!("==> Goldia suites finished in {:.2}s", t0.elapsed().as_secs_f64());
        }
        actual_dir = Some(act);
    } else if sub != "diff" {
        eprintln!("macrun goldia: unknown subcommand '{sub}'");
        goldia_usage();
        return ExitCode::FAILURE;
    }

    let Some(base) = baseline_dir else {
        eprintln!("macrun goldia: --baseline <golden-baseline/> is required");
        return ExitCode::FAILURE;
    };
    let Some(act) = actual_dir else {
        eprintln!("macrun goldia: --actual <linux-actual/> is required");
        return ExitCode::FAILURE;
    };
    let heatmaps = act.join("diff-heatmaps");

    let report = match verify_directories(
        &base,
        &act,
        suite_filter.as_deref(),
        probe_filter.as_deref(),
        ssim_min,
        Some(&heatmaps),
    ) {
        Ok(r) => r,
        Err(e) => {
            eprintln!("macrun goldia: verification failed: {e}");
            return ExitCode::FAILURE;
        }
    };

    let md = render_markdown_report(&report);
    if let Some(out_p) = out_report {
        if let Err(e) = fs::write(&out_p, &md) {
            eprintln!("macrun goldia: failed to write {}: {e}", out_p.display());
            return ExitCode::FAILURE;
        }
        if !json_mode {
            eprintln!("==> Wrote conformance report to {}", out_p.display());
        }
    }

    if json_mode {
        print!("{}", render_json_report(&report));
    } else {
        println!("\n=== Goldia Golden Conformance Scorecard ===");
        for s in &report.suites {
            let status = if s.failed_probes == 0 { "PASS" } else { "DIFF" };
            println!(
                "  [{status}] {:24} {:3}/{:<3} passed",
                s.suite, s.passed_probes, s.total_probes
            );
            for p in &s.probes {
                if !p.passed {
                    for m in &p.mismatches {
                        println!("         -> {}: {m}", p.name);
                    }
                }
            }
        }
        println!(
            "\nOverall: {}/{} probes passed ({:.1}%)\n",
            report.passed_probes,
            report.total_probes,
            report.pass_rate_pct()
        );
    }

    let _ = Duration::from_secs(timeout_secs);
    if report.all_passed() {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
