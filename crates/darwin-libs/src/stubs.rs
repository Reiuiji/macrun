//! Shared helpers and lazy O(log N) binary-search index for bulk Xcode SDK
//! symbol stub manifests embedded from `crates/darwin-libs/symbols/`.

use core::ffi::c_void;
use std::cell::Cell;
use std::collections::HashMap;
use std::ffi::CString;
use std::sync::{LazyLock, Mutex, OnceLock};

use crate::cf::leak_cf_string_cell;
use crate::objc::{
    OBJC_CLASS_NSOBJECT, ObjcClass, objc_allocate_class_pair, objc_look_up_class,
    objc_register_class_pair,
};

pub(crate) type StringConstantCache = OnceLock<Vec<(&'static str, usize)>>;
pub(crate) type ObjcClassCache = OnceLock<Vec<(&'static str, &'static str, usize, usize)>>;

thread_local! {
    static CLASS_LOOKUP_DEPTH: Cell<u32> = const { Cell::new(0) };
}

struct SortedList(&'static [&'static str]);

impl SortedList {
    fn from_manifest(manifest: &'static str) -> Self {
        let vec: Vec<&'static str> = manifest
            .lines()
            .map(|l| l.trim_end_matches('\r'))
            .filter(|l| !l.is_empty() && !l.starts_with('#'))
            .collect();
        Self(Box::leak(vec.into_boxed_slice()))
    }

    #[inline]
    fn contains(&self, sym: &str) -> bool {
        self.0.binary_search(&sym).is_ok()
    }
}

struct SortedKvList(&'static [(&'static str, &'static str)]);

impl SortedKvList {
    fn from_manifest(manifest: &'static str) -> Self {
        let vec: Vec<(&'static str, &'static str)> = manifest
            .lines()
            .filter_map(|l| {
                let t = l.trim_end_matches('\r');
                if t.is_empty() || t.starts_with('#') {
                    return None;
                }
                match t.split_once('\t') {
                    Some((k, v)) => Some((k, v)),
                    None => Some((t, "")),
                }
            })
            .collect();
        Self(Box::leak(vec.into_boxed_slice()))
    }

    #[inline]
    fn get(&self, key: &str) -> Option<(&'static str, &'static str)> {
        let idx = self.0.binary_search_by_key(&key, |&(k, _)| k).ok()?;
        Some(self.0[idx])
    }
}

struct LazySdkIndex {
    // Ordered to match original fallback registration priority in `LibSystemResolver::new()`:
    // foundation_ext -> appkit_ext -> cf_ext -> cg_ext -> tier1 -> tier2 -> libsystem
    string_lists: [SortedKvList; 6],
    class_lists: [SortedKvList; 7],
    uttype_singletons: SortedList,
    xpc_types: SortedList,
    func_lists: [(SortedList, fn() -> usize); 5],
}

static SDK_INDEX: LazyLock<LazySdkIndex> = LazyLock::new(|| LazySdkIndex {
    string_lists: [
        SortedKvList::from_manifest(include_str!("../symbols/foundation/strings.tsv")),
        SortedKvList::from_manifest(include_str!("../symbols/appkit/strings.tsv")),
        SortedKvList::from_manifest(include_str!("../symbols/cf/strings.tsv")),
        SortedKvList::from_manifest(include_str!("../symbols/cg/strings.tsv")),
        SortedKvList::from_manifest(include_str!("../symbols/tier1/strings.tsv")),
        SortedKvList::from_manifest(include_str!("../symbols/tier2/strings.tsv")),
    ],
    class_lists: [
        SortedKvList::from_manifest(include_str!("../symbols/foundation/classes.tsv")),
        SortedKvList::from_manifest(include_str!("../symbols/appkit/classes.tsv")),
        SortedKvList::from_manifest(include_str!("../symbols/cf/classes.txt")),
        SortedKvList::from_manifest(include_str!("../symbols/cg/classes.txt")),
        SortedKvList::from_manifest(include_str!("../symbols/tier1/classes.txt")),
        SortedKvList::from_manifest(include_str!("../symbols/tier2/classes.txt")),
        SortedKvList::from_manifest(include_str!("../symbols/libsystem/classes.txt")),
    ],
    uttype_singletons: SortedList::from_manifest(include_str!("../symbols/tier2/uttypes.txt")),
    xpc_types: SortedList::from_manifest(include_str!("../symbols/libsystem/xpc_types.txt")),
    func_lists: [
        (
            SortedList::from_manifest(include_str!("../symbols/cf/funcs.txt")),
            || crate::cf_ext::darwin_cf_ret_zero as *const () as usize,
        ),
        (
            SortedList::from_manifest(include_str!("../symbols/cg/funcs.txt")),
            || crate::cg_ext::darwin_cg_ret_zero as *const () as usize,
        ),
        (
            SortedList::from_manifest(include_str!("../symbols/tier1/funcs.txt")),
            || crate::frameworks_tier1_ext::darwin_t1_ret_zero as *const () as usize,
        ),
        (
            SortedList::from_manifest(include_str!("../symbols/tier2/funcs.txt")),
            || crate::frameworks_tier2_ext::darwin_t2_ret_zero as *const () as usize,
        ),
        (
            SortedList::from_manifest(include_str!("../symbols/libsystem/funcs.txt")),
            || crate::libsystem_ext::darwin_libsys_ret_zero as *const () as usize,
        ),
    ],
});

static LAZY_STRING_CELLS: LazyLock<Mutex<HashMap<&'static str, usize>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));
static LAZY_CLASS_PAIRS: LazyLock<Mutex<HashMap<&'static str, (usize, usize)>>> =
    LazyLock::new(|| Mutex::new(HashMap::new()));

fn materialize_class_pair(name: &'static str, super_name: Option<&str>) -> (usize, usize) {
    if let Some(&pair) = LAZY_CLASS_PAIRS.lock().unwrap().get(name) {
        return pair;
    }
    let sup_cls = super_name
        .filter(|s| !s.is_empty() && *s != name)
        .and_then(|s| CString::new(s).ok())
        .map(|cs| objc_look_up_class(cs.as_ptr()))
        .filter(|p| !p.is_null())
        .unwrap_or((&raw const OBJC_CLASS_NSOBJECT) as *const c_void);

    let cls_ptr = if let Ok(cs) = CString::new(name) {
        let pair = objc_allocate_class_pair(sup_cls as *const ObjcClass, cs.as_ptr(), 0);
        if !pair.is_null() {
            objc_register_class_pair(pair);
            pair as usize
        } else {
            (&raw const OBJC_CLASS_NSOBJECT) as usize
        }
    } else {
        (&raw const OBJC_CLASS_NSOBJECT) as usize
    };
    let meta_ptr = unsafe { (*(cls_ptr as *const ObjcClass)).isa as usize };
    let mut guard = LAZY_CLASS_PAIRS.lock().unwrap();
    *guard.entry(name).or_insert((cls_ptr, meta_ptr))
}

/// Look up an ObjC class name in the sorted SDK class manifests and materialize
/// its `(class_ptr, metaclass_ptr)` pair (recursively materializing any SDK
/// superclass first). Returns `None` if `class_name` is not in the SDK catalogs.
pub(crate) fn lookup_or_materialize_sdk_class(class_name: &str) -> Option<(usize, usize)> {
    let depth = CLASS_LOOKUP_DEPTH.with(|d| d.get());
    if depth >= 16 {
        return None;
    }
    let idx = &*SDK_INDEX;
    let mut found: Option<(&'static str, &'static str)> = None;
    for list in &idx.class_lists {
        if let Some(entry) = list.get(class_name) {
            found = Some(entry);
            break;
        }
    }
    let (static_name, super_name) = found?;
    if let Some(&pair) = LAZY_CLASS_PAIRS.lock().unwrap().get(static_name) {
        return Some(pair);
    }
    CLASS_LOOKUP_DEPTH.with(|d| d.set(depth + 1));
    let pair = materialize_class_pair(
        static_name,
        (!super_name.is_empty()).then_some(super_name),
    );
    CLASS_LOOKUP_DEPTH.with(|d| d.set(depth));
    Some(pair)
}

/// Resolve a symbol on demand against the embedded Xcode SDK stub manifests
/// using O(log N) binary search, materializing CFString cells or ObjC class
/// pairs only when first queried.
pub(crate) fn resolve_lazy_sdk_symbol(symbol: &str) -> Option<usize> {
    if let Some(cls_name) = symbol.strip_prefix("_OBJC_CLASS_$_") {
        let cs = CString::new(cls_name).ok()?;
        let ptr = objc_look_up_class(cs.as_ptr());
        if !ptr.is_null() {
            return Some(ptr as usize);
        }
        return lookup_or_materialize_sdk_class(cls_name).map(|(c, _)| c);
    }
    if let Some(cls_name) = symbol.strip_prefix("_OBJC_METACLASS_$_") {
        let cs = CString::new(cls_name).ok()?;
        let ptr = objc_look_up_class(cs.as_ptr());
        if !ptr.is_null() {
            let meta = unsafe { (*(ptr as *const ObjcClass)).isa as usize };
            return Some(meta);
        }
        return lookup_or_materialize_sdk_class(cls_name).map(|(_, m)| m);
    }

    let idx = &*SDK_INDEX;

    // 1. UTTypes & XPC type descriptors (registered before default funcs in tier2/libsystem)
    if idx.uttype_singletons.contains(symbol) {
        return Some((&raw const crate::objc_extra::UTTYPE_APPLICATION_CELL) as usize);
    }
    if idx.xpc_types.contains(symbol) {
        return Some(crate::libsystem_ext::libsys_zero_data_addr());
    }

    // 2. Default zero-returning C function stubs take precedence over `string_lists`
    //    when a symbol is clearly a C function (not a `_k*`, `*Key`, or `*Notification` constant),
    //    preventing jumping into a non-executable CFString heap cell (SIGSEGV si_code=2).
    let looks_like_const_key = symbol.starts_with("_k")
        || symbol.ends_with("Key")
        || symbol.ends_with("Notification")
        || symbol.ends_with("Exception");
    if !looks_like_const_key {
        for (list, stub_fn) in &idx.func_lists {
            if list.contains(symbol) {
                return Some(stub_fn());
            }
        }
    }

    // 3. CFString / NSString constant cells
    for list in &idx.string_lists {
        if let Some((static_sym, val)) = list.get(symbol) {
            let mut guard = LAZY_STRING_CELLS.lock().unwrap();
            let cell = *guard
                .entry(static_sym)
                .or_insert_with(|| leak_cf_string_cell(val));
            return Some(cell);
        }
    }

    // 4. Remaining C function stubs (for `_k*` / `*Key` symbols that weren't in `string_lists`)
    if looks_like_const_key {
        for (list, stub_fn) in &idx.func_lists {
            if list.contains(symbol) {
                return Some(stub_fn());
            }
        }
    }

    None
}

// ============================================================================
// Eager registration helpers (kept for standalone module unit tests)
// ============================================================================

pub(crate) fn register_symbol_list(
    reg: &mut HashMap<&'static str, usize>,
    manifest: &'static str,
    addr: usize,
) {
    for line in manifest.lines() {
        let sym = line.trim();
        if sym.is_empty() || sym.starts_with('#') {
            continue;
        }
        reg.entry(sym).or_insert(addr);
    }
}

pub(crate) fn register_string_constants(
    reg: &mut HashMap<&'static str, usize>,
    cache: &StringConstantCache,
    manifest: &'static str,
) {
    let entries = cache.get_or_init(|| {
        manifest
            .lines()
            .filter_map(|line| {
                let trimmed = line.trim_end_matches('\r');
                if trimmed.is_empty() || trimmed.starts_with('#') {
                    return None;
                }
                let (sym, val) = trimmed.split_once('\t')?;
                Some((sym, leak_cf_string_cell(val)))
            })
            .collect()
    });
    for &(sym, cell) in entries {
        reg.entry(sym).or_insert(cell);
    }
}

pub(crate) fn register_objc_classes(
    reg: &mut HashMap<&'static str, usize>,
    cache: &ObjcClassCache,
    manifest: &'static str,
) {
    let entries = cache.get_or_init(|| {
        let mut out = Vec::new();
        for line in manifest.lines() {
            let trimmed = line.trim_end_matches('\r');
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let (name, super_name) = match trimmed.split_once('\t') {
                Some((n, s)) => (n, Some(s)),
                None => (trimmed, None),
            };
            let existing = CString::new(name)
                .ok()
                .map(|cs| objc_look_up_class(cs.as_ptr()))
                .unwrap_or(core::ptr::null());
            let cls_ptr = if !existing.is_null() {
                existing as usize
            } else {
                materialize_class_pair(name, super_name).0
            };
            let meta_ptr = unsafe { (*(cls_ptr as *const ObjcClass)).isa as usize };
            let cls_sym: &'static str = Box::leak(format!("_OBJC_CLASS_$_{name}").into_boxed_str());
            let meta_sym: &'static str =
                Box::leak(format!("_OBJC_METACLASS_$_{name}").into_boxed_str());
            out.push((cls_sym, meta_sym, cls_ptr, meta_ptr));
        }
        out
    });
    for &(cls_sym, meta_sym, cls_ptr, meta_ptr) in entries {
        reg.entry(cls_sym).or_insert(cls_ptr);
        reg.entry(meta_sym).or_insert(meta_ptr);
    }
}
