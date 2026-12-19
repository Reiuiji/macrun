//! Foundation `NSString` path utilities, `NSFileManager`, `NSData` file I/O, `NSBundle`
//! resource/plugin loading, `NSValue` (`valueWithBytes:objCType:` / `valueWithRect:`), and
//! `NSJSONSerialization` (`dataWithJSONObject:options:error:` / `JSONObjectWithData:options:error:`).

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::objc::*;
use super::MsgArgs;

#[derive(Clone)]
struct NsValuePayload {
    bytes: Vec<u8>,
    objc_type: std::ffi::CString,
}

static NSVALUE_BYTES: crate::StateMap<usize, NsValuePayload> = crate::StateMap::new();
static NSBUNDLE_PATHS: crate::StateMap<usize, String> = crate::StateMap::new();
static BOOL_NUMBERS: crate::StateSet<usize> = crate::StateSet::new();
static JSON_NSNULL_OBJ: AtomicUsize = AtomicUsize::new(0);

pub(in crate::objc) fn mark_bool_number(ptr: usize) {
    if ptr != 0 {
        BOOL_NUMBERS.lock().insert(ptr);
    }
}

fn json_nsnull_ptr() -> *mut c_void {
    let mut p = JSON_NSNULL_OBJ.load(Ordering::Acquire);
    if p == 0 {
        p = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void) as usize;
        JSON_NSNULL_OBJ.store(p, Ordering::Release);
    }
    p as *mut c_void
}

fn translate_host_path(darwin_path: &str) -> String {
    let Ok(cstr) = std::ffi::CString::new(darwin_path) else {
        return darwin_path.to_string();
    };
    let mut buf = [0u8; 4096];
    let out_ptr = darwin_sys::vfs::translate_c_path(cstr.as_ptr() as *const u8, &mut buf);
    unsafe { CStr::from_ptr(out_ptr as *const c_char) }
        .to_string_lossy()
        .into_owned()
}

pub(in crate::objc) fn nsvalue_read_rect(ptr: usize) -> Option<darwin_gui::coregraphics::CGRect> {
    let g = NSVALUE_BYTES.lock();
    let payload = g.get(&ptr)?;
    if payload.bytes.len() < core::mem::size_of::<darwin_gui::coregraphics::CGRect>() {
        return None;
    }
    let mut rect = darwin_gui::coregraphics::CGRect::default();
    unsafe {
        core::ptr::copy_nonoverlapping(
            payload.bytes.as_ptr(),
            (&raw mut rect) as *mut u8,
            core::mem::size_of::<darwin_gui::coregraphics::CGRect>(),
        );
    }
    Some(rect)
}

pub(in crate::objc) fn nsbundle_try_load(bundle_ptr: usize) -> Option<bool> {
    let bpath = NSBUNDLE_PATHS.lock().get(&bundle_ptr).cloned()?;
    let host_root = PathBuf::from(translate_host_path(&bpath));
    let info_str = std::fs::read_to_string(host_root.join("Contents/Info.plist")).unwrap_or_default();
    let exe_name = info_plist_string(&info_str, "CFBundleExecutable").unwrap_or_else(|| {
        host_root
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("PlugIn")
            .to_string()
    });
    let bin = host_root.join("Contents/MacOS").join(exe_name);
    if bin.is_file() {
        let h = darwin_dyld::rt_dlopen(Some(&bin.to_string_lossy()), 2);
        return Some(h != 0);
    }
    Some(host_root.is_dir())
}

fn objc_encode_size(enc: &str) -> usize {
    fn parse_one(b: &[u8], i: &mut usize) -> usize {
        while *i < b.len() && matches!(b[*i], b'r' | b'n' | b'N' | b'o' | b'O' | b'R' | b'V') {
            *i += 1;
        }
        if *i >= b.len() {
            return 0;
        }
        let ch = b[*i];
        *i += 1;
        match ch {
            b'c' | b'C' | b'B' => 1,
            b's' | b'S' => 2,
            b'i' | b'I' | b'f' => 4,
            b'l' | b'L' | b'q' | b'Q' | b'd' | b'@' | b'#' | b':' | b'*' => 8,
            b'^' => {
                let _ = parse_one(b, i);
                8
            }
            b'[' => {
                let mut count = 0usize;
                while *i < b.len() && b[*i].is_ascii_digit() {
                    count = count * 10 + (b[*i] - b'0') as usize;
                    *i += 1;
                }
                let elem = parse_one(b, i);
                if *i < b.len() && b[*i] == b']' {
                    *i += 1;
                }
                count.saturating_mul(elem)
            }
            b'{' => {
                while *i < b.len() && b[*i] != b'=' && b[*i] != b'}' {
                    *i += 1;
                }
                if *i < b.len() && b[*i] == b'=' {
                    *i += 1;
                }
                let mut total = 0usize;
                while *i < b.len() && b[*i] != b'}' {
                    total += parse_one(b, i);
                }
                if *i < b.len() && b[*i] == b'}' {
                    *i += 1;
                }
                total
            }
            _ => 8,
        }
    }
    let mut idx = 0usize;
    let sz = parse_one(enc.as_bytes(), &mut idx);
    sz.max(1)
}

fn read_path_arg(ptr: *const c_void) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    if let Some(s) = cf::read_cf_string(ptr) {
        return Some(s);
    }
    let p = cf::cf_url_copy_file_system_path(ptr, 0);
    if !p.is_null() {
        return cf::read_cf_string(p);
    }
    None
}

fn bundle_root_for(receiver: *mut c_void) -> PathBuf {
    if let Some(custom) = NSBUNDLE_PATHS.lock().get(&(receiver as usize)).cloned() {
        return PathBuf::from(translate_host_path(&custom));
    }
    main_bundle_root()
}

// --- Minimal JSON Serializer & Deserializer for NSJSONSerialization ---

fn json_escape_str(s: &str, out: &mut String) {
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
}

fn cf_obj_to_json(obj: *const c_void, pretty: bool, sorted: bool, indent: usize, out: &mut String) {
    if obj.is_null() || obj as usize == JSON_NSNULL_OBJ.load(Ordering::Acquire) {
        out.push_str("null");
        return;
    }
    let tid = cf::cf_get_type_id(obj);
    if tid == cf::cf_boolean_get_type_id() {
        out.push_str(if cf::cf_boolean_get_value(obj) != 0 { "true" } else { "false" });
        return;
    }
    if let Some(s) = cf::read_cf_string(obj) {
        json_escape_str(&s, out);
        return;
    }
    if tid == cf::cf_number_get_type_id() {
        if BOOL_NUMBERS.lock().contains(&(obj as usize)) {
            let mut iv = 0i64;
            cf::cf_number_get_value(obj, 4, (&raw mut iv) as *mut c_void);
            out.push_str(if iv != 0 { "true" } else { "false" });
            return;
        }
        if cf::cf_number_is_float_type(obj) != 0 {
            let mut f = 0.0f64;
            cf::cf_number_get_value(obj, 13, (&raw mut f) as *mut c_void);
            if f.is_finite() {
                if f.fract() == 0.0 && f.abs() < 1e15 {
                    out.push_str(&format!("{:.1}", f));
                } else {
                    out.push_str(&format!("{f}"));
                }
            } else {
                out.push('0');
            }
        } else {
            let mut iv = 0i64;
            cf::cf_number_get_value(obj, 4, (&raw mut iv) as *mut c_void);
            out.push_str(&iv.to_string());
        }
        return;
    }
    // Check Xcode 15+ constant number & constant array/dict literals in __DATA_CONST
    if is_valid_ptr(obj as usize) && !is_objc_class(obj as *mut c_void) {
        let isa = unsafe { *(obj as *const usize) };
        if isa == (&raw const OBJC_CLASS_NSCONSTANTINTNUM) as usize {
            let v = unsafe { *((obj as *const u8).add(16) as *const i64) };
            out.push_str(&v.to_string());
            return;
        }
        if isa == (&raw const crate::objc_extra::OBJC_CLASS_NSCONSTANTDOUBLENUMBER) as usize {
            let v = unsafe { *((obj as *const u8).add(8) as *const f64) };
            out.push_str(&format!("{v}"));
            return;
        }
        if isa == (&raw const crate::objc_extra::OBJC_CLASS_NSCONSTANTFLOATNUMBER) as usize {
            let v = unsafe { *((obj as *const u8).add(8) as *const f32) } as f64;
            out.push_str(&format!("{v}"));
            return;
        }
        if isa == (&raw const crate::objc_extra::OBJC_CLASS_NSCONSTANTDICTIONARY) as usize {
            let count = unsafe { *((obj as usize + 16) as *const usize) }.min(4096);
            let keys_ptr = unsafe { *((obj as usize + 24) as *const *const *const c_void) };
            let objs_ptr = unsafe { *((obj as usize + 32) as *const *const *const c_void) };
            if count == 0 || keys_ptr.is_null() || objs_ptr.is_null() {
                out.push_str("{}");
                return;
            }
            let mut pairs: Vec<(String, *const c_void)> = Vec::with_capacity(count);
            for i in 0..count {
                let k = unsafe { *keys_ptr.add(i) };
                let v = unsafe { *objs_ptr.add(i) };
                let ks = cf::read_cf_string(k).unwrap_or_default();
                pairs.push((ks, v));
            }
            if sorted {
                pairs.sort_by(|a, b| a.0.cmp(&b.0));
            }
            out.push('{');
            for (i, (ks, v)) in pairs.into_iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                if pretty {
                    out.push('\n');
                    for _ in 0..(indent + 2) {
                        out.push(' ');
                    }
                }
                json_escape_str(&ks, out);
                out.push(':');
                if pretty {
                    out.push(' ');
                }
                cf_obj_to_json(v, pretty, sorted, indent + 2, out);
            }
            if pretty {
                out.push('\n');
                for _ in 0..indent {
                    out.push(' ');
                }
            }
            out.push('}');
            return;
        }
        if isa == (&raw const OBJC_CLASS_NSCONSTANTARRAY) as usize {
            let count = unsafe { *((obj as usize + 8) as *const usize) }.min(4096);
            let ptrs = unsafe { *((obj as usize + 16) as *const *const *const c_void) };
            if count == 0 || ptrs.is_null() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for i in 0..count {
                if i > 0 {
                    out.push(',');
                }
                if pretty {
                    out.push('\n');
                    for _ in 0..(indent + 2) {
                        out.push(' ');
                    }
                }
                let item = unsafe { *ptrs.add(i) };
                cf_obj_to_json(item, pretty, sorted, indent + 2, out);
            }
            if pretty {
                out.push('\n');
                for _ in 0..indent {
                    out.push(' ');
                }
            }
            out.push(']');
            return;
        }
    }
    if tid == cf::cf_array_get_type_id() {
        let n = cf::cf_array_get_count(obj).max(0) as usize;
        if n == 0 {
            out.push_str("[]");
            return;
        }
        out.push('[');
        for i in 0..n {
            if i > 0 {
                out.push(',');
            }
            if pretty {
                out.push('\n');
                for _ in 0..(indent + 2) {
                    out.push(' ');
                }
            }
            let item = cf::cf_array_get_value_at_index(obj, i as isize);
            cf_obj_to_json(item, pretty, sorted, indent + 2, out);
        }
        if pretty {
            out.push('\n');
            for _ in 0..indent {
                out.push(' ');
            }
        }
        out.push(']');
        return;
    }
    if tid == cf::cf_dictionary_get_type_id() {
        let n = cf::cf_dictionary_get_count(obj).max(0) as usize;
        if n == 0 {
            out.push_str("{}");
            return;
        }
        let mut keys = vec![core::ptr::null::<c_void>(); n];
        let mut vals = vec![core::ptr::null::<c_void>(); n];
        cf::cf_dictionary_get_keys_and_values(obj, keys.as_mut_ptr(), vals.as_mut_ptr());
        let mut pairs: Vec<(String, *const c_void)> = Vec::with_capacity(n);
        for i in 0..n {
            let k = cf::read_cf_string(keys[i]).unwrap_or_default();
            pairs.push((k, vals[i]));
        }
        if sorted {
            pairs.sort_by(|a, b| a.0.cmp(&b.0));
        }
        out.push('{');
        for (idx, (k, v)) in pairs.iter().enumerate() {
            if idx > 0 {
                out.push(',');
            }
            if pretty {
                out.push('\n');
                for _ in 0..(indent + 2) {
                    out.push(' ');
                }
            }
            json_escape_str(k, out);
            out.push(':');
            if pretty {
                out.push(' ');
            }
            cf_obj_to_json(*v, pretty, sorted, indent + 2, out);
        }
        if pretty {
            out.push('\n');
            for _ in 0..indent {
                out.push(' ');
            }
        }
        out.push('}');
        return;
    }
    out.push_str("null");
}

struct CfJsonParser<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> CfJsonParser<'a> {
    fn skip_ws(&mut self) {
        while self.pos < self.src.len() && matches!(self.src[self.pos], b' ' | b'\t' | b'\r' | b'\n') {
            self.pos += 1;
        }
    }

    fn peek(&mut self) -> Option<u8> {
        self.skip_ws();
        self.src.get(self.pos).copied()
    }

    fn parse_val(&mut self) -> Option<*mut c_void> {
        match self.peek()? {
            b'{' => self.parse_obj(),
            b'[' => self.parse_arr(),
            b'"' => {
                let s = self.parse_str()?;
                Some(cf::create_cf_string_from_str(&s))
            }
            b't' if self.src.get(self.pos..self.pos + 4) == Some(b"true") => {
                self.pos += 4;
                let v = 1i64;
                let n = cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void);
                mark_bool_number(n as usize);
                Some(n)
            }
            b'f' if self.src.get(self.pos..self.pos + 5) == Some(b"false") => {
                self.pos += 5;
                let v = 0i64;
                let n = cf::cf_number_create(core::ptr::null(), 4, (&raw const v) as *const c_void);
                mark_bool_number(n as usize);
                Some(n)
            }
            b'n' if self.src.get(self.pos..self.pos + 4) == Some(b"null") => {
                self.pos += 4;
                Some(json_nsnull_ptr())
            }
            b'-' | b'0'..=b'9' => self.parse_num(),
            _ => None,
        }
    }

    fn parse_str(&mut self) -> Option<String> {
        self.skip_ws();
        if self.src.get(self.pos) != Some(&b'"') {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        while self.pos < self.src.len() {
            let b = self.src[self.pos];
            self.pos += 1;
            if b == b'"' {
                return Some(out);
            }
            if b == b'\\' {
                let esc = *self.src.get(self.pos)?;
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
                        let hx = std::str::from_utf8(self.src.get(self.pos..self.pos + 4)?).ok()?;
                        let cp = u32::from_str_radix(hx, 16).ok()?;
                        self.pos += 4;
                        out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                    }
                    c => out.push(c as char),
                }
            } else {
                let start = self.pos - 1;
                let w = if b < 0x80 {
                    1
                } else if (b & 0xE0) == 0xC0 {
                    2
                } else if (b & 0xF0) == 0xE0 {
                    3
                } else {
                    4
                };
                let end = (start + w).min(self.src.len());
                out.push_str(&String::from_utf8_lossy(&self.src[start..end]));
                self.pos = end;
            }
        }
        None
    }

    fn parse_num(&mut self) -> Option<*mut c_void> {
        let start = self.pos;
        let mut is_float = false;
        if self.src.get(self.pos) == Some(&b'-') {
            self.pos += 1;
        }
        while self.pos < self.src.len()
            && matches!(self.src[self.pos], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
        {
            if matches!(self.src[self.pos], b'.' | b'e' | b'E') {
                is_float = true;
            }
            self.pos += 1;
        }
        let s = std::str::from_utf8(&self.src[start..self.pos]).ok()?;
        if !is_float {
            if let Ok(iv) = s.parse::<i64>() {
                return Some(cf::cf_number_create(
                    core::ptr::null(),
                    4,
                    (&raw const iv) as *const c_void,
                ));
            }
        }
        let fv = s.parse::<f64>().ok()?;
        Some(cf::cf_number_create(
            core::ptr::null(),
            13,
            (&raw const fv) as *const c_void,
        ))
    }

    fn parse_arr(&mut self) -> Option<*mut c_void> {
        self.pos += 1;
        let mut items: Vec<*const c_void> = Vec::new();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Some(cf::cf_array_create(
                core::ptr::null(),
                core::ptr::null(),
                0,
                core::ptr::null(),
            ));
        }
        loop {
            items.push(self.parse_val()? as *const c_void);
            match self.peek()? {
                b',' => self.pos += 1,
                b']' => {
                    self.pos += 1;
                    return Some(cf::cf_array_create(
                        core::ptr::null(),
                        items.as_ptr(),
                        items.len() as isize,
                        core::ptr::null(),
                    ));
                }
                _ => return None,
            }
        }
    }

    fn parse_obj(&mut self) -> Option<*mut c_void> {
        self.pos += 1;
        let dict = cf::cf_dictionary_create_mutable(
            core::ptr::null(),
            0,
            core::ptr::null(),
            core::ptr::null(),
        );
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Some(dict);
        }
        let mut seen = BTreeMap::new();
        loop {
            let k = self.parse_str()?;
            if self.peek()? != b':' {
                return None;
            }
            self.pos += 1;
            let v = self.parse_val()?;
            seen.insert(k, v);
            match self.peek()? {
                b',' => self.pos += 1,
                b'}' => {
                    self.pos += 1;
                    for (ks, vp) in seen {
                        let kcf = cf::create_cf_string_from_str(&ks);
                        cf::cf_dictionary_set_value(dict, kcf as *const c_void, vp as *const c_void);
                    }
                    return Some(dict);
                }
                _ => return None,
            }
        }
    }
}

#[allow(unused_variables)]
pub(super) fn dispatch(args: &MsgArgs, handled: &mut bool) -> *mut c_void {
    let MsgArgs {
        self_obj,
        sname,
        a1,
        a2,
        a3,
        a4,
        xmm0,
        xmm1,
        stack_rect,
        ..
    } = *args;

    match sname {
        // --- NSString (NSPathUtilities) ---
        "stringByAppendingPathComponent:" => {
            let base = cf::read_cf_string(self_obj).unwrap_or_default();
            let comp = cf::read_cf_string(a1).unwrap_or_default();
            let joined = if base.is_empty() {
                comp
            } else if comp.is_empty() {
                base
            } else if comp.starts_with('/') {
                format!("{}/{}", base.trim_end_matches('/'), comp.trim_start_matches('/'))
            } else if base == "/" {
                format!("/{comp}")
            } else {
                format!("{}/{}", base.trim_end_matches('/'), comp)
            };
            cf::create_cf_string_from_str(&joined)
        }
        "lastPathComponent" => {
            let s = cf::read_cf_string(self_obj)
                .or_else(|| cf::read_cf_url_path(self_obj))
                .unwrap_or_default();
            let trimmed = s.trim_end_matches('/');
            let out = if trimmed.is_empty() && s.starts_with('/') {
                "/"
            } else {
                Path::new(trimmed)
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or(trimmed)
            };
            cf::create_cf_string_from_str(out)
        }
        "stringByDeletingLastPathComponent" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            let trimmed = s.trim_end_matches('/');
            let parent = Path::new(trimmed)
                .parent()
                .and_then(|p| p.to_str())
                .unwrap_or("");
            cf::create_cf_string_from_str(parent)
        }
        "pathExtension" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            let ext = Path::new(s.trim_end_matches('/'))
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("");
            cf::create_cf_string_from_str(ext)
        }
        "stringByDeletingPathExtension" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            let p = Path::new(s.trim_end_matches('/'));
            let out = match (p.parent(), p.file_stem()) {
                (Some(par), Some(stem)) if !par.as_os_str().is_empty() => {
                    par.join(stem).to_string_lossy().into_owned()
                }
                (_, Some(stem)) => stem.to_string_lossy().into_owned(),
                _ => s,
            };
            cf::create_cf_string_from_str(&out)
        }
        "stringByAppendingPathExtension:" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            let ext = cf::read_cf_string(a1).unwrap_or_default();
            let out = if ext.is_empty() {
                s
            } else {
                format!("{}.{}", s.trim_end_matches('/'), ext.trim_start_matches('.'))
            };
            cf::create_cf_string_from_str(&out)
        }
        "stringByExpandingTildeInPath" | "stringByStandardizingPath" => {
            let mut s = cf::read_cf_string(self_obj).unwrap_or_default();
            if s == "~" || s.starts_with("~/") {
                let home = if darwin_sys::vfs::get_prefix_macos_root().is_some() {
                    "/Users/user".to_string()
                } else {
                    std::env::var("HOME").unwrap_or_else(|_| "/tmp".to_string())
                };
                s = format!("{}{}", home.trim_end_matches('/'), &s[1..]);
            }
            if sname == "stringByStandardizingPath" {
                let mut norm = PathBuf::new();
                for c in Path::new(&s).components() {
                    match c {
                        Component::CurDir => {}
                        Component::ParentDir => {
                            norm.pop();
                        }
                        other => norm.push(other.as_os_str()),
                    }
                }
                if !norm.as_os_str().is_empty() {
                    s = norm.to_string_lossy().into_owned();
                }
            }
            cf::create_cf_string_from_str(&s)
        }
        "isAbsolutePath" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            (if s.starts_with('/') || s.starts_with('~') { 1usize } else { 0usize }) as *mut c_void
        }
        "pathComponents" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            let mut ptrs: Vec<*const c_void> = Vec::new();
            for c in Path::new(&s).components() {
                let piece = c.as_os_str().to_string_lossy();
                ptrs.push(cf::create_cf_string_from_str(&piece) as *const c_void);
            }
            cf::cf_array_create(
                core::ptr::null(),
                ptrs.as_ptr(),
                ptrs.len() as isize,
                core::ptr::null(),
            )
        }

        // --- NSString <-> NSData Encoding ---
        "dataUsingEncoding:" | "dataUsingEncoding:allowLossyConversion:" => {
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            cf::cf_data_create(core::ptr::null(), s.as_ptr(), s.len() as isize)
        }
        "initWithData:encoding:" => {
            if a1.is_null() {
                return cf::create_cf_string_from_str("");
            }
            let len = cf::cf_data_get_length(a1).max(0) as usize;
            let ptr = cf::cf_data_get_byte_ptr(a1);
            let s = if ptr.is_null() || len == 0 {
                String::new()
            } else {
                let slice = unsafe { core::slice::from_raw_parts(ptr, len) };
                String::from_utf8_lossy(slice).into_owned()
            };
            cf::create_cf_string_from_str(&s)
        }

        // --- NSBundle Resource & PlugIn Discovery ---
        "builtInPlugInsPath" => {
            let root = bundle_root_for(self_obj);
            cf::create_cf_string_from_str(&root.join("Contents/PlugIns").to_string_lossy())
        }
        "bundleWithPath:" | "initWithPath:" => {
            let Some(p) = read_path_arg(a1) else {
                return core::ptr::null_mut();
            };
            let inst = if is_objc_class(self_obj) {
                objc_alloc(self_obj)
            } else {
                self_obj
            };
            NSBUNDLE_PATHS.lock().insert(inst as usize, p);
            inst
        }
        "principalClass" => {
            let _ = nsbundle_try_load(self_obj as usize);
            let root = bundle_root_for(self_obj);
            let info = std::fs::read_to_string(root.join("Contents/Info.plist")).unwrap_or_default();
            if let Some(cls_name) = info_plist_string(&info, "NSPrincipalClass") {
                if let Ok(cname) = std::ffi::CString::new(cls_name) {
                    let cls = objc_look_up_class(cname.as_ptr());
                    if !cls.is_null() {
                        return cls as *mut c_void;
                    }
                }
            }
            core::ptr::null_mut()
        }
        "pathForResource:ofType:" | "pathForResource:ofType:inDirectory:" => {
            let res_name = cf::read_cf_string(a1).unwrap_or_default();
            let ext = cf::read_cf_string(a2 as *const c_void).unwrap_or_default();
            let subdir = if sname == "pathForResource:ofType:inDirectory:" {
                cf::read_cf_string(a3 as *const c_void).unwrap_or_default()
            } else {
                String::new()
            };
            let fname = if ext.is_empty() {
                res_name
            } else {
                format!("{res_name}.{ext}")
            };
            let res_root = bundle_root_for(self_obj).join("Contents/Resources");
            let mut candidates = Vec::new();
            if !subdir.is_empty() {
                candidates.push(res_root.join(&subdir).join(&fname));
            }
            candidates.push(res_root.join(&fname));
            candidates.push(res_root.join("Base.lproj").join(&fname));
            candidates.push(res_root.join("en.lproj").join(&fname));
            for cand in candidates {
                if cand.exists() {
                    return cf::create_cf_string_from_str(&cand.to_string_lossy());
                }
            }
            core::ptr::null_mut()
        }
        "URLForResource:withExtension:" => {
            let res_name = cf::read_cf_string(a1).unwrap_or_default();
            let ext = cf::read_cf_string(a2 as *const c_void).unwrap_or_default();
            let fname = if ext.is_empty() {
                res_name
            } else {
                format!("{res_name}.{ext}")
            };
            let res_root = bundle_root_for(self_obj).join("Contents/Resources");
            for cand in [
                res_root.join(&fname),
                res_root.join("Base.lproj").join(&fname),
                res_root.join("en.lproj").join(&fname),
            ] {
                if cand.exists() {
                    let s = cf::create_cf_string_from_str(&cand.to_string_lossy());
                    return cf::cf_url_create_with_file_system_path(core::ptr::null(), s, 0, 0);
                }
            }
            core::ptr::null_mut()
        }

        // --- NSFileManager ---
        "currentDirectoryPath" => {
            let cwd = std::env::current_dir()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|_| ".".to_string());
            cf::create_cf_string_from_str(&cwd)
        }
        "fileExistsAtPath:" => {
            let Some(p) = read_path_arg(a1) else {
                return core::ptr::null_mut();
            };
            let host = translate_host_path(&p);
            (if Path::new(&host).exists() { 1usize } else { 0usize }) as *mut c_void
        }
        "fileExistsAtPath:isDirectory:" => {
            let Some(p) = read_path_arg(a1) else {
                return core::ptr::null_mut();
            };
            let host = translate_host_path(&p);
            let meta = std::fs::metadata(&host);
            if let Ok(m) = meta {
                if a2 != 0 {
                    unsafe { *(a2 as *mut u8) = if m.is_dir() { 1 } else { 0 } };
                }
                1usize as *mut c_void
            } else {
                if a2 != 0 {
                    unsafe { *(a2 as *mut u8) = 0 };
                }
                core::ptr::null_mut()
            }
        }
        "createDirectoryAtPath:withIntermediateDirectories:attributes:error:"
        | "createDirectoryAtURL:withIntermediateDirectories:attributes:error:" => {
            if a4 != 0 {
                unsafe { *(a4 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            let Some(p) = read_path_arg(a1) else {
                return core::ptr::null_mut();
            };
            let host = translate_host_path(&p);
            let res = if a2 != 0 {
                std::fs::create_dir_all(&host)
            } else {
                std::fs::create_dir(&host)
            };
            (if res.is_ok() || Path::new(&host).is_dir() { 1usize } else { 0usize }) as *mut c_void
        }
        "removeItemAtPath:error:" | "removeItemAtURL:error:" => {
            if a2 != 0 {
                unsafe { *(a2 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            let Some(p) = read_path_arg(a1) else {
                return core::ptr::null_mut();
            };
            let host = translate_host_path(&p);
            let hp = Path::new(&host);
            let ok = if hp.is_dir() {
                std::fs::remove_dir_all(hp).is_ok()
            } else {
                std::fs::remove_file(hp).is_ok()
            };
            (if ok { 1usize } else { 0usize }) as *mut c_void
        }

        // --- NSData & NSString File I/O ---
        "writeToFile:atomically:" | "writeToURL:atomically:" | "writeToFile:options:error:" => {
            if sname == "writeToFile:options:error:" && a3 != 0 {
                unsafe { *(a3 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            let Some(p) = read_path_arg(a1) else {
                return core::ptr::null_mut();
            };
            let host = translate_host_path(&p);
            if let Some(par) = Path::new(&host).parent() {
                let _ = std::fs::create_dir_all(par);
            }
            if cf::cf_get_type_id(self_obj) == cf::cf_data_get_type_id() {
                let len = cf::cf_data_get_length(self_obj).max(0) as usize;
                let ptr = cf::cf_data_get_byte_ptr(self_obj);
                let slice = if ptr.is_null() || len == 0 {
                    &[][..]
                } else {
                    unsafe { core::slice::from_raw_parts(ptr, len) }
                };
                return (if std::fs::write(&host, slice).is_ok() { 1usize } else { 0usize })
                    as *mut c_void;
            }
            if let Some(s) = cf::read_cf_string(self_obj) {
                return (if std::fs::write(&host, s.as_bytes()).is_ok() { 1usize } else { 0usize })
                    as *mut c_void;
            }
            core::ptr::null_mut()
        }
        "writeToFile:atomically:encoding:error:" | "writeToURL:atomically:encoding:error:" => {
            if a4 != 0 {
                unsafe { *(a4 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            let Some(p) = read_path_arg(a1) else {
                return core::ptr::null_mut();
            };
            let host = translate_host_path(&p);
            if let Some(par) = Path::new(&host).parent() {
                let _ = std::fs::create_dir_all(par);
            }
            let s = cf::read_cf_string(self_obj).unwrap_or_default();
            (if std::fs::write(&host, s.as_bytes()).is_ok() { 1usize } else { 0usize })
                as *mut c_void
        }
        "dataWithContentsOfFile:"
        | "dataWithContentsOfURL:"
        | "dataWithContentsOfFile:options:error:"
        | "dataWithContentsOfURL:options:error:"
        | "initWithContentsOfFile:options:error:"
        | "initWithContentsOfURL:options:error:"
        | "initWithContentsOfURL:" => {
            if matches!(
                sname,
                "dataWithContentsOfFile:options:error:"
                    | "dataWithContentsOfURL:options:error:"
                    | "initWithContentsOfFile:options:error:"
                    | "initWithContentsOfURL:options:error:"
            ) && a3 != 0
            {
                unsafe { *(a3 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            let Some(p) = read_path_arg(a1) else {
                return core::ptr::null_mut();
            };
            let host = translate_host_path(&p);
            let Ok(bytes) = std::fs::read(&host) else {
                return core::ptr::null_mut();
            };
            if sname == "initWithContentsOfURL:" {
                let cname = obj_class_label(self_obj);
                if matches!(
                    cname.as_str(),
                    "NSDictionary" | "NSMutableDictionary" | "NSArray" | "NSMutableArray"
                ) {
                    let data = cf::cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize);
                    let plist = cf::cf_property_list_create_with_data(
                        core::ptr::null(),
                        data,
                        0,
                        core::ptr::null_mut(),
                        core::ptr::null_mut(),
                    );
                    if !data.is_null() {
                        cf::cf_release(data);
                    }
                    return plist;
                }
                if matches!(cname.as_str(), "NSString" | "NSMutableString") {
                    return cf::create_cf_string_from_str(&String::from_utf8_lossy(&bytes));
                }
            }
            cf::cf_data_create(core::ptr::null(), bytes.as_ptr(), bytes.len() as isize)
        }
        "stringWithContentsOfFile:encoding:error:" | "stringWithContentsOfURL:encoding:error:" => {
            if a3 != 0 {
                unsafe { *(a3 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            let Some(p) = read_path_arg(a1) else {
                return core::ptr::null_mut();
            };
            let host = translate_host_path(&p);
            let Ok(txt) = std::fs::read_to_string(&host) else {
                return core::ptr::null_mut();
            };
            cf::create_cf_string_from_str(&txt)
        }

        // --- NSValue ---
        "valueWithBytes:objCType:" | "initWithBytes:objCType:" => {
            if a1.is_null() || a2 == 0 {
                return core::ptr::null_mut();
            }
            let ctype = unsafe { CStr::from_ptr(a2 as *const c_char) };
            let sz = objc_encode_size(ctype.to_str().unwrap_or("Q"));
            let bytes = unsafe { core::slice::from_raw_parts(a1 as *const u8, sz) }.to_vec();
            let cls = objc_look_up_class(c"NSValue".as_ptr());
            let inst = if is_objc_class(self_obj) {
                objc_alloc(if cls.is_null() { self_obj } else { cls as *mut c_void })
            } else {
                self_obj
            };
            NSVALUE_BYTES.lock().insert(
                inst as usize,
                NsValuePayload {
                    bytes,
                    objc_type: ctype.to_owned(),
                },
            );
            inst
        }
        "valueWithRect:" => {
            let r = stack_rect;
            let bytes = unsafe {
                core::slice::from_raw_parts(
                    (&raw const r) as *const u8,
                    core::mem::size_of::<darwin_gui::coregraphics::CGRect>(),
                )
            }
            .to_vec();
            let cls = objc_look_up_class(c"NSValue".as_ptr());
            let inst = objc_alloc(if cls.is_null() { self_obj } else { cls as *mut c_void });
            NSVALUE_BYTES.lock().insert(
                inst as usize,
                NsValuePayload {
                    bytes,
                    objc_type: std::ffi::CString::new("{CGRect={CGPoint=dd}{CGSize=dd}}").unwrap(),
                },
            );
            inst
        }
        "valueWithSize:" | "valueWithPoint:" => {
            let pair = [xmm0, xmm1];
            let bytes = unsafe {
                core::slice::from_raw_parts(
                    pair.as_ptr() as *const u8,
                    core::mem::size_of::<[f64; 2]>(),
                )
            }
            .to_vec();
            let enc = if sname == "valueWithSize:" {
                "{CGSize=dd}"
            } else {
                "{CGPoint=dd}"
            };
            let cls = objc_look_up_class(c"NSValue".as_ptr());
            let inst = objc_alloc(if cls.is_null() { self_obj } else { cls as *mut c_void });
            NSVALUE_BYTES.lock().insert(
                inst as usize,
                NsValuePayload {
                    bytes,
                    objc_type: std::ffi::CString::new(enc).unwrap(),
                },
            );
            inst
        }
        "getValue:" | "getValue:size:" => {
            if !a1.is_null() {
                if let Some(p) = NSVALUE_BYTES.lock().get(&(self_obj as usize)) {
                    let cap = if sname == "getValue:size:" {
                        p.bytes.len().min(a2)
                    } else {
                        p.bytes.len()
                    };
                    unsafe {
                        core::ptr::copy_nonoverlapping(p.bytes.as_ptr(), a1 as *mut u8, cap);
                    }
                }
            }
            core::ptr::null_mut()
        }
        "objCType" => {
            if let Some(p) = NSVALUE_BYTES.lock().get(&(self_obj as usize)) {
                static INTERNED_TYPES: std::sync::Mutex<Vec<std::ffi::CString>> =
                    std::sync::Mutex::new(Vec::new());
                let mut g = INTERNED_TYPES.lock().unwrap();
                if let Some(existing) = g.iter().find(|c| c.as_bytes() == p.objc_type.as_bytes()) {
                    return existing.as_ptr() as *mut c_void;
                }
                g.push(p.objc_type.clone());
                return g.last().unwrap().as_ptr() as *mut c_void;
            }
            c"@".as_ptr() as *mut c_void
        }

        // --- NSJSONSerialization ---
        "dataWithJSONObject:options:error:" => {
            if a3 != 0 {
                unsafe { *(a3 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            if a1.is_null() {
                return core::ptr::null_mut();
            }
            let pretty = (a2 & 1) != 0;
            let sorted = (a2 & 2) != 0;
            let mut out = String::new();
            cf_obj_to_json(a1, pretty, sorted, 0, &mut out);
            cf::cf_data_create(core::ptr::null(), out.as_ptr(), out.len() as isize)
        }
        "JSONObjectWithData:options:error:" => {
            if a3 != 0 {
                unsafe { *(a3 as *mut *mut c_void) = core::ptr::null_mut() };
            }
            if a1.is_null() {
                return core::ptr::null_mut();
            }
            let len = cf::cf_data_get_length(a1).max(0) as usize;
            let ptr = cf::cf_data_get_byte_ptr(a1);
            if ptr.is_null() || len == 0 {
                return core::ptr::null_mut();
            }
            let slice = unsafe { core::slice::from_raw_parts(ptr, len) };
            let mut parser = CfJsonParser { src: slice, pos: 0 };
            parser.parse_val().unwrap_or(core::ptr::null_mut())
        }
        "isValidJSONObject:" => (if !a1.is_null() { 1usize } else { 0usize }) as *mut c_void,

        _ => {
            *handled = false;
            core::ptr::null_mut()
        }
    }
}

pub(super) const SELECTORS: &[&str] = &[
    "stringByAppendingPathComponent:",
    "lastPathComponent",
    "stringByDeletingLastPathComponent",
    "pathExtension",
    "stringByDeletingPathExtension",
    "stringByAppendingPathExtension:",
    "stringByExpandingTildeInPath",
    "stringByStandardizingPath",
    "isAbsolutePath",
    "pathComponents",
    "dataUsingEncoding:",
    "dataUsingEncoding:allowLossyConversion:",
    "initWithData:encoding:",
    "builtInPlugInsPath",
    "bundleWithPath:",
    "initWithPath:",
    "principalClass",
    "pathForResource:ofType:",
    "pathForResource:ofType:inDirectory:",
    "URLForResource:withExtension:",
    "currentDirectoryPath",
    "fileExistsAtPath:",
    "fileExistsAtPath:isDirectory:",
    "createDirectoryAtPath:withIntermediateDirectories:attributes:error:",
    "createDirectoryAtURL:withIntermediateDirectories:attributes:error:",
    "removeItemAtPath:error:",
    "removeItemAtURL:error:",
    "writeToFile:atomically:",
    "writeToURL:atomically:",
    "writeToFile:options:error:",
    "writeToFile:atomically:encoding:error:",
    "writeToURL:atomically:encoding:error:",
    "dataWithContentsOfFile:",
    "dataWithContentsOfURL:",
    "dataWithContentsOfFile:options:error:",
    "dataWithContentsOfURL:options:error:",
    "initWithContentsOfFile:options:error:",
    "initWithContentsOfURL:options:error:",
    "initWithContentsOfURL:",
    "stringWithContentsOfFile:encoding:error:",
    "stringWithContentsOfURL:encoding:error:",
    "valueWithBytes:objCType:",
    "initWithBytes:objCType:",
    "valueWithRect:",
    "valueWithSize:",
    "valueWithPoint:",
    "getValue:",
    "getValue:size:",
    "objCType",
    "dataWithJSONObject:options:error:",
    "JSONObjectWithData:options:error:",
    "isValidJSONObject:",
];
