//! Real implementations of `NSRegularExpression`, `NSTextCheckingResult`, `NSScanner`,
//! `NSCharacterSet`, `NSCalendar`, `NSDateComponents`, `NSISO8601DateFormatter`,
//! `NSDateFormatter`, `NSNumberFormatter`, `NSByteCountFormatter`, and `NSMeasurement`.

use std::ffi::{CString, c_char, c_int, c_void};
use crate::objc::*;
use super::MsgArgs;

// ============================================================================
// POSIX regex FFI (glibc x86_64)
// ============================================================================

#[repr(C)]
struct GlibcRegexT {
    _opaque: [u8; 64],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct GlibcRegMatchT {
    rm_so: i32,
    rm_eo: i32,
}

unsafe extern "C" {
    fn regcomp(preg: *mut GlibcRegexT, regex: *const c_char, cflags: c_int) -> c_int;
    fn regexec(
        preg: *const GlibcRegexT,
        string: *const c_char,
        nmatch: usize,
        pmatch: *mut GlibcRegMatchT,
        eflags: c_int,
    ) -> c_int;
    fn regfree(preg: *mut GlibcRegexT);
}

const REG_EXTENDED: c_int = 1;
const REG_ICASE: c_int = 2;

#[derive(Clone)]
struct RegexState {
    pattern: String,
    options: usize,
}

static REGEX_OBJS: crate::StateMap<usize, RegexState> = crate::StateMap::new();
pub(in crate::objc) static TEXT_CHECKING_RESULTS: crate::StateMap<usize, Vec<(usize, usize)>> =
    crate::StateMap::new();

fn run_regex_matches(pattern: &str, options: usize, text: &str, range_loc: usize, range_len: usize) -> Vec<Vec<(usize, usize)>> {
    let Ok(cpat) = CString::new(pattern) else {
        return Vec::new();
    };
    let mut preg = GlibcRegexT { _opaque: [0u8; 64] };
    let mut cflags = REG_EXTENDED;
    if (options & 1) != 0 {
        cflags |= REG_ICASE;
    }
    if unsafe { regcomp(&raw mut preg, cpat.as_ptr(), cflags) } != 0 {
        return Vec::new();
    }

    // Map UTF-16 range to byte range
    let utf16_to_byte = |s: &str, u16_off: usize| -> usize {
        let mut cur = 0usize;
        for (bi, ch) in s.char_indices() {
            if cur >= u16_off {
                return bi;
            }
            cur += ch.len_utf16();
        }
        s.len()
    };
    let byte_to_utf16 = |s: &str, b_off: usize| -> usize {
        s[..b_off.min(s.len())].encode_utf16().count()
    };

    let b_start = utf16_to_byte(text, range_loc);
    let b_end = utf16_to_byte(text, range_loc.saturating_add(range_len));
    let mut out = Vec::new();
    let mut pos = b_start;
    let mut pmatch = [GlibcRegMatchT::default(); 16];

    while pos <= b_end {
        let slice = &text[pos..b_end];
        let Ok(cslice) = CString::new(slice) else {
            break;
        };
        let rc = unsafe {
            regexec(&raw const preg, cslice.as_ptr(), pmatch.len(), pmatch.as_mut_ptr(), 0)
        };
        if rc != 0 || pmatch[0].rm_so < 0 {
            break;
        }
        let mut groups = Vec::new();
        for m in &pmatch {
            if m.rm_so >= 0 && m.rm_eo >= m.rm_so {
                let gs = byte_to_utf16(text, pos + m.rm_so as usize);
                let ge = byte_to_utf16(text, pos + m.rm_eo as usize);
                groups.push((gs, ge.saturating_sub(gs)));
            } else {
                groups.push((usize::MAX, 0));
            }
        }
        out.push(groups);
        let step = (pmatch[0].rm_eo as usize).max(1);
        pos += step;
        if pos >= b_end {
            break;
        }
    }
    unsafe { regfree(&raw mut preg) };
    out
}

pub(in crate::objc) extern "C" fn objc_text_checking_range_at_index(
    self_obj: *mut c_void,
    _sel: *const c_char,
    idx: usize,
) -> NsRange {
    TEXT_CHECKING_RESULTS
        .lock()
        .get(&(self_obj as usize))
        .and_then(|v| v.get(idx).copied())
        .map(|(location, length)| NsRange { location, length })
        .unwrap_or(NsRange { location: usize::MAX, length: 0 })
}

// ============================================================================
// NSScanner & NSCharacterSet
// ============================================================================

#[derive(Clone)]
struct ScannerState {
    text: String,
    pos: usize,
}

static SCANNERS: crate::StateMap<usize, ScannerState> = crate::StateMap::new();
static CHARSETS: crate::StateMap<usize, u8> = crate::StateMap::new();
// 1 = letter, 2 = decimalDigit, 3 = alphanumeric, 4 = whitespaceAndNewline

pub(super) fn create_scanner_with_string(s: *const c_void) -> *mut c_void {
    let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    let text = cf::read_cf_string(s).unwrap_or_default();
    SCANNERS.lock().insert(obj as usize, ScannerState { text, pos: 0 });
    obj
}

// ============================================================================
// NSCalendar / NSDateComponents / NSISO8601DateFormatter / NSDateFormatter
// ============================================================================

#[derive(Clone, Default)]
struct DateComponentsState {
    year: i64,
    month: i64,
    day: i64,
    hour: i64,
    minute: i64,
    second: i64,
}

static DATE_COMPONENTS: crate::StateMap<usize, DateComponentsState> = crate::StateMap::new();
static DATE_FORMATTER_FORMATS: crate::StateMap<usize, String> = crate::StateMap::new();
static ISO_FORMATTERS: crate::StateMap<usize, bool> = crate::StateMap::new();

/// Howard Hinnant's civil-to-days algorithm (days since 1970-01-01).
fn civil_to_unix(y: i64, m: i64, d: i64, hh: i64, mm: i64, ss: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = (y - era * 400) as u64;
    let m_adj = if m > 2 { (m - 3) as u64 } else { (m + 9) as u64 };
    let doy = (153 * m_adj + 2) / 5 + (d.max(1) as u64) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146097 + (doe as i64) - 719468;
    days * 86400 + hh * 3600 + mm * 60 + ss
}

/// Howard Hinnant's days-to-civil algorithm from Unix seconds.
fn unix_to_civil(unix: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = unix.div_euclid(86400);
    let rem = unix.rem_euclid(86400) as u32;
    let hh = rem / 3600;
    let mm = (rem % 3600) / 60;
    let ss = rem % 60;
    let z = days + 719468;
    let era = if z >= 0 { z } else { z - 146096 } / 146097;
    let doe = (z - era * 146097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = (if mp < 10 { mp + 3 } else { mp - 9 }) as u32;
    let y = if m <= 2 { y + 1 } else { y };
    (y, m, d, hh, mm, ss)
}

pub(super) fn format_date_for_formatter(self_obj: *mut c_void, date_obj: *const c_void) -> *mut c_void {
    let ts = ns_date_abs_time(date_obj as usize).unwrap_or_else(current_cf_absolute_time);
    let unix = (ts + NSDATE_EPOCH_OFFSET).round() as i64;
    let (y, m, d, hh, mm, ss) = unix_to_civil(unix);

    if let Some(fmt) = DATE_FORMATTER_FORMATS.lock().get(&(self_obj as usize)).cloned() {
        let out = fmt
            .replace("yyyy", &format!("{y:04}"))
            .replace("MM", &format!("{m:02}"))
            .replace("dd", &format!("{d:02}"))
            .replace("HH", &format!("{hh:02}"))
            .replace("mm", &format!("{mm:02}"))
            .replace("ss", &format!("{ss:02}"));
        return cf::create_cf_string_from_str(&out);
    }
    if obj_class_label(self_obj) == "NSISO8601DateFormatter"
        || ISO_FORMATTERS.with(|m| m.contains_key(&(self_obj as usize)))
    {
        return cf::create_cf_string_from_str(&format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z"));
    }
    cf::create_cf_string_from_str(&format!("{unix}"))
}

// ============================================================================
// NSNumberFormatter & NSByteCountFormatter
// ============================================================================

#[derive(Clone, Default)]
struct NumFormatterState {
    number_style: usize, // 1 = Decimal
    min_frac: Option<usize>,
    max_frac: Option<usize>,
}

static NUM_FORMATTERS: crate::StateMap<usize, NumFormatterState> = crate::StateMap::new();

pub(super) fn format_number_for_formatter(self_obj: *mut c_void, num_obj: *const c_void) -> *mut c_void {
    let Some(v) = read_ns_number_f64(num_obj as *mut c_void) else {
        return empty_cf_string();
    };
    let st = NUM_FORMATTERS.lock().get(&(self_obj as usize)).cloned();
    if let Some(st) = st {
        let frac = st.min_frac.or(st.max_frac).unwrap_or(0);
        let raw = format!("{:.prec$}", v.abs(), prec = frac);
        let (int_part, frac_part) = match raw.split_once('.') {
            Some((i, f)) => (i, Some(f)),
            None => (raw.as_str(), None),
        };
        let grouped = if st.number_style == 1 && int_part.len() > 3 {
            let mut s = String::new();
            for (idx, ch) in int_part.chars().rev().enumerate() {
                if idx > 0 && idx % 3 == 0 {
                    s.push(',');
                }
                s.push(ch);
            }
            s.chars().rev().collect::<String>()
        } else {
            int_part.to_string()
        };
        let sign = if v < 0.0 { "-" } else { "" };
        let out = match frac_part {
            Some(f) if !f.is_empty() => format!("{sign}{grouped}.{f}"),
            _ => format!("{sign}{grouped}"),
        };
        return cf::create_cf_string_from_str(&out);
    }
    let txt = if v.fract().abs() < 1e-9 {
        format!("{}", v.round() as i64)
    } else {
        format!("{v}")
    };
    cf::create_cf_string_from_str(&txt)
}

// ============================================================================
// NSMeasurement & NSUnitLength / NSUnitTemperature
// ============================================================================

/// Linear converter: `base = value * coeff + offset`.
#[derive(Clone, Copy)]
pub(in crate::objc) struct UnitSpec {
    coeff: f64,
    offset: f64,
}

static UNIT_SPECS: crate::StateMap<usize, UnitSpec> = crate::StateMap::new();
pub(in crate::objc) static MEASUREMENTS: crate::StateMap<usize, (f64, UnitSpec)> =
    crate::StateMap::new();

static FORMAT_PREDICATES: crate::StateMap<usize, String> = crate::StateMap::new();
static URL_QUERY_ITEMS: crate::StateMap<usize, (String, String)> = crate::StateMap::new();
static URL_COMPONENTS: crate::StateMap<usize, (String, Vec<(String, String)>)> =
    crate::StateMap::new();

fn eval_single_predicate(expr: &str, target: *mut c_void) -> bool {
    let trimmed = expr.trim().trim_start_matches('(').trim_end_matches(')').trim();
    if let Some(rest) = trimmed
        .strip_prefix("NOT ")
        .or_else(|| trimmed.strip_prefix("not "))
        .or_else(|| trimmed.strip_prefix('!'))
    {
        return !eval_single_predicate(rest, target);
    }
    if trimmed.eq_ignore_ascii_case("TRUEPREDICATE") || trimmed.eq_ignore_ascii_case("YES") || trimmed.eq_ignore_ascii_case("TRUE") {
        return true;
    }
    if trimmed.eq_ignore_ascii_case("FALSEPREDICATE") || trimmed.eq_ignore_ascii_case("NO") || trimmed.eq_ignore_ascii_case("FALSE") {
        return false;
    }

    let lookup_lhs = |key: &str| -> *mut c_void {
        if key.eq_ignore_ascii_case("SELF") {
            return target;
        }
        let mut cur = target;
        for part in key.split('.') {
            if cur.is_null() {
                break;
            }
            if part.eq_ignore_ascii_case("SELF") {
                continue;
            }
            let kcf = cf::create_cf_string_from_str(part);
            cur = kvc_value_for_key(cur, kcf);
            cf::cf_release(kcf);
        }
        cur
    };

    // String keyword operators: CONTAINS, BEGINSWITH, ENDSWITH, MATCHES, LIKE
    for (kw, mode) in [
        (" CONTAINS[cd] ", 10),
        (" CONTAINS[c] ", 10),
        (" CONTAINS ", 11),
        (" BEGINSWITH[cd] ", 12),
        (" BEGINSWITH[c] ", 12),
        (" BEGINSWITH ", 13),
        (" ENDSWITH[cd] ", 14),
        (" ENDSWITH[c] ", 14),
        (" ENDSWITH ", 15),
        (" MATCHES[cd] ", 16),
        (" MATCHES[c] ", 16),
        (" MATCHES ", 17),
        (" LIKE[cd] ", 18),
        (" LIKE[c] ", 18),
        (" LIKE ", 19),
    ] {
        if let Some((lhs_raw, rhs_raw)) = trimmed.split_once(kw) {
            let val_obj = lookup_lhs(lhs_raw.trim());
            let lhs_s = cf::read_cf_string(val_obj).unwrap_or_default();
            let rhs_s = rhs_raw.trim().trim_matches('\'').trim_matches('"');
            return match mode {
                10 => lhs_s.to_lowercase().contains(&rhs_s.to_lowercase()),
                11 => lhs_s.contains(rhs_s),
                12 => lhs_s.to_lowercase().starts_with(&rhs_s.to_lowercase()),
                13 => lhs_s.starts_with(rhs_s),
                14 => lhs_s.to_lowercase().ends_with(&rhs_s.to_lowercase()),
                15 => lhs_s.ends_with(rhs_s),
                16 | 17 => {
                    let pat = format!("^({rhs_s})$");
                    let Ok(cpat) = std::ffi::CString::new(pat) else { return false; };
                    let Ok(cstr) = std::ffi::CString::new(lhs_s) else { return false; };
                    let cflags = if mode == 16 { REG_EXTENDED | REG_ICASE } else { REG_EXTENDED };
                    unsafe {
                        let mut re = GlibcRegexT { _opaque: [0u8; 64] };
                        if regcomp(&raw mut re, cpat.as_ptr(), cflags) != 0 {
                            return false;
                        }
                        let matched = regexec(&raw const re, cstr.as_ptr(), 0, core::ptr::null_mut(), 0) == 0;
                        regfree(&raw mut re);
                        matched
                    }
                }
                18 | 19 => {
                    let (a, b) = if mode == 18 {
                        (lhs_s.to_lowercase(), rhs_s.to_lowercase())
                    } else {
                        (lhs_s, rhs_s.to_string())
                    };
                    if b == "*" { true } else { a.contains(b.trim_matches('*')) }
                }
                _ => false,
            };
        }
    }

    for (op, kind) in [
        (">=", 0),
        ("<=", 1),
        ("!=", 2),
        ("<>", 2),
        ("==", 3),
        ("=", 3),
        (">", 4),
        ("<", 5),
    ] {
        if let Some((lhs_raw, rhs_raw)) = trimmed.split_once(op) {
            let val_obj = lookup_lhs(lhs_raw.trim());
            let rhs_s = rhs_raw.trim().trim_matches('\'').trim_matches('"');
            if rhs_s.eq_ignore_ascii_case("nil") || rhs_s.eq_ignore_ascii_case("NULL") {
                let is_nil = val_obj.is_null();
                return match kind {
                    2 => !is_nil,
                    3 => is_nil,
                    _ => false,
                };
            }
            if rhs_s.eq_ignore_ascii_case("YES") || rhs_s.eq_ignore_ascii_case("TRUE") {
                let lhs_b = bool_from_objc_val(val_obj);
                return match kind {
                    2 => !lhs_b,
                    3 => lhs_b,
                    _ => false,
                };
            }
            if rhs_s.eq_ignore_ascii_case("NO") || rhs_s.eq_ignore_ascii_case("FALSE") {
                let lhs_b = bool_from_objc_val(val_obj);
                return match kind {
                    2 => lhs_b,
                    3 => !lhs_b,
                    _ => false,
                };
            }
            if let Ok(rhs_num) = rhs_s.parse::<f64>() {
                let lhs_num = read_ns_number_f64(val_obj).unwrap_or_else(|| {
                    if bool_from_objc_val(val_obj) { 1.0 } else { 0.0 }
                });
                return match kind {
                    0 => lhs_num >= rhs_num,
                    1 => lhs_num <= rhs_num,
                    2 => (lhs_num - rhs_num).abs() > 1e-12,
                    3 => (lhs_num - rhs_num).abs() <= 1e-12,
                    4 => lhs_num > rhs_num,
                    5 => lhs_num < rhs_num,
                    _ => false,
                };
            } else {
                let lhs_s = cf::read_cf_string(val_obj).unwrap_or_default();
                return match kind {
                    2 => lhs_s != rhs_s,
                    3 => lhs_s == rhs_s,
                    _ => false,
                };
            }
        }
    }
    false
}

pub(super) fn eval_format_predicate(pred_obj: *mut c_void, target: *mut c_void) -> Option<bool> {
    let expr = FORMAT_PREDICATES.lock().get(&(pred_obj as usize)).cloned()?;
    let trimmed = expr.trim();
    if trimmed.contains(" OR ") || trimmed.contains(" || ") {
        let parts: Vec<&str> = if trimmed.contains(" OR ") {
            trimmed.split(" OR ").collect()
        } else {
            trimmed.split(" || ").collect()
        };
        return Some(parts.into_iter().any(|p| eval_single_predicate(p, target)));
    }
    if trimmed.contains(" AND ") || trimmed.contains(" && ") {
        let parts: Vec<&str> = if trimmed.contains(" AND ") {
            trimmed.split(" AND ").collect()
        } else {
            trimmed.split(" && ").collect()
        };
        return Some(parts.into_iter().all(|p| eval_single_predicate(p, target)));
    }
    Some(eval_single_predicate(trimmed, target))
}

pub(super) fn url_from_components(self_obj: *mut c_void) -> Option<*mut c_void> {
    let (base, qitems) = URL_COMPONENTS.lock().get(&(self_obj as usize)).cloned()?;
    let full = if qitems.is_empty() {
        base
    } else {
        let qs: Vec<String> = qitems.iter().map(|(k, v)| format!("{k}={v}")).collect();
        if base.contains('?') {
            format!("{base}&{}", qs.join("&"))
        } else {
            format!("{base}?{}", qs.join("&"))
        }
    };
    let s = cf::create_cf_string_from_str(&full);
    let u = cf::cf_url_create_with_string(core::ptr::null(), s, core::ptr::null());
    cf::cf_release(s);
    Some(u)
}

fn alloc_unit(coeff: f64, offset: f64) -> *mut c_void {
    let u = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
    UNIT_SPECS.lock().insert(u as usize, UnitSpec { coeff, offset });
    u
}

pub(in crate::objc) extern "C" fn objc_measurement_init(
    self_obj: *mut c_void,
    _sel: *const c_char,
    unit: *const c_void,
    val: f64,
) -> *mut c_void {
    let spec = UNIT_SPECS
        .lock()
        .get(&(unit as usize))
        .copied()
        .unwrap_or(UnitSpec { coeff: 1.0, offset: 0.0 });
    MEASUREMENTS.lock().insert(self_obj as usize, (val, spec));
    self_obj
}

// ============================================================================
// Dispatch entry point
// ============================================================================

#[allow(unused_variables)]
pub(super) fn dispatch(args: &MsgArgs, handled: &mut bool) -> *mut c_void {
    let MsgArgs {
        self_obj,
        sel,
        sname,
        a1,
        a2,
        a3,
        a4,
        xmm0,
        xmm1,
        xmm2,
        xmm3,
        stack_rect,
    } = *args;

    match sname {
        // --- NSString substring helpers ---
        "substringFromIndex:" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            let u16s: Vec<u16> = s.encode_utf16().collect();
            let idx = (a1 as usize).min(u16s.len());
            cf::create_cf_string_from_str(&String::from_utf16_lossy(&u16s[idx..]))
        }
        "substringToIndex:" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            let u16s: Vec<u16> = s.encode_utf16().collect();
            let idx = (a1 as usize).min(u16s.len());
            cf::create_cf_string_from_str(&String::from_utf16_lossy(&u16s[..idx]))
        }
        "substringWithRange:" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            let u16s: Vec<u16> = s.encode_utf16().collect();
            let loc = (a1 as usize).min(u16s.len());
            let end = loc.saturating_add(a2).min(u16s.len());
            let sub = String::from_utf16_lossy(&u16s[loc..end]);
            cf::create_cf_string_from_str(&sub)
        }

        // --- NSPredicate / NSSortDescriptor / NSURLComponents ---
        "predicateWithFormat:" => {
            // Normalize NSPredicate `%K` (keypath specifier) to `%@` before formatting.
            let fmt = cf::read_cf_string(a1).unwrap_or_default().replace("%K", "%@");
            let sw: [usize; 4] = unsafe { core::mem::transmute(stack_rect) };
            let args = [a2, a3, a4, sw[0], sw[1], sw[2], sw[3]];
            let formatted = format_ns_string(&fmt, &args, &[xmm0, xmm1, xmm2, xmm3]);
            let pred = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            FORMAT_PREDICATES.lock().insert(pred as usize, formatted);
            pred
        }
        "sortedArrayUsingDescriptors:" => {
            let n = cf::cf_array_get_count(self_obj).max(0) as usize;
            let mut items: Vec<*mut c_void> = (0..n)
                .map(|i| cf::cf_array_get_value_at_index(self_obj, i as isize) as *mut c_void)
                .collect();
            let nd = cf::cf_array_get_count(a1).max(0) as usize;
            let descs: Vec<usize> = (0..nd)
                .map(|i| cf::cf_array_get_value_at_index(a1, i as isize) as usize)
                .collect();
            items.sort_by(|&a, &b| {
                for &sd in &descs {
                    let c = compare_objects_with_sort_descriptor(a, b, sd);
                    if c < 0 {
                        return std::cmp::Ordering::Less;
                    } else if c > 0 {
                        return std::cmp::Ordering::Greater;
                    }
                }
                std::cmp::Ordering::Equal
            });
            let out = cf::cf_array_create_mutable(core::ptr::null(), items.len() as isize, core::ptr::null());
            for item in items {
                cf::cf_array_append_value(out, item);
            }
            out
        }
        "componentsWithString:" => {
            let base = cf::read_cf_string(a1).unwrap_or_default();
            let comp = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            URL_COMPONENTS.lock().insert(comp as usize, (base, Vec::new()));
            comp
        }
        "componentsWithURL:resolvingAgainstBaseURL:"
        | "initWithURL:resolvingAgainstBaseURL:" => {
            let base = if !a1.is_null() {
                let s = cf::cf_url_get_string(a1 as *const c_void);
                cf::read_cf_string(s)
                    .or_else(|| cf::read_cf_string(a1))
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let comp = if is_objc_class(self_obj) {
                objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void)
            } else {
                self_obj
            };
            if !comp.is_null() {
                URL_COMPONENTS.lock().insert(comp as usize, (base, Vec::new()));
            }
            comp
        }
        "queryItemWithName:value:" => {
            let name = cf::read_cf_string(a1).unwrap_or_default();
            let val = cf::read_cf_string(a2 as *const c_void).unwrap_or_default();
            let qi = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            URL_QUERY_ITEMS.lock().insert(qi as usize, (name, val));
            qi
        }
        "setQueryItems:" => {
            let n = cf::cf_array_get_count(a1).max(0) as usize;
            let mut qitems = Vec::with_capacity(n);
            for i in 0..n {
                let qi = cf::cf_array_get_value_at_index(a1, i as isize) as usize;
                if let Some(pair) = URL_QUERY_ITEMS.lock().get(&qi).cloned() {
                    qitems.push(pair);
                }
            }
            if let Some(entry) = URL_COMPONENTS.lock().get_mut(&(self_obj as usize)) {
                entry.1 = qitems;
            }
            core::ptr::null_mut()
        }

        // --- NSRegularExpression ---
        "regularExpressionWithPattern:options:error:" => {
            if a3 != 0 && is_valid_ptr(a3) {
                unsafe { *(a3 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            let Some(pat) = cf::read_cf_string(a1) else {
                return core::ptr::null_mut();
            };
            let obj = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            REGEX_OBJS.lock().insert(
                obj as usize,
                RegexState { pattern: pat, options: a2 },
            );
            obj
        }
        "matchesInString:options:range:" => {
            let arr = cf::cf_array_create_mutable(core::ptr::null(), 0, core::ptr::null());
            let Some(rx) = REGEX_OBJS.lock().get(&(self_obj as usize)).cloned() else {
                return arr;
            };
            let Some(text) = cf::read_cf_string(a1) else {
                return arr;
            };
            // NSRange passed in (a3, a4)
            let matches = run_regex_matches(&rx.pattern, rx.options, &text, a3, a4);
            for groups in matches {
                let res = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
                TEXT_CHECKING_RESULTS.lock().insert(res as usize, groups);
                cf::cf_array_append_value(arr, res);
            }
            arr
        }
        "stringByReplacingMatchesInString:options:range:withTemplate:" => {
            let Some(rx) = REGEX_OBJS.lock().get(&(self_obj as usize)).cloned() else {
                return a1;
            };
            let Some(text) = cf::read_cf_string(a1) else {
                return empty_cf_string();
            };
            let sw: [usize; 4] = unsafe { core::mem::transmute(stack_rect) };
            // a1=str, a2=opts, a3=range.loc, a4=range.len, stack_rect[0]=template
            let tpl = cf::read_cf_string(sw[0] as *const c_void).unwrap_or_default();
            let u16s: Vec<u16> = text.encode_utf16().collect();
            let matches = run_regex_matches(&rx.pattern, rx.options, &text, a3, a4);
            let mut out = String::new();
            let mut last_u16 = 0usize;
            for groups in matches {
                let (m_loc, m_len) = groups[0];
                if m_loc > last_u16 && m_loc <= u16s.len() {
                    out.push_str(&String::from_utf16_lossy(&u16s[last_u16..m_loc]));
                }
                let mut chars = tpl.chars().peekable();
                while let Some(ch) = chars.next() {
                    if ch == '$' {
                        if let Some(&d) = chars.peek() {
                            if d.is_ascii_digit() {
                                chars.next();
                                let idx = (d as u8 - b'0') as usize;
                                if let Some(&(gl, glen)) = groups.get(idx) {
                                    if gl != usize::MAX && gl + glen <= u16s.len() {
                                        out.push_str(&String::from_utf16_lossy(&u16s[gl..gl + glen]));
                                    }
                                }
                                continue;
                            }
                        }
                    }
                    out.push(ch);
                }
                last_u16 = (m_loc + m_len).min(u16s.len());
            }
            if last_u16 < u16s.len() {
                out.push_str(&String::from_utf16_lossy(&u16s[last_u16..]));
            }
            cf::create_cf_string_from_str(&out)
        }

        // --- NSScanner & NSCharacterSet ---
        "letterCharacterSet" => {
            let cs = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            CHARSETS.lock().insert(cs as usize, 1);
            cs
        }
        "scanHexInt:" => {
            let mut map = SCANNERS.lock();
            let Some(sc) = map.get_mut(&(self_obj as usize)) else {
                return 0usize as *mut c_void;
            };
            let rest = &sc.text[sc.pos..];
            let trimmed_start = rest.len() - rest.trim_start().len();
            let s = &rest[trimmed_start..];
            let (hex_s, prefix_len) = if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                (h, 2usize)
            } else {
                (s, 0usize)
            };
            let take = hex_s.bytes().take_while(|b| b.is_ascii_hexdigit()).count();
            if take == 0 {
                return 0usize as *mut c_void;
            }
            if let Ok(val) = u32::from_str_radix(&hex_s[..take], 16) {
                if !a1.is_null() {
                    unsafe { *(a1 as *mut u32) = val };
                }
                sc.pos += trimmed_start + prefix_len + take;
                1usize as *mut c_void
            } else {
                0usize as *mut c_void
            }
        }
        "scanDouble:" => {
            let mut map = SCANNERS.lock();
            let Some(sc) = map.get_mut(&(self_obj as usize)) else {
                return 0usize as *mut c_void;
            };
            let rest = &sc.text[sc.pos..];
            let trimmed_start = rest.len() - rest.trim_start().len();
            let s = &rest[trimmed_start..];
            let bytes = s.as_bytes();
            let mut i = 0;
            if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                i += 1;
            }
            let mut saw_digit = false;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                saw_digit = true;
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b'.' {
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    saw_digit = true;
                    i += 1;
                }
            }
            if !saw_digit {
                return 0usize as *mut c_void;
            }
            if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
                let save = i;
                i += 1;
                if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                    i += 1;
                }
                let exp_start = i;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
                if i == exp_start {
                    i = save;
                }
            }
            if let Ok(val) = s[..i].parse::<f64>() {
                if !a1.is_null() {
                    unsafe { *(a1 as *mut f64) = val };
                }
                sc.pos += trimmed_start + i;
                1usize as *mut c_void
            } else {
                0usize as *mut c_void
            }
        }
        "scanCharactersFromSet:intoString:" => {
            let cs_kind = CHARSETS.lock().get(&(a1 as usize)).copied().unwrap_or(1);
            let mut map = SCANNERS.lock();
            let Some(sc) = map.get_mut(&(self_obj as usize)) else {
                return 0usize as *mut c_void;
            };
            let rest = &sc.text[sc.pos..];
            let trimmed_start = rest.len() - rest.trim_start().len();
            let s = &rest[trimmed_start..];
            let matches_ch = |c: char| match cs_kind {
                1 => c.is_alphabetic(),
                2 => c.is_ascii_digit(),
                3 => c.is_alphanumeric(),
                _ => c.is_whitespace(),
            };
            let end_b: usize = s
                .char_indices()
                .take_while(|&(_, c)| matches_ch(c))
                .last()
                .map(|(idx, c)| idx + c.len_utf8())
                .unwrap_or(0);
            if end_b == 0 {
                return 0usize as *mut c_void;
            }
            let matched = &s[..end_b];
            if a2 != 0 && is_valid_ptr(a2) {
                let cf_s = cf::create_cf_string_from_str(matched);
                unsafe { *(a2 as *mut *mut c_void) = cf_s };
            }
            sc.pos += trimmed_start + end_b;
            1usize as *mut c_void
        }

        // --- NSLocale / NSTimeZone / NSCalendar / NSDateComponents ---
        "localeWithLocaleIdentifier:" | "timeZoneWithAbbreviation:" => {
            cf::create_cf_string_from_str(&cf::read_cf_string(a1).unwrap_or_default())
        }
        "initWithCalendarIdentifier:" => self_obj,
        "setTimeZone:" | "setLocale:" => core::ptr::null_mut(),
        "setYear:" => {
            DATE_COMPONENTS.lock().entry(self_obj as usize).or_default().year = a1 as isize as i64;
            core::ptr::null_mut()
        }
        "setMonth:" => {
            DATE_COMPONENTS.lock().entry(self_obj as usize).or_default().month = a1 as isize as i64;
            core::ptr::null_mut()
        }
        "setDay:" => {
            DATE_COMPONENTS.lock().entry(self_obj as usize).or_default().day = a1 as isize as i64;
            core::ptr::null_mut()
        }
        "setHour:" => {
            DATE_COMPONENTS.lock().entry(self_obj as usize).or_default().hour = a1 as isize as i64;
            core::ptr::null_mut()
        }
        "setMinute:" => {
            DATE_COMPONENTS.lock().entry(self_obj as usize).or_default().minute = a1 as isize as i64;
            core::ptr::null_mut()
        }
        "setSecond:" => {
            DATE_COMPONENTS.lock().entry(self_obj as usize).or_default().second = a1 as isize as i64;
            core::ptr::null_mut()
        }
        "dateFromComponents:" => {
            let dc = DATE_COMPONENTS.lock().get(&(a1 as usize)).cloned().unwrap_or_default();
            let unix = civil_to_unix(dc.year, dc.month, dc.day, dc.hour, dc.minute, dc.second);
            let abs = (unix as f64) - NSDATE_EPOCH_OFFSET;
            cf::cf_date_create(core::ptr::null(), abs)
        }
        "setDateFormat:" => {
            if let Some(fmt) = cf::read_cf_string(a1) {
                DATE_FORMATTER_FORMATS.lock().insert(self_obj as usize, fmt);
            }
            core::ptr::null_mut()
        }
        "dateFromString:" => {
            let Some(s) = cf::read_cf_string(a1) else {
                return core::ptr::null_mut();
            };
            // Parse ISO8601 "YYYY-MM-DDTHH:MM:SSZ"
            if s.len() >= 19 {
                let y: i64 = s[0..4].parse().unwrap_or(1970);
                let m: i64 = s[5..7].parse().unwrap_or(1);
                let d: i64 = s[8..10].parse().unwrap_or(1);
                let hh: i64 = s[11..13].parse().unwrap_or(0);
                let mm: i64 = s[14..16].parse().unwrap_or(0);
                let ss: i64 = s[17..19].parse().unwrap_or(0);
                let unix = civil_to_unix(y, m, d, hh, mm, ss);
                let abs = (unix as f64) - NSDATE_EPOCH_OFFSET;
                return cf::cf_date_create(core::ptr::null(), abs);
            }
            core::ptr::null_mut()
        }

        // --- NSNumberFormatter & NSByteCountFormatter ---
        "setNumberStyle:" => {
            NUM_FORMATTERS.lock().entry(self_obj as usize).or_default().number_style = a1 as usize;
            core::ptr::null_mut()
        }
        "setMinimumFractionDigits:" => {
            NUM_FORMATTERS.lock().entry(self_obj as usize).or_default().min_frac = Some(a1 as usize);
            core::ptr::null_mut()
        }
        "setMaximumFractionDigits:" => {
            NUM_FORMATTERS.lock().entry(self_obj as usize).or_default().max_frac = Some(a1 as usize);
            core::ptr::null_mut()
        }
        "setCountStyle:" | "setAllowedUnits:" => core::ptr::null_mut(),
        "stringFromByteCount:" => {
            let bytes = a1 as isize;
            let kb = (bytes as f64) / 1024.0;
            cf::create_cf_string_from_str(&format!("{kb:.0} KB"))
        }

        // --- NSUnitLength / NSUnitTemperature / NSMeasurement ---
        "kilometers" => alloc_unit(1000.0, 0.0),
        "meters" => alloc_unit(1.0, 0.0),
        "centimeters" => alloc_unit(0.01, 0.0),
        "millimeters" => alloc_unit(0.001, 0.0),
        "celsius" => alloc_unit(1.0, 273.15),
        "fahrenheit" => alloc_unit(5.0 / 9.0, 255.3722222222222),
        "kelvin" => alloc_unit(1.0, 0.0),
        "measurementByConvertingToUnit:" => {
            let (val, src_u) = MEASUREMENTS
                .lock()
                .get(&(self_obj as usize))
                .copied()
                .unwrap_or((0.0, UnitSpec { coeff: 1.0, offset: 0.0 }));
            let dst_u = UNIT_SPECS
                .lock()
                .get(&(a1 as usize))
                .copied()
                .unwrap_or(UnitSpec { coeff: 1.0, offset: 0.0 });
            let base = val * src_u.coeff + src_u.offset;
            let converted = (base - dst_u.offset) / dst_u.coeff;
            let out = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void);
            MEASUREMENTS.lock().insert(out as usize, (converted, dst_u));
            out
        }

        _ => {
            *handled = false;
            core::ptr::null_mut()
        }
    }
}

pub(super) const SELECTORS: &[&str] = &[
    "substringFromIndex:",
    "substringToIndex:",
    "substringWithRange:",
    "predicateWithFormat:",
    "sortedArrayUsingDescriptors:",
    "componentsWithString:",
    "componentsWithURL:resolvingAgainstBaseURL:",
    "initWithURL:resolvingAgainstBaseURL:",
    "queryItemWithName:value:",
    "setQueryItems:",
    "regularExpressionWithPattern:options:error:",
    "matchesInString:options:range:",
    "stringByReplacingMatchesInString:options:range:withTemplate:",
    "letterCharacterSet",
    "scanHexInt:",
    "scanDouble:",
    "scanCharactersFromSet:intoString:",
    "localeWithLocaleIdentifier:",
    "timeZoneWithAbbreviation:",
    "initWithCalendarIdentifier:",
    "setTimeZone:",
    "setLocale:",
    "setYear:",
    "setMonth:",
    "setDay:",
    "setHour:",
    "setMinute:",
    "setSecond:",
    "dateFromComponents:",
    "setDateFormat:",
    "dateFromString:",
    "setNumberStyle:",
    "setMinimumFractionDigits:",
    "setMaximumFractionDigits:",
    "setCountStyle:",
    "setAllowedUnits:",
    "stringFromByteCount:",
    "kilometers",
    "meters",
    "centimeters",
    "millimeters",
    "celsius",
    "fahrenheit",
    "kelvin",
    "measurementByConvertingToUnit:",
];
