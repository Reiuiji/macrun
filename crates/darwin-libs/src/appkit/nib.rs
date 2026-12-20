//! Compiled Interface Builder `NIBArchive` parser (the `keyedobjects.nib` / flattened `.nib`
//! format emitted by `ibtool` for macOS 10.8+ deployment targets).
//!
//! Layout (all integers little-endian):
//!
//! ```text
//! "NIBArchive" | u32 1 | u32 10 | objCount objOff | keyCount keyOff | valCount valOff | clsCount clsOff
//! objects : { varint classIdx, varint firstValueIdx, varint valueCount }*
//! keys    : { varint len, utf8 bytes }*
//! values  : { varint keyIdx, u8 type, payload }*
//! classes : { varint len (incl. NUL), varint extraCount, u32 extra[extraCount], name bytes }*
//! ```
//!
//! Varints store 7 bits per byte, least-significant group first; the high bit marks the *final* byte.
//!
//! This module is pure data parsing (no FFI) so it can be unit tested in isolation; the AppKit side
//! (`NSApplicationMain`) turns the resulting [`NibMainPlan`] into live guest objects.

use std::path::{Path, PathBuf};

#[derive(Debug, Clone, PartialEq)]
pub enum NibValue {
    Int(i64),
    Bool(bool),
    Float(f64),
    Data(Vec<u8>),
    Nil,
    Object(usize),
}

#[derive(Debug, Clone)]
pub struct NibObject {
    pub class_name: String,
    pub values: Vec<(String, NibValue)>,
}

#[derive(Debug, Clone, Default)]
pub struct NibArchive {
    pub objects: Vec<NibObject>,
}

struct Reader<'a> {
    b: &'a [u8],
    i: usize,
}

impl<'a> Reader<'a> {
    fn at(b: &'a [u8], i: usize) -> Self {
        Self { b, i }
    }
    fn u8(&mut self) -> Option<u8> {
        let v = *self.b.get(self.i)?;
        self.i += 1;
        Some(v)
    }
    fn bytes(&mut self, n: usize) -> Option<&'a [u8]> {
        let end = self.i.checked_add(n)?;
        let s = self.b.get(self.i..end)?;
        self.i = end;
        Some(s)
    }
    fn u32(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(self.bytes(4)?.try_into().ok()?))
    }
    fn varint(&mut self) -> Option<usize> {
        let mut r: usize = 0;
        let mut shift = 0u32;
        loop {
            let c = self.u8()?;
            if shift < usize::BITS {
                r |= ((c & 0x7f) as usize) << shift;
            }
            shift += 7;
            if c & 0x80 != 0 {
                return Some(r);
            }
            if shift > 63 {
                return None;
            }
        }
    }
}

impl NibArchive {
    pub const MAGIC: &'static [u8] = b"NIBArchive";

    pub fn is_nib_archive(data: &[u8]) -> bool {
        data.starts_with(Self::MAGIC)
    }

    pub fn parse(data: &[u8]) -> Result<Self, String> {
        if !Self::is_nib_archive(data) {
            return Err("not a NIBArchive (missing magic)".into());
        }
        let mut h = Reader::at(data, Self::MAGIC.len());
        let mut hdr = [0u32; 10];
        for slot in &mut hdr {
            *slot = h.u32().ok_or("truncated NIBArchive header")?;
        }
        let [_, _, obj_count, obj_off, key_count, key_off, val_count, val_off, cls_count, cls_off] =
            hdr.map(|v| v as usize);
        let sane = |n: usize| n <= data.len();
        if !sane(obj_count) || !sane(key_count) || !sane(val_count) || !sane(cls_count) {
            return Err("NIBArchive header counts exceed file size".into());
        }

        let mut keys = Vec::with_capacity(key_count);
        let mut r = Reader::at(data, key_off);
        for _ in 0..key_count {
            let len = r.varint().ok_or("truncated key table")?;
            let s = r.bytes(len).ok_or("truncated key bytes")?;
            keys.push(String::from_utf8_lossy(s).into_owned());
        }

        let mut classes = Vec::with_capacity(cls_count);
        let mut r = Reader::at(data, cls_off);
        for _ in 0..cls_count {
            let len = r.varint().ok_or("truncated class table")?;
            let extra = r.varint().ok_or("truncated class table")?;
            r.bytes(extra.checked_mul(4).ok_or("bad class extras")?)
                .ok_or("truncated class extras")?;
            let s = r.bytes(len).ok_or("truncated class name")?;
            let s = s.split(|&c| c == 0).next().unwrap_or(&[]);
            classes.push(String::from_utf8_lossy(s).into_owned());
        }

        let mut values = Vec::with_capacity(val_count);
        let mut r = Reader::at(data, val_off);
        for _ in 0..val_count {
            let k = r.varint().ok_or("truncated value table")?;
            let ty = r.u8().ok_or("truncated value type")?;
            let v = match ty {
                0 => NibValue::Int(r.u8().ok_or("truncated i8")? as i8 as i64),
                1 => NibValue::Int(i16::from_le_bytes(
                    r.bytes(2).ok_or("truncated i16")?.try_into().unwrap(),
                ) as i64),
                2 => NibValue::Int(i32::from_le_bytes(
                    r.bytes(4).ok_or("truncated i32")?.try_into().unwrap(),
                ) as i64),
                3 => NibValue::Int(i64::from_le_bytes(
                    r.bytes(8).ok_or("truncated i64")?.try_into().unwrap(),
                )),
                4 => NibValue::Bool(false),
                5 => NibValue::Bool(true),
                6 => NibValue::Float(f32::from_le_bytes(
                    r.bytes(4).ok_or("truncated f32")?.try_into().unwrap(),
                ) as f64),
                7 => NibValue::Float(f64::from_le_bytes(
                    r.bytes(8).ok_or("truncated f64")?.try_into().unwrap(),
                )),
                8 => {
                    let len = r.varint().ok_or("truncated data length")?;
                    NibValue::Data(r.bytes(len).ok_or("truncated data")?.to_vec())
                }
                9 => NibValue::Nil,
                10 => NibValue::Object(r.u32().ok_or("truncated object ref")? as usize),
                other => return Err(format!("unknown NIBArchive value type {other}")),
            };
            let key = keys.get(k).cloned().ok_or("value key index out of range")?;
            values.push((key, v));
        }

        let mut objects = Vec::with_capacity(obj_count);
        let mut r = Reader::at(data, obj_off);
        for _ in 0..obj_count {
            let c = r.varint().ok_or("truncated object table")?;
            let first = r.varint().ok_or("truncated object table")?;
            let n = r.varint().ok_or("truncated object table")?;
            let class_name = classes.get(c).cloned().ok_or("object class index out of range")?;
            let end = first.checked_add(n).ok_or("bad value range")?;
            let vals = values.get(first..end).ok_or("object value range out of bounds")?.to_vec();
            objects.push(NibObject {
                class_name,
                values: vals,
            });
        }
        Ok(Self { objects })
    }

    pub fn object(&self, idx: usize) -> Option<&NibObject> {
        self.objects.get(idx)
    }

    pub fn class_of(&self, idx: usize) -> &str {
        self.objects.get(idx).map(|o| o.class_name.as_str()).unwrap_or("")
    }

    /// First value stored under `key` on object `idx`.
    pub fn field(&self, idx: usize, key: &str) -> Option<&NibValue> {
        self.objects
            .get(idx)?
            .values
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v)
    }

    pub fn obj_field(&self, idx: usize, key: &str) -> Option<usize> {
        match self.field(idx, key)? {
            NibValue::Object(o) if *o < self.objects.len() => Some(*o),
            _ => None,
        }
    }

    /// Decode an archived `NSString` / `NSMutableString` / `NSLocalizableString` object.
    pub fn string_at(&self, idx: usize) -> Option<String> {
        let obj = self.objects.get(idx)?;
        for key in ["NS.bytes", "NSString", "NS.string", "NSDev", "NSKey"] {
            if let Some((_, v)) = obj.values.iter().find(|(k, _)| k == key) {
                match v {
                    NibValue::Data(d) => return Some(String::from_utf8_lossy(d).into_owned()),
                    NibValue::Object(o) => return self.string_at(*o),
                    _ => {}
                }
            }
        }
        obj.values.iter().find_map(|(_, v)| match v {
            NibValue::Data(d) => Some(String::from_utf8_lossy(d).into_owned()),
            _ => None,
        })
    }

    pub fn int_field(&self, idx: usize, key: &str) -> Option<i64> {
        match self.field(idx, key)? {
            NibValue::Int(i) => Some(*i),
            NibValue::Bool(b) => Some(i64::from(*b)),
            _ => None,
        }
    }

    pub fn bool_field(&self, idx: usize, key: &str) -> Option<bool> {
        match self.field(idx, key)? {
            NibValue::Bool(b) => Some(*b),
            NibValue::Int(i) => Some(*i != 0),
            _ => None,
        }
    }

    pub fn float_field(&self, idx: usize, key: &str) -> Option<f64> {
        match self.field(idx, key)? {
            NibValue::Float(f) => Some(*f),
            NibValue::Int(i) => Some(*i as f64),
            _ => None,
        }
    }

    pub fn string_field(&self, idx: usize, key: &str) -> Option<String> {
        match self.field(idx, key)? {
            NibValue::Object(o) => self.string_at(*o),
            NibValue::Data(d) => Some(String::from_utf8_lossy(d).into_owned()),
            _ => None,
        }
    }

    /// Raw bytes of an archived `NSData` / `NSMutableData` object.
    pub fn data_at(&self, idx: usize) -> Option<Vec<u8>> {
        let obj = self.objects.get(idx)?;
        for key in ["NS.bytes", "NS.data", "UINibEncoderEmptyKey"] {
            if let Some((_, v)) = obj.values.iter().find(|(k, _)| k == key) {
                match v {
                    NibValue::Data(d) => return Some(d.clone()),
                    NibValue::Object(o) => return self.data_at(*o),
                    _ => {}
                }
            }
        }
        obj.values.iter().find_map(|(_, v)| match v {
            NibValue::Data(d) => Some(d.clone()),
            _ => None,
        })
    }

    /// `(key_obj_idx, val_obj_idx)` pairs of an archived `NSDictionary` / `NSMutableDictionary`.
    pub fn dict_pairs(&self, idx: usize) -> Vec<(usize, usize)> {
        let Some(obj) = self.objects.get(idx) else {
            return Vec::new();
        };
        // Keyed format: `NS.key.0` / `NS.object.0`, or alternating `UINibEncoderEmptyKey` refs.
        let mut explicit_keys: Vec<(usize, usize)> = Vec::new();
        let mut explicit_vals: Vec<(usize, usize)> = Vec::new();
        let mut empty_refs: Vec<usize> = Vec::new();
        for (k, v) in &obj.values {
            let NibValue::Object(o) = v else { continue };
            if *o >= self.objects.len() {
                continue;
            }
            if let Some(n) = k.strip_prefix("NS.key.").and_then(|s| s.parse::<usize>().ok()) {
                explicit_keys.push((n, *o));
            } else if let Some(n) = k.strip_prefix("NS.object.").and_then(|s| s.parse::<usize>().ok()) {
                explicit_vals.push((n, *o));
            } else if k == "UINibEncoderEmptyKey" {
                empty_refs.push(*o);
            }
        }
        if !explicit_keys.is_empty() && explicit_keys.len() == explicit_vals.len() {
            explicit_keys.sort_by_key(|&(n, _)| n);
            explicit_vals.sort_by_key(|&(n, _)| n);
            return explicit_keys
                .into_iter()
                .zip(explicit_vals)
                .map(|((_, k), (_, v))| (k, v))
                .collect();
        }
        empty_refs
            .chunks_exact(2)
            .map(| pair| (pair[0], pair[1]))
            .collect()
    }

    /// Elements of an archived `NSArray` / `NSMutableArray` / `NSSet` (inlined `UINibEncoderEmptyKey` refs).
    pub fn array_elements(&self, idx: usize) -> Vec<usize> {
        let Some(obj) = self.objects.get(idx) else {
            return Vec::new();
        };
        obj.values
            .iter()
            .filter(|(k, _)| k == "UINibEncoderEmptyKey" || k.starts_with("NS.object."))
            .filter_map(|(_, v)| match v {
                NibValue::Object(o) if *o < self.objects.len() => Some(*o),
                _ => None,
            })
            .collect()
    }

    /// The `NSIBObjectData` root (either object 0 itself or referenced via `IB.objectdata`).
    pub fn object_data(&self) -> Option<usize> {
        if self.class_of(0) == "NSIBObjectData" {
            return Some(0);
        }
        self.obj_field(0, "IB.objectdata")
            .filter(|&o| self.class_of(o) == "NSIBObjectData")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NibViewKind {
    Container,
    Panel,
    Label,
    Button,
    TextField,
    TextView,
    ImageView,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NibViewSpec {
    pub kind: NibViewKind,
    pub class_name: String,
    pub identifier: String,
    pub title: String,
    pub tag: isize,
    pub image_name: String,
    pub bordered: bool,
    pub is_default: bool,
    pub is_vertical: bool,
    pub stack_spacing: f64,
    pub detaches_hidden: bool,
    pub segments: Vec<String>,
    pub columns: Vec<(String, f64)>,
    pub column_ids: Vec<String>,
    pub popup_menu: Option<usize>,
    pub hidden: bool,
    pub autoresizing_mask: u32,
    pub autoresizes_subviews: bool,
    pub translates_autoresizing_mask: bool,
    pub font_size: f64,
    pub font_name: String,
    /// `NSTextAlignment`: 0=Left, 1=Right, 2=Center, 3=Justified, 4=Natural
    pub alignment: u8,
    pub text_color: Option<[f64; 4]>,
    pub bg_color: Option<[f64; 4]>,
    pub placeholder: String,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub children: Vec<usize>,
    /// Embedded view-based `NSTableView` / `NSOutlineView` reusable cell nibs (`identifier -> NIBArchive bytes`).
    pub reusable_view_nibs: Vec<(String, Vec<u8>)>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NibConstraintSpec {
    pub holder: usize,
    pub first_item: usize,
    pub first_attr: isize,
    pub relation: isize,
    pub second_item: Option<usize>,
    pub second_attr: isize,
    pub multiplier: f64,
    pub constant: f64,
    pub priority: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NibWindowSpec {
    pub class_name: String,
    pub title: String,
    pub style_mask: usize,
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
    pub visible_at_launch: bool,
    pub content_view: Option<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NibMenuSpec {
    pub title: String,
    pub is_main_menu: bool,
    pub item_indices: Vec<usize>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NibMenuItemSpec {
    pub title: String,
    pub key_equiv: String,
    pub is_separator: bool,
    pub submenu_idx: Option<usize>,
}

/// How a nib object should be materialized when the main nib is loaded.
#[derive(Debug, Clone, PartialEq)]
pub enum NibRole {
    /// `File's Owner` (`NSRoot`), bound to the `NSApplication` instance by `NSApplicationMain`.
    Owner,
    /// The `Application` placeholder (`NSCustomObject` whose class is `NSApplication`) → `NSApp`.
    Application,
    /// `First Responder` placeholder (resolved dynamically; never instantiated).
    FirstResponder,
    /// A plain `NSCustomObject` to be created with `[[cls alloc] init]`.
    Custom(String),
    /// An archived `NSWindowTemplate` to be created via `initWithContentRect:styleMask:backing:defer:`.
    Window(NibWindowSpec),
    /// An archived `NSMenu` (including `_NSMainMenu` and submenus).
    Menu(NibMenuSpec),
    /// An archived `NSMenuItem`.
    MenuItem(NibMenuItemSpec),
    /// An archived `NSView` / `NSTextField` / `NSButton` / `NSTextView` / `NSImageView` / `NSTableCellView`.
    View(NibViewSpec),
    /// An archived Cocoa Bindings controller (`NSObjectController`, `NSArrayController`, `NSTreeController`, `NSUserDefaultsController`).
    Controller(NibControllerSpec),
}

#[derive(Debug, Clone, PartialEq)]
pub struct NibControllerSpec {
    pub class_name: String,
    pub shared_defaults: bool,
    pub editable: bool,
    pub avoids_empty_selection: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NibBindingSpec {
    pub source: usize,
    pub destination: usize,
    pub binding: String,
    pub key_path: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NibAction {
    pub source: usize,
    pub target: Option<usize>,
    pub selector: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct NibOutlet {
    pub source: usize,
    pub destination: usize,
    pub label: String,
}

/// Everything `NSApplicationMain` needs from the main nib to bootstrap the app object graph.
#[derive(Debug, Clone, Default)]
pub struct NibMainPlan {
    pub owner: Option<usize>,
    pub owner_class: Option<String>,
    /// Objects with an identity in the nib (custom objects, windows, menus, menu items).
    pub roles: Vec<(usize, NibRole)>,
    /// `NSNibOutletConnector`s, in archive order.
    pub outlets: Vec<NibOutlet>,
    /// `NSNibControlConnector`s (menu item / control actions), in archive order.
    pub actions: Vec<NibAction>,
    /// Decoded `NSLayoutConstraint` entries attached to views in the nib.
    pub constraints: Vec<NibConstraintSpec>,
    /// Decoded `NSNibBindingConnector` Cocoa Bindings entries, in archive order.
    pub bindings: Vec<NibBindingSpec>,
    /// Top-level nib object indices (objects whose `NSObjectsValues` parent is `NSRoot`).
    pub top_level_objects: Vec<usize>,
    /// Index of the `_NSMainMenu` `NSMenu`, if present.
    pub main_menu: Option<usize>,
    /// Number of connections that were skipped (bindings, etc.).
    pub skipped_connections: usize,
}

fn parse_ns_color_bytes(raw: &[u8], is_white: bool) -> Option<[f64; 4]> {
    let s = core::str::from_utf8(raw).ok()?.trim_end_matches('\0').trim();
    let nums: Vec<f64> = s
        .split_whitespace()
        .filter_map(|t| t.parse::<f64>().ok())
        .collect();
    if is_white {
        match nums.as_slice() {
            [w] => Some([*w, *w, *w, 1.0]),
            [w, a, ..] => Some([*w, *w, *w, *a]),
            _ => None,
        }
    } else {
        match nums.as_slice() {
            [r, g, b] => Some([*r, *g, *b, 1.0]),
            [r, g, b, a, ..] => Some([*r, *g, *b, *a]),
            _ => None,
        }
    }
}

fn decode_nib_color(nib: &NibArchive, obj_idx: usize) -> Option<[f64; 4]> {
    if let Some(NibValue::Data(d)) = nib.field(obj_idx, "NSRGB") {
        if let Some(c) = parse_ns_color_bytes(d, false) {
            return Some(c);
        }
    }
    if let Some(NibValue::Data(d)) = nib.field(obj_idx, "NSWhite") {
        if let Some(c) = parse_ns_color_bytes(d, true) {
            return Some(c);
        }
    }
    if let Some(NibValue::Data(d)) = nib.field(obj_idx, "NSComponents") {
        if let Some(c) = parse_ns_color_bytes(d, false) {
            return Some(c);
        }
    }
    None
}

fn parse_ns_rect(s: &str) -> (f64, f64, f64, f64) {
    let nums: Vec<f64> = s
        .split(|c: char| !c.is_ascii_digit() && c != '.' && c != '-')
        .filter(|tok| !tok.is_empty())
        .filter_map(|tok| tok.parse::<f64>().ok())
        .collect();
    if nums.len() >= 4 {
        (nums[0], nums[1], nums[2], nums[3])
    } else if nums.len() >= 2 {
        (0.0, 0.0, nums[0], nums[1])
    } else {
        (0.0, 0.0, 640.0, 480.0)
    }
}

impl NibMainPlan {
    pub fn role_of(&self, idx: usize) -> Option<&NibRole> {
        self.roles.iter().find(|(i, _)| *i == idx).map(|(_, r)| r)
    }

    /// Class name of the object wired to the owner's `delegate` outlet, if any.
    pub fn delegate_role(&self) -> Option<&NibRole> {
        let owner = self.owner?;
        let out = self
            .outlets
            .iter()
            .find(|o| o.source == owner && o.label == "delegate")?;
        self.role_of(out.destination)
    }
}

impl NibArchive {
    /// Build the bootstrap plan: custom objects + outlet connections between them.
    pub fn main_plan(&self) -> NibMainPlan {
        let mut plan = NibMainPlan::default();
        let Some(od) = self.object_data() else {
            return plan;
        };
        plan.owner = self.obj_field(od, "NSRoot");
        if let Some(o) = plan.owner {
            plan.owner_class = self.string_field(o, "NSClassName");
            plan.roles.push((o, NibRole::Owner));
        }

        let visible_windows: Vec<usize> = self
            .obj_field(od, "NSVisibleWindows")
            .map(|vw| self.array_elements(vw))
            .unwrap_or_default();

        fn classify_rec(
            nib: &NibArchive,
            plan: &mut NibMainPlan,
            visible_windows: &[usize],
            idx: usize,
            depth: usize,
        ) {
            if depth > 16 || plan.role_of(idx).is_some() {
                return;
            }
            match nib.class_of(idx) {
                "NSCustomObject" => {
                    let cls = nib.string_field(idx, "NSClassName").unwrap_or_default();
                    let role = match cls.as_str() {
                        "NSApplication" => NibRole::Application,
                        "FirstResponder" | "" => NibRole::FirstResponder,
                        _ => NibRole::Custom(cls),
                    };
                    plan.roles.push((idx, role));
                }
                "NSWindowTemplate" => {
                    let class_name = nib
                        .string_field(idx, "NSWindowClass")
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "NSWindow".to_string());
                    let title = nib.string_field(idx, "NSWindowTitle").unwrap_or_default();
                    let style_mask = nib.int_field(idx, "NSWindowStyleMask").unwrap_or(15) as usize;
                    let rect_str = nib.string_field(idx, "NSWindowRect").unwrap_or_default();
                    let (x, y, width, height) = parse_ns_rect(&rect_str);
                    let content_view = nib.obj_field(idx, "NSWindowView");
                    plan.roles.push((
                        idx,
                        NibRole::Window(NibWindowSpec {
                            class_name,
                            title,
                            style_mask,
                            x,
                            y,
                            width: width.max(100.0),
                            height: height.max(60.0),
                            visible_at_launch: visible_windows.contains(&idx),
                            content_view,
                        }),
                    ));
                    if let Some(cv) = content_view {
                        classify_rec(nib, plan, visible_windows, cv, depth + 1);
                    }
                }
                "NSView"
                | "NSCustomView"
                | "NSTableCellView"
                | "NSTableRowView"
                | "NSScrollView"
                | "NSClipView"
                | "NSBox"
                | "NSStackView"
                | "NSVisualEffectView"
                | "NSSplitView"
                | "NSTabView"
                | "NSTableView"
                | "NSOutlineView"
                | "NSCollectionView"
                | "NSButton"
                | "NSPopUpButton"
                | "NSSegmentedControl"
                | "NSSlider"
                | "NSProgressIndicator"
                | "NSColorWell"
                | "NSTextField"
                | "NSSearchField"
                | "NSComboBox"
                | "NSTextView"
                | "NSImageView"
                | "NSClassSwapper" => {
                    let raw_cls = nib.class_of(idx);
                    let class_name = if raw_cls == "NSCustomView" || raw_cls == "NSClassSwapper" {
                        nib.string_field(idx, "NSClassName")
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "NSView".to_string())
                    } else {
                        raw_cls.to_string()
                    };
                    let frame_str = nib
                        .string_field(idx, "NSFrame")
                        .or_else(|| nib.string_field(idx, "NSFrameSize"))
                        .unwrap_or_default();
                    let (x, y, width, height) = if frame_str.is_empty() {
                        (0.0, 0.0, 0.0, 0.0)
                    } else {
                        parse_ns_rect(&frame_str)
                    };
                    let identifier = nib.string_field(idx, "NSIdentifier").unwrap_or_default();
                    let mut title = String::new();
                    let mut image_name = String::new();
                    let mut editable = false;
                    let mut bordered = true;
                    let mut is_default = false;
                    let mut font_size = 0.0f64;
                    let mut font_name = String::new();
                    let mut alignment = 4u8; // NSTextAlignmentNatural
                    let mut text_color: Option<[f64; 4]> = None;
                    let mut bg_color: Option<[f64; 4]> = None;
                    let mut placeholder = String::new();
                    let mut tag = nib.int_field(idx, "NSTag").unwrap_or(0) as isize;
                    let mut is_vertical = nib.bool_field(idx, "NSIsVertical").unwrap_or(false);
                    let mut stack_spacing = 0.0f64;
                    let mut detaches_hidden = true;
                    if class_name == "NSStackView" {
                        is_vertical = nib
                            .int_field(idx, "NSStackViewOrientation")
                            .map(|v| v != 0)
                            .unwrap_or(false);
                        stack_spacing = nib
                            .float_field(idx, "NSStackViewSpacing")
                            .or_else(|| nib.int_field(idx, "NSStackViewSpacing").map(|v| v as f64))
                            .unwrap_or(0.0);
                        detaches_hidden = nib
                            .bool_field(idx, "NSStackViewDetachesHiddenViews")
                            .unwrap_or(true);
                    }
                    let mut segments: Vec<String> = Vec::new();
                    let mut columns: Vec<(String, f64)> = Vec::new();
                    let mut column_ids: Vec<String> = Vec::new();
                    let mut popup_menu: Option<usize> = None;
                    if let Some(cols_arr) = nib.obj_field(idx, "NSTableColumns") {
                        for col_idx in nib.array_elements(cols_arr) {
                            let col_w = nib
                                .float_field(col_idx, "NSWidth")
                                .or_else(|| nib.int_field(col_idx, "NSWidth").map(|v| v as f64))
                                .unwrap_or(80.0);
                            let col_id = nib.string_field(col_idx, "NSIdentifier").unwrap_or_default();
                            let col_title = nib
                                .obj_field(col_idx, "NSHeaderCell")
                                .and_then(|hc| {
                                    nib.string_field(hc, "NSContents")
                                        .or_else(|| nib.string_field(hc, "NSTitle"))
                                })
                                .or_else(|| if !col_id.is_empty() { Some(col_id.clone()) } else { None })
                                .unwrap_or_default();
                            column_ids.push(if !col_id.is_empty() { col_id } else { col_title.clone() });
                            columns.push((col_title, col_w));
                        }
                    }
                    let vflags_opt = nib.int_field(idx, "NSvFlags").map(|v| v as u64);
                    let vflags = vflags_opt.unwrap_or(0x100);
                    let hidden = (vflags & 0x8000_0000) != 0;
                    let autoresizing_mask = (vflags & 0x3f) as u32;
                    let autoresizes_subviews = (vflags & 0x100) != 0;
                    let translates_autoresizing_mask =
                        !nib.bool_field(idx, "NSDoNotTranslateAutoresizingMask").unwrap_or(false);
                    if let Some(cons_arr) = nib.obj_field(idx, "NSViewConstraints") {
                        for c_idx in nib.array_elements(cons_arr) {
                            if nib.class_of(c_idx) != "NSLayoutConstraint" {
                                continue;
                            }
                            let Some(first_item) = nib.obj_field(c_idx, "NSFirstItem") else {
                                continue;
                            };
                            let first_attr = nib
                                .int_field(c_idx, "NSFirstAttributeV2")
                                .or_else(|| nib.int_field(c_idx, "NSFirstAttribute"))
                                .unwrap_or(0) as isize;
                            let relation = nib.int_field(c_idx, "NSRelation").unwrap_or(0) as isize;
                            let second_item = nib.obj_field(c_idx, "NSSecondItem");
                            let second_attr = nib
                                .int_field(c_idx, "NSSecondAttributeV2")
                                .or_else(|| nib.int_field(c_idx, "NSSecondAttribute"))
                                .unwrap_or(0) as isize;
                            let multiplier = nib
                                .float_field(c_idx, "NSMultiplier")
                                .filter(|v| v.is_finite() && *v != 0.0)
                                .unwrap_or(1.0);
                            let sym_const = nib.string_field(c_idx, "NSSymbolicConstant");
                            let constant = nib
                                .float_field(c_idx, "NSConstantV2")
                                .or_else(|| nib.float_field(c_idx, "NSConstant"))
                                .unwrap_or_else(|| {
                                    if sym_const.as_deref() == Some("NSSpace") {
                                        8.0
                                    } else {
                                        0.0
                                    }
                                });
                            let priority = nib
                                .float_field(c_idx, "NSPriority")
                                .filter(|v| v.is_finite() && *v > 0.0)
                                .unwrap_or(1000.0);
                            plan.constraints.push(NibConstraintSpec {
                                holder: idx,
                                first_item,
                                first_attr,
                                relation,
                                second_item,
                                second_attr,
                                multiplier,
                                constant,
                                priority,
                            });
                        }
                    }
                    if let Some(cell_idx) = nib.obj_field(idx, "NSCell") {
                        title = nib
                            .string_field(cell_idx, "NSContents")
                            .or_else(|| nib.string_field(cell_idx, "NSTitle"))
                            .unwrap_or_default();
                        if tag == 0 {
                            if let Some(ct) = nib.int_field(cell_idx, "NSTag") {
                                tag = ct as isize;
                            }
                        }
                        if let Some(img_idx) = nib
                            .obj_field(cell_idx, "NSNormalImage")
                            .or_else(|| nib.obj_field(cell_idx, "NSContents"))
                        {
                            image_name = nib
                                .string_field(img_idx, "NSResourceName")
                                .or_else(|| nib.string_field(img_idx, "NSName"))
                                .unwrap_or_default();
                        }
                        // NSCellFlags bit 0x20000000 = editable, bit 0x40000000 = bordered
                        let flags = nib.int_field(cell_idx, "NSCellFlags").unwrap_or(0) as u64;
                        editable = (flags & 0x2000_0000) != 0;
                        if raw_cls == "NSTextField" {
                            bordered = (flags & 0x4000_0000) != 0;
                        }
                        if let Some(a) = nib.int_field(cell_idx, "NSAlignment") {
                            alignment = (a & 0x7) as u8;
                        } else if let Some(flags2) = nib.int_field(cell_idx, "NSCellFlags2") {
                            // AppKit NSCellFlags2 bits 26..=28 hold NSTextAlignment
                            alignment = (((flags2 as u64) >> 26) & 0x7) as u8;
                        }
                        if let Some(font_idx) = nib
                            .obj_field(cell_idx, "NSSupport")
                            .or_else(|| nib.obj_field(cell_idx, "NSFont"))
                        {
                            if let Some(sz) = nib
                                .float_field(font_idx, "NSSize")
                                .or_else(|| nib.int_field(font_idx, "NSSize").map(|v| v as f64))
                            {
                                if sz.is_finite() && sz > 4.0 && sz < 200.0 {
                                    font_size = sz;
                                }
                            }
                            if let Some(name) = nib.string_field(font_idx, "NSName") {
                                font_name = name;
                            }
                        }
                        if let Some(tc_idx) = nib.obj_field(cell_idx, "NSTextColor") {
                            text_color = decode_nib_color(nib, tc_idx);
                        }
                        if let Some(bc_idx) = nib.obj_field(cell_idx, "NSBackgroundColor") {
                            bg_color = decode_nib_color(nib, bc_idx);
                        }
                        if let Some(ph) = nib.string_field(cell_idx, "NSPlaceholderString") {
                            placeholder = ph;
                        }
                        if raw_cls == "NSButton" || class_name.contains("Button") {
                            if let Some(bflags) = nib.int_field(cell_idx, "NSButtonFlags") {
                                // NSButtonCell: bit 0x00800000 = bordered, bit 0x00000008 = transparent
                                let bf = bflags as u64;
                                bordered = (bf & 0x0080_0000) != 0 && (bf & 0x0000_0008) == 0;
                            } else {
                                bordered = (flags & 0x4000_0000) != 0;
                            }
                            if let Some(ke) = nib.string_field(cell_idx, "NSKeyEquivalent") {
                                is_default = ke == "\r";
                            }
                        }
                        if raw_cls == "NSPopUpButton" || class_name.contains("PopUpButton") {
                            if let Some(m_idx) = nib.obj_field(cell_idx, "NSMenu") {
                                popup_menu = Some(m_idx);
                                classify_rec(nib, plan, visible_windows, m_idx, depth + 1);
                            }
                        }
                        if raw_cls == "NSSegmentedControl" || class_name.contains("Segmented") {
                            if let Some(seg_arr) = nib.obj_field(cell_idx, "NSSegmentImages") {
                                for seg_idx in nib.array_elements(seg_arr) {
                                    let lbl = nib
                                        .string_field(seg_idx, "NSSegmentItemLabel")
                                        .unwrap_or_default();
                                    segments.push(lbl);
                                }
                            }
                        }
                    }
                    if title.is_empty() {
                        title = nib
                            .string_field(idx, "NSTitle")
                            .or_else(|| nib.string_field(idx, "NSStringValue"))
                            .unwrap_or_default();
                    }
                    let kind = match raw_cls {
                        "NSButton" | "NSPopUpButton" | "NSSegmentedControl" => NibViewKind::Button,
                        "NSTextField" => {
                            if editable || title.is_empty() {
                                NibViewKind::TextField
                            } else {
                                NibViewKind::Label
                            }
                        }
                        "NSSearchField" | "NSComboBox" => NibViewKind::TextField,
                        "NSTextView" => NibViewKind::TextView,
                        "NSImageView" => NibViewKind::ImageView,
                        "NSScrollView" | "NSTableView" | "NSOutlineView" | "NSBox"
                        | "NSSlider" | "NSProgressIndicator" | "NSColorWell" => NibViewKind::Panel,
                        "NSClassSwapper" | "NSCustomView" => {
                            if class_name.contains("TextField") {
                                NibViewKind::TextField
                            } else if class_name.contains("TextView") {
                                NibViewKind::TextView
                            } else if class_name.contains("Button") {
                                NibViewKind::Button
                            } else if class_name.contains("ScrollView")
                                || class_name.contains("OutlineView")
                                || class_name.contains("TableView")
                                || class_name.contains("ListView")
                                || class_name.contains("HeaderView")
                                || class_name.contains("TabBarView")
                                || class_name.contains("DeckView")
                                || class_name.contains("NotesView")
                                || class_name.contains("Inspector")
                                || class_name.contains("LineView")
                                || class_name.contains("CartView")
                            {
                                NibViewKind::Panel
                            } else {
                                NibViewKind::Container
                            }
                        }
                        _ => NibViewKind::Container,
                    };
                    let mut children = nib
                        .obj_field(idx, "NSSubviews")
                        .map(|a| nib.array_elements(a))
                        .unwrap_or_default();
                    for extra_key in ["NSContentView", "NSDocView"] {
                        if let Some(ev) = nib.obj_field(idx, extra_key) {
                            if !children.contains(&ev) {
                                children.push(ev);
                            }
                        }
                    }
                    if raw_cls == "NSTabView" || class_name.contains("TabView") {
                        if let Some(items_arr) = nib.obj_field(idx, "NSTabViewItems") {
                            let tab_items = nib.array_elements(items_arr);
                            let selected = nib.obj_field(idx, "NSSelectedTabViewItem");
                            for (ti, &item_idx) in tab_items.iter().enumerate() {
                                if let Some(lbl) = nib.string_field(item_idx, "NSLabel") {
                                    if !lbl.is_empty() {
                                        segments.push(lbl);
                                    }
                                }
                                let is_sel = selected.map_or(ti == 0, |s| s == item_idx);
                                if is_sel {
                                    if let Some(tv) = nib.obj_field(item_idx, "NSView") {
                                        if !children.contains(&tv) {
                                            children.push(tv);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    let mut reusable_view_nibs: Vec<(String, Vec<u8>)> = Vec::new();
                    if let Some(dict_idx) = nib.obj_field(idx, "NSTableViewArchivedReusableViewsKey") {
                        for (k_idx, v_idx) in nib.dict_pairs(dict_idx) {
                            let Some(ident) = nib.string_at(k_idx).filter(|s| !s.is_empty()) else {
                                continue;
                            };
                            let nib_bytes = if nib.class_of(v_idx) == "NSNib" {
                                match nib.field(v_idx, "NSNibFileData") {
                                    Some(NibValue::Data(d)) => Some(d.clone()),
                                    Some(NibValue::Object(d_idx)) => nib.data_at(*d_idx),
                                    _ => None,
                                }
                            } else {
                                nib.data_at(v_idx)
                            };
                            if let Some(bytes) = nib_bytes.filter(|b| !b.is_empty()) {
                                reusable_view_nibs.push((ident, bytes));
                            }
                        }
                    }
                    plan.roles.push((
                        idx,
                        NibRole::View(NibViewSpec {
                            kind,
                            class_name,
                            identifier,
                            title,
                            tag,
                            image_name,
                            bordered,
                            is_default,
                            is_vertical,
                            stack_spacing,
                            detaches_hidden,
                            segments,
                            columns,
                            column_ids,
                            popup_menu,
                            hidden,
                            autoresizing_mask,
                            autoresizes_subviews,
                            translates_autoresizing_mask,
                            font_size,
                            font_name,
                            alignment,
                            text_color,
                            bg_color,
                            placeholder,
                            x,
                            y,
                            width,
                            height,
                            children: children.clone(),
                            reusable_view_nibs,
                        }),
                    ));
                    for ch in children {
                        classify_rec(nib, plan, visible_windows, ch, depth + 1);
                    }
                }
                "NSMenu" => {
                    let title = nib.string_field(idx, "NSTitle").unwrap_or_default();
                    let is_main_menu = nib
                        .string_field(idx, "NSName")
                        .is_some_and(|n| n == "_NSMainMenu");
                    let item_indices = nib
                        .obj_field(idx, "NSMenuItems")
                        .map(|a| nib.array_elements(a))
                        .unwrap_or_default();
                    if is_main_menu && plan.main_menu.is_none() {
                        plan.main_menu = Some(idx);
                    }
                    plan.roles.push((
                        idx,
                        NibRole::Menu(NibMenuSpec {
                            title,
                            is_main_menu,
                            item_indices: item_indices.clone(),
                        }),
                    ));
                    for item_idx in item_indices {
                        classify_rec(nib, plan, visible_windows, item_idx, depth + 1);
                    }
                }
                "NSMenuItem" => {
                    let title = nib.string_field(idx, "NSTitle").unwrap_or_default();
                    let key_equiv = nib.string_field(idx, "NSKeyEquiv").unwrap_or_default();
                    let is_separator = nib.int_field(idx, "NSIsSeparator").unwrap_or(0) != 0;
                    let submenu_idx = nib.obj_field(idx, "NSSubmenu");
                    plan.roles.push((
                        idx,
                        NibRole::MenuItem(NibMenuItemSpec {
                            title,
                            key_equiv,
                            is_separator,
                            submenu_idx,
                        }),
                    ));
                    if let Some(sub) = submenu_idx {
                        classify_rec(nib, plan, visible_windows, sub, depth + 1);
                    }
                }
                "NSObjectController"
                | "NSArrayController"
                | "NSTreeController"
                | "NSUserDefaultsController" => {
                    let raw_cls = nib.class_of(idx);
                    let class_name = nib
                        .string_field(idx, "NSClassName")
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| raw_cls.to_string());
                    let shared_defaults = nib.bool_field(idx, "NSSharedInstance").unwrap_or(
                        raw_cls == "NSUserDefaultsController",
                    );
                    let editable = nib.bool_field(idx, "NSEditable").unwrap_or(true);
                    let avoids_empty_selection =
                        nib.bool_field(idx, "NSAvoidsEmptySelection").unwrap_or(true);
                    plan.roles.push((
                        idx,
                        NibRole::Controller(NibControllerSpec {
                            class_name,
                            shared_defaults,
                            editable,
                            avoids_empty_selection,
                        }),
                    ));
                }
                _ => {}
            }
        }

        // Top-level objects come from the NSObjectsKeys/NSObjectsValues parallel arrays.
        let obj_keys = self
            .obj_field(od, "NSObjectsKeys")
            .map(|k| self.array_elements(k))
            .unwrap_or_default();
        let obj_vals = self
            .obj_field(od, "NSObjectsValues")
            .map(|v| self.array_elements(v))
            .unwrap_or_default();
        if !obj_keys.is_empty() && obj_keys.len() == obj_vals.len() {
            for (&k, &p) in obj_keys.iter().zip(obj_vals.iter()) {
                if Some(p) == plan.owner && Some(k) != plan.owner && !plan.top_level_objects.contains(&k) {
                    plan.top_level_objects.push(k);
                }
            }
        } else {
            for &k in &obj_keys {
                if Some(k) != plan.owner && !plan.top_level_objects.contains(&k) {
                    plan.top_level_objects.push(k);
                }
            }
        }
        for idx in obj_keys {
            classify_rec(self, &mut plan, &visible_windows, idx, 0);
        }
        // Also discover any top-level NSMenu (`_NSMainMenu`) or NSWindowTemplate in the archive.
        for idx in 0..self.objects.len() {
            if matches!(self.class_of(idx), "NSWindowTemplate" | "NSMenu") {
                classify_rec(self, &mut plan, &visible_windows, idx, 0);
            }
        }

        if let Some(conns) = self.obj_field(od, "NSConnections") {
            for c in self.array_elements(conns) {
                let class = self.class_of(c);
                if class == "NSNibOutletConnector" {
                    let (Some(src), Some(dst), Some(label)) = (
                        self.obj_field(c, "NSSource"),
                        self.obj_field(c, "NSDestination"),
                        self.string_field(c, "NSLabel"),
                    ) else {
                        plan.skipped_connections += 1;
                        continue;
                    };
                    classify_rec(self, &mut plan, &visible_windows, src, 0);
                    classify_rec(self, &mut plan, &visible_windows, dst, 0);
                    plan.outlets.push(NibOutlet {
                        source: src,
                        destination: dst,
                        label,
                    });
                } else if class == "NSNibControlConnector" {
                    let (Some(src), Some(sel)) = (
                        self.obj_field(c, "NSSource"),
                        self.string_field(c, "NSLabel"),
                    ) else {
                        plan.skipped_connections += 1;
                        continue;
                    };
                    let dst = self.obj_field(c, "NSDestination");
                    classify_rec(self, &mut plan, &visible_windows, src, 0);
                    if let Some(d) = dst {
                        classify_rec(self, &mut plan, &visible_windows, d, 0);
                    }
                    plan.actions.push(NibAction {
                        source: src,
                        target: dst,
                        selector: sel,
                    });
                } else if class == "NSNibBindingConnector" {
                    let (Some(src), Some(dst), Some(binding), Some(key_path)) = (
                        self.obj_field(c, "NSSource"),
                        self.obj_field(c, "NSDestination"),
                        self.string_field(c, "NSBinding"),
                        self.string_field(c, "NSKeyPath"),
                    ) else {
                        plan.skipped_connections += 1;
                        continue;
                    };
                    classify_rec(self, &mut plan, &visible_windows, src, 0);
                    classify_rec(self, &mut plan, &visible_windows, dst, 0);
                    plan.bindings.push(NibBindingSpec {
                        source: src,
                        destination: dst,
                        binding,
                        key_path,
                    });
                } else {
                    plan.skipped_connections += 1;
                }
            }
        }
        plan
    }
}

/// Resolve the on-disk archive for nib `name` inside an app bundle's `Contents/Resources`
/// (`<lang>.lproj`, `Base.lproj`, then the unlocalized root). Directory nibs (`Foo.nib/`) resolve
/// to their `keyedobjects*.nib` payload, preferring the newest `keyedobjects-<ver>.nib`.
pub fn locate_nib(resources: &Path, name: &str, lang: &str) -> Option<PathBuf> {
    let file = if name.ends_with(".nib") {
        name.to_string()
    } else {
        format!("{name}.nib")
    };
    let mut dirs = Vec::new();
    if !lang.is_empty() {
        dirs.push(resources.join(format!("{lang}.lproj")));
    }
    for d in ["Base.lproj", "en.lproj", "English.lproj"] {
        let p = resources.join(d);
        if !dirs.contains(&p) {
            dirs.push(p);
        }
    }
    dirs.push(resources.to_path_buf());
    for d in dirs {
        let p = d.join(&file);
        if p.is_file() {
            return Some(p);
        }
        if p.is_dir() {
            let mut best: Option<(u64, PathBuf)> = None;
            if let Ok(rd) = std::fs::read_dir(&p) {
                for e in rd.flatten() {
                    let fname = e.file_name().to_string_lossy().into_owned();
                    let ver = if fname == "keyedobjects.nib" {
                        0
                    } else if let Some(v) = fname
                        .strip_prefix("keyedobjects-")
                        .and_then(|s| s.strip_suffix(".nib"))
                    {
                        v.parse::<u64>().unwrap_or(1)
                    } else {
                        continue;
                    };
                    if best.as_ref().is_none_or(|(bv, _)| ver > *bv) {
                        best = Some((ver, e.path()));
                    }
                }
            }
            if let Some((_, path)) = best {
                return Some(path);
            }
        }
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn varint(mut v: usize, out: &mut Vec<u8>) {
        loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b | 0x80);
                return;
            }
            out.push(b);
        }
    }

    /// Minimal NIBArchive writer used by tests (objects reference values via `NibValue::Object`).
    pub(crate) fn build_archive(objects: &[(&str, Vec<(&str, NibValue)>)]) -> Vec<u8> {
        let mut keys: Vec<String> = Vec::new();
        let mut classes: Vec<String> = Vec::new();
        let mut obj_tbl = Vec::new();
        let mut val_tbl = Vec::new();
        let mut val_idx = 0usize;
        for (cls, vals) in objects {
            let ci = classes.iter().position(|c| c == cls).unwrap_or_else(|| {
                classes.push(cls.to_string());
                classes.len() - 1
            });
            varint(ci, &mut obj_tbl);
            varint(val_idx, &mut obj_tbl);
            varint(vals.len(), &mut obj_tbl);
            for (k, v) in vals {
                let ki = keys.iter().position(|x| x == k).unwrap_or_else(|| {
                    keys.push(k.to_string());
                    keys.len() - 1
                });
                varint(ki, &mut val_tbl);
                match v {
                    NibValue::Int(i) => {
                        val_tbl.push(3);
                        val_tbl.extend_from_slice(&i.to_le_bytes());
                    }
                    NibValue::Bool(b) => val_tbl.push(if *b { 5 } else { 4 }),
                    NibValue::Float(f) => {
                        val_tbl.push(7);
                        val_tbl.extend_from_slice(&f.to_le_bytes());
                    }
                    NibValue::Data(d) => {
                        val_tbl.push(8);
                        varint(d.len(), &mut val_tbl);
                        val_tbl.extend_from_slice(d);
                    }
                    NibValue::Nil => val_tbl.push(9),
                    NibValue::Object(o) => {
                        val_tbl.push(10);
                        val_tbl.extend_from_slice(&(*o as u32).to_le_bytes());
                    }
                }
                val_idx += 1;
            }
        }
        let mut key_tbl = Vec::new();
        for k in &keys {
            varint(k.len(), &mut key_tbl);
            key_tbl.extend_from_slice(k.as_bytes());
        }
        let mut cls_tbl = Vec::new();
        for c in &classes {
            varint(c.len() + 1, &mut cls_tbl);
            varint(0, &mut cls_tbl);
            cls_tbl.extend_from_slice(c.as_bytes());
            cls_tbl.push(0);
        }
        let hdr_len = 10 + 40;
        let obj_off = hdr_len;
        let key_off = obj_off + obj_tbl.len();
        let val_off = key_off + key_tbl.len();
        let cls_off = val_off + val_tbl.len();
        let mut out = b"NIBArchive".to_vec();
        for v in [
            1,
            10,
            objects.len(),
            obj_off,
            keys.len(),
            key_off,
            val_idx,
            val_off,
            classes.len(),
            cls_off,
        ] {
            out.extend_from_slice(&(v as u32).to_le_bytes());
        }
        out.extend(obj_tbl);
        out.extend(key_tbl);
        out.extend(val_tbl);
        out.extend(cls_tbl);
        out
    }

    fn s(v: &str) -> NibValue {
        NibValue::Data(v.as_bytes().to_vec())
    }

    /// File's Owner (QLabLike) --delegate--> Application placeholder, --helper--> custom object,
    /// --menuItem--> NSMenuItem (UI, never instantiated); plus one action connection.
    pub(crate) fn sample_main_nib() -> Vec<u8> {
        use NibValue::Object as O;
        build_archive(&[
            /* 0 */ ("NSObject", vec![("IB.objectdata", O(1)), ("IB.systemFontUpdateVersion", NibValue::Int(1))]),
            /* 1 */ ("NSIBObjectData", vec![("NSRoot", O(2)), ("NSConnections", O(3)), ("NSObjectsKeys", O(4))]),
            /* 2 */ ("NSCustomObject", vec![("NSClassName", O(5))]),
            /* 3 */ ("NSMutableArray", vec![("NSInlinedValue", NibValue::Bool(true)), ("UINibEncoderEmptyKey", O(6)), ("UINibEncoderEmptyKey", O(7)), ("UINibEncoderEmptyKey", O(8)), ("UINibEncoderEmptyKey", O(9))]),
            /* 4 */ ("NSArray", vec![("NSInlinedValue", NibValue::Bool(true)), ("UINibEncoderEmptyKey", O(2)), ("UINibEncoderEmptyKey", O(10)), ("UINibEncoderEmptyKey", O(11)), ("UINibEncoderEmptyKey", O(16))]),
            /* 5 */ ("NSString", vec![("NS.bytes", s("QLabLike"))]),
            /* 6 */ ("NSNibOutletConnector", vec![("NSSource", O(2)), ("NSDestination", O(10)), ("NSLabel", O(12))]),
            /* 7 */ ("NSNibOutletConnector", vec![("NSSource", O(2)), ("NSDestination", O(11)), ("NSLabel", O(13))]),
            /* 8 */ ("NSNibOutletConnector", vec![("NSSource", O(2)), ("NSDestination", O(17)), ("NSLabel", O(18))]),
            /* 9 */ ("NSNibControlConnector", vec![("NSSource", O(17)), ("NSDestination", O(16)), ("NSLabel", O(19))]),
            /* 10 */ ("NSCustomObject", vec![("NSClassName", O(14))]),
            /* 11 */ ("NSCustomObject", vec![("NSClassName", O(15))]),
            /* 12 */ ("NSString", vec![("NS.bytes", s("delegate"))]),
            /* 13 */ ("NSString", vec![("NS.bytes", s("helper"))]),
            /* 14 */ ("NSString", vec![("NS.bytes", s("NSApplication"))]),
            /* 15 */ ("NSString", vec![("NS.bytes", s("HelperController"))]),
            /* 16 */ ("NSCustomObject", vec![("NSClassName", O(20))]),
            /* 17 */ ("NSMenuItem", vec![("NSTitle", O(18))]),
            /* 18 */ ("NSString", vec![("NS.bytes", s("menuItem"))]),
            /* 19 */ ("NSString", vec![("NS.bytes", s("orderFrontStandardAboutPanel:"))]),
            /* 20 */ ("NSString", vec![("NS.bytes", s("FirstResponder"))]),
        ])
    }

    #[test]
    fn parses_header_tables_and_values() {
        let data = sample_main_nib();
        let nib = NibArchive::parse(&data).expect("parse");
        assert_eq!(nib.objects.len(), 21);
        assert_eq!(nib.object_data(), Some(1));
        assert_eq!(nib.class_of(2), "NSCustomObject");
        assert_eq!(nib.string_field(2, "NSClassName").as_deref(), Some("QLabLike"));
        assert_eq!(nib.field(0, "IB.systemFontUpdateVersion"), Some(&NibValue::Int(1)));
        assert_eq!(nib.array_elements(3), vec![6, 7, 8, 9]);
    }

    #[test]
    fn builds_main_plan_with_owner_delegate_and_custom_objects() {
        let nib = NibArchive::parse(&sample_main_nib()).unwrap();
        let plan = nib.main_plan();
        assert_eq!(plan.owner, Some(2));
        assert_eq!(plan.owner_class.as_deref(), Some("QLabLike"));
        assert_eq!(plan.role_of(10), Some(&NibRole::Application));
        assert_eq!(plan.role_of(11), Some(&NibRole::Custom("HelperController".into())));
        assert_eq!(plan.role_of(16), Some(&NibRole::FirstResponder));
        assert!(matches!(plan.role_of(17), Some(NibRole::MenuItem(_))));
        assert_eq!(plan.delegate_role(), Some(&NibRole::Application));
        assert_eq!(plan.outlets.len(), 3);
        assert_eq!(plan.actions.len(), 1);
        assert_eq!(plan.skipped_connections, 0);
    }

    #[test]
    fn rejects_truncated_or_foreign_data() {
        assert!(NibArchive::parse(b"bplist00....").is_err());
        let mut data = sample_main_nib();
        data.truncate(60);
        assert!(NibArchive::parse(&data).is_err());
    }

    #[test]
    fn locates_flat_and_directory_nibs() {
        let root = std::env::temp_dir().join(format!("macrun_nib_locate_{}", std::process::id()));
        let res = root.join("Resources");
        std::fs::create_dir_all(res.join("Base.lproj")).unwrap();
        std::fs::write(res.join("Base.lproj/Main.nib"), b"NIBArchive").unwrap();
        let dir_nib = res.join("MainMenu.nib");
        std::fs::create_dir_all(&dir_nib).unwrap();
        std::fs::write(dir_nib.join("keyedobjects.nib"), b"x").unwrap();
        std::fs::write(dir_nib.join("keyedobjects-101300.nib"), b"x").unwrap();

        assert_eq!(locate_nib(&res, "Main", "fr"), Some(res.join("Base.lproj/Main.nib")));
        assert_eq!(
            locate_nib(&res, "MainMenu", ""),
            Some(dir_nib.join("keyedobjects-101300.nib"))
        );
        assert_eq!(locate_nib(&res, "Missing", ""), None);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn decodes_vflags_autoresizing_and_nib_layout_constraints() {
        use NibValue::Object as O;
        let data = build_archive(&[
            /* 0 */ ("NSIBObjectData", vec![("NSRoot", O(1)), ("NSObjectsKeys", O(2))]),
            /* 1 */ ("NSCustomObject", vec![("NSClassName", O(3))]),
            /* 2 */ ("NSArray", vec![("UINibEncoderEmptyKey", O(4))]),
            /* 3 */ ("NSString", vec![("NS.bytes", s("Owner"))]),
            /* 4 */ ("NSCustomView", vec![
                ("NSClassName", O(5)),
                ("NSFrameSize", O(6)),
                ("NSvFlags", NibValue::Int(0x112)), // W|H + autoSub
                ("NSSubviews", O(7)),
                ("NSViewConstraints", O(8)),
            ]),
            /* 5 */ ("NSString", vec![("NS.bytes", s("QLabBackgroundView"))]),
            /* 6 */ ("NSString", vec![("NS.bytes", s("{880, 590}"))]),
            /* 7 */ ("NSArray", vec![("UINibEncoderEmptyKey", O(9))]),
            /* 8 */ ("NSArray", vec![("UINibEncoderEmptyKey", O(10))]),
            /* 9 */ ("NSCustomView", vec![
                ("NSClassName", O(11)),
                ("NSFrame", O(12)),
                ("NSvFlags", NibValue::Int(0x8000_010a_u32 as i64)), // hidden + W|MinY + autoSub
                ("NSDoNotTranslateAutoresizingMask", NibValue::Bool(true)),
            ]),
            /* 10 */ ("NSLayoutConstraint", vec![
                ("NSFirstItem", O(9)),
                ("NSFirstAttributeV2", NibValue::Int(3)), // Top
                ("NSSecondItem", O(4)),
                ("NSSecondAttributeV2", NibValue::Int(3)), // Top
                ("NSConstantV2", NibValue::Float(8.0)),
                ("NSPriority", NibValue::Float(1000.0)),
            ]),
            /* 11 */ ("NSString", vec![("NS.bytes", s("TabBarView"))]),
            /* 12 */ ("NSString", vec![("NS.bytes", s("{{0, 560}, {880, 30}}"))]),
        ]);
        let nib = NibArchive::parse(&data).unwrap();
        let plan = nib.main_plan();
        match plan.role_of(4) {
            Some(NibRole::View(v)) => {
                assert_eq!(v.autoresizing_mask, 0x12);
                assert!(v.autoresizes_subviews);
                assert!(v.translates_autoresizing_mask);
                assert!(!v.hidden);
            }
            other => panic!("unexpected role 4: {other:?}"),
        }
        match plan.role_of(9) {
            Some(NibRole::View(v)) => {
                assert_eq!(v.autoresizing_mask, 0x0a);
                assert!(v.autoresizes_subviews);
                assert!(!v.translates_autoresizing_mask);
                assert!(v.hidden);
            }
            other => panic!("unexpected role 9: {other:?}"),
        }
        assert_eq!(plan.constraints.len(), 1);
        let c = &plan.constraints[0];
        assert_eq!(c.holder, 4);
        assert_eq!(c.first_item, 9);
        assert_eq!(c.first_attr, 3);
        assert_eq!(c.second_item, Some(4));
        assert_eq!(c.second_attr, 3);
        assert!((c.constant - 8.0).abs() < 1e-6);
    }

    #[test]
    fn decodes_controllers_and_binding_connectors() {
        use NibValue::Object as O;
        let data = build_archive(&[
            /* 0 */ ("NSIBObjectData", vec![
                ("NSRoot", O(1)),
                ("NSObjectsKeys", O(2)),
                ("NSObjectsValues", O(3)),
                ("NSConnections", O(4)),
            ]),
            /* 1 */ ("NSCustomObject", vec![("NSClassName", O(5))]),
            /* 2 */ ("NSArray", vec![("UINibEncoderEmptyKey", O(6)), ("UINibEncoderEmptyKey", O(7))]),
            /* 3 */ ("NSArray", vec![("UINibEncoderEmptyKey", O(1)), ("UINibEncoderEmptyKey", O(1))]),
            /* 4 */ ("NSArray", vec![("UINibEncoderEmptyKey", O(8))]),
            /* 5 */ ("NSString", vec![("NS.bytes", s("FileOwner"))]),
            /* 6 */ ("NSObjectController", vec![
                ("NSEditable", NibValue::Bool(true)),
                ("NSAvoidsEmptySelection", NibValue::Bool(false)),
            ]),
            /* 7 */ ("NSTextField", vec![
                ("NSFrame", O(9)),
                ("NSIdentifier", O(10)),
            ]),
            /* 8 */ ("NSNibBindingConnector", vec![
                ("NSSource", O(7)),
                ("NSDestination", O(6)),
                ("NSBinding", O(11)),
                ("NSKeyPath", O(12)),
                ("NSNibBindingConnectorVersion", NibValue::Int(2)),
            ]),
            /* 9  */ ("NSString", vec![("NS.bytes", s("{{10, 20}, {120, 22}}"))]),
            /* 10 */ ("NSString", vec![("NS.bytes", s("cueNameField"))]),
            /* 11 */ ("NSString", vec![("NS.bytes", s("value"))]),
            /* 12 */ ("NSString", vec![("NS.bytes", s("selection.qName"))]),
        ]);
        let nib = NibArchive::parse(&data).unwrap();
        let plan = nib.main_plan();
        assert_eq!(plan.top_level_objects, vec![6, 7]);
        assert_eq!(
            plan.role_of(6),
            Some(&NibRole::Controller(NibControllerSpec {
                class_name: "NSObjectController".to_string(),
                shared_defaults: false,
                editable: true,
                avoids_empty_selection: false,
            }))
        );
        match plan.role_of(7) {
            Some(NibRole::View(v)) => assert_eq!(v.identifier, "cueNameField"),
            other => panic!("expected view role, got {other:?}"),
        }
        assert_eq!(plan.bindings.len(), 1);
        assert_eq!(
            plan.bindings[0],
            NibBindingSpec {
                source: 7,
                destination: 6,
                binding: "value".to_string(),
                key_path: "selection.qName".to_string(),
            }
        );
        assert_eq!(plan.skipped_connections, 0);
    }

    #[test]
    fn decodes_reusable_table_cell_nibs() {
        use NibValue::Object as O;
        let embedded_cell_nib = build_archive(&[
            /* 0 */ ("NSIBObjectData", vec![("NSRoot", O(1)), ("NSObjectsKeys", O(2))]),
            /* 1 */ ("NSCustomObject", vec![("NSClassName", O(3))]),
            /* 2 */ ("NSArray", vec![("UINibEncoderEmptyKey", O(4))]),
            /* 3 */ ("NSString", vec![("NS.bytes", s("NSObject"))]),
            /* 4 */ ("NSTableCellView", vec![("NSIdentifier", O(5)), ("NSFrameSize", O(6))]),
            /* 5 */ ("NSString", vec![("NS.bytes", s("NameCell"))]),
            /* 6 */ ("NSString", vec![("NS.bytes", s("{200, 24}"))]),
        ]);
        let outer = build_archive(&[
            /* 0 */ ("NSIBObjectData", vec![("NSRoot", O(1)), ("NSObjectsKeys", O(2))]),
            /* 1 */ ("NSCustomObject", vec![("NSClassName", O(3))]),
            /* 2 */ ("NSArray", vec![("UINibEncoderEmptyKey", O(4))]),
            /* 3 */ ("NSString", vec![("NS.bytes", s("Owner"))]),
            /* 4 */ ("NSOutlineView", vec![
                ("NSFrameSize", O(5)),
                ("NSTableViewArchivedReusableViewsKey", O(6)),
            ]),
            /* 5 */ ("NSString", vec![("NS.bytes", s("{600, 400}"))]),
            /* 6 */ ("NSMutableDictionary", vec![
                ("UINibEncoderEmptyKey", O(7)),
                ("UINibEncoderEmptyKey", O(8)),
            ]),
            /* 7 */ ("NSString", vec![("NS.bytes", s("NameCell"))]),
            /* 8 */ ("NSNib", vec![("NSNibFileData", O(9))]),
            /* 9 */ ("NSData", vec![("NS.bytes", NibValue::Data(embedded_cell_nib.clone()))]),
        ]);
        let nib = NibArchive::parse(&outer).unwrap();
        let plan = nib.main_plan();
        match plan.role_of(4) {
            Some(NibRole::View(v)) => {
                assert_eq!(v.reusable_view_nibs.len(), 1);
                assert_eq!(v.reusable_view_nibs[0].0, "NameCell");
                assert_eq!(v.reusable_view_nibs[0].1, embedded_cell_nib);
            }
            other => panic!("expected view role, got {other:?}"),
        }
    }
}
