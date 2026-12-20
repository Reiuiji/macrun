//! Pure-Rust minimal `NSXMLDocument` / `NSXMLElement` / `NSXMLNode` DOM and XPath engine.

use std::collections::HashMap;
use std::ffi::c_void;

use crate::objc::{OBJC_CLASS_NSOBJECT, objc_alloc};

pub(in crate::objc) const XML_KIND_DOCUMENT: usize = 1;
pub(in crate::objc) const XML_KIND_ELEMENT: usize = 2;
pub(in crate::objc) const XML_KIND_ATTRIBUTE: usize = 3;
pub(in crate::objc) const XML_KIND_TEXT: usize = 7;

#[derive(Clone, Debug)]
pub(in crate::objc) struct XmlNodeData {
    pub kind: usize,
    pub parent: usize,
    pub name: String,
    pub local_name: String,
    pub uri: Option<String>,
    pub text: String,
    pub children: Vec<usize>,
    pub attributes: Vec<usize>,
}

fn attach_children(parent_ptr: usize, children: Vec<usize>) {
    let mut guard = XML_NODES.lock();
    for &ch in &children {
        if let Some(cnode) = guard.get_mut(&ch) {
            cnode.parent = parent_ptr;
        }
    }
    if let Some(pnode) = guard.get_mut(&parent_ptr) {
        pnode.children = children;
    }
}

pub(in crate::objc) fn xml_node_sibling(ptr: usize, delta: isize) -> usize {
    let guard = XML_NODES.lock();
    let Some(parent_ptr) = guard.get(&ptr).map(|n| n.parent).filter(|&p| p != 0) else {
        return 0;
    };
    let Some(parent) = guard.get(&parent_ptr) else {
        return 0;
    };
    let Some(idx) = parent.children.iter().position(|&c| c == ptr) else {
        return 0;
    };
    let target = (idx as isize) + delta;
    if target < 0 {
        return 0;
    }
    parent.children.get(target as usize).copied().unwrap_or(0)
}

pub(in crate::objc) static XML_NODES: crate::StateMap<usize, XmlNodeData> = crate::StateMap::new();

fn alloc_xml_node(data: XmlNodeData) -> usize {
    let ptr = objc_alloc((&raw const OBJC_CLASS_NSOBJECT) as *mut c_void) as usize;
    if ptr != 0 {
        XML_NODES.lock().insert(ptr, data);
    }
    ptr
}

fn split_qname(qname: &str) -> (&str, &str) {
    if let Some((prefix, local)) = qname.split_once(':') {
        (prefix, local)
    } else {
        ("", qname)
    }
}

fn decode_xml_entities(input: &str) -> String {
    if !input.contains('&') {
        return input.to_string();
    }
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        if let Some(semi) = after.find(';') {
            let ent = &after[..semi];
            let decoded = match ent {
                "amp" => Some('&'),
                "lt" => Some('<'),
                "gt" => Some('>'),
                "quot" => Some('"'),
                "apos" => Some('\''),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
                }
                _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                _ => None,
            };
            if let Some(ch) = decoded {
                out.push(ch);
                rest = &after[semi + 1..];
                continue;
            }
        }
        out.push('&');
        rest = after;
    }
    out.push_str(rest);
    out
}

fn is_name_char(b: u8) -> bool {
    !matches!(b, b' ' | b'\t' | b'\r' | b'\n' | b'/' | b'>' | b'=' | b'<' | b'?' | b'!')
}

fn skip_ws(bytes: &[u8], mut i: usize) -> usize {
    while i < bytes.len() && matches!(bytes[i], b' ' | b'\t' | b'\r' | b'\n') {
        i += 1;
    }
    i
}

struct StackFrame {
    ptr: usize,
    name: String,
    namespaces: HashMap<String, String>,
    children: Vec<usize>,
}

fn skip_doctype(s: &str, mut i: usize) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut depth = 0usize;
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
        } else {
            match b {
                b'"' | b'\'' => quote = Some(b),
                b'[' => depth += 1,
                b']' => depth = depth.saturating_sub(1),
                b'>' if depth == 0 => return Some(i + 1),
                _ => {}
            }
        }
        i += 1;
    }
    None
}

/// Parse an XML string into `doc_ptr` as an `NSXMLDocument` tree stored in `XML_NODES`.
/// Returns `true` if a root element was parsed successfully.
pub(in crate::objc) fn parse_xml_into_document(doc_ptr: usize, xml: &str) -> bool {
    let s = xml.strip_prefix('\u{feff}').unwrap_or(xml);
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = 0usize;
    let mut stack: Vec<StackFrame> = Vec::new();
    let mut root_children: Vec<usize> = Vec::new();
    let mut saw_root = false;

    while i < len {
        let Some(rel_lt) = s[i..].find('<') else {
            let text_raw = &s[i..];
            if !stack.is_empty() && !text_raw.trim().is_empty() {
                let text_ptr = alloc_xml_node(XmlNodeData {
                    kind: XML_KIND_TEXT,
                    parent: 0,
                    name: String::new(),
                    local_name: String::new(),
                    uri: None,
                    text: decode_xml_entities(text_raw),
                    children: Vec::new(),
                    attributes: Vec::new(),
                });
                if text_ptr != 0 {
                    stack.last_mut().unwrap().children.push(text_ptr);
                }
            }
            break;
        };

        if rel_lt > 0 {
            let text_raw = &s[i..i + rel_lt];
            if !stack.is_empty() && !text_raw.is_empty() {
                let keep = !text_raw.trim().is_empty();
                if keep {
                    let text_ptr = alloc_xml_node(XmlNodeData {
                        kind: XML_KIND_TEXT,
                        parent: 0,
                        name: String::new(),
                        local_name: String::new(),
                        uri: None,
                        text: decode_xml_entities(text_raw),
                        children: Vec::new(),
                        attributes: Vec::new(),
                    });
                    if text_ptr != 0 {
                        stack.last_mut().unwrap().children.push(text_ptr);
                    }
                }
            }
            i += rel_lt;
        }

        // Now bytes[i] == b'<'
        if s[i..].starts_with("<!--") {
            let Some(end) = s[i + 4..].find("-->") else {
                return false;
            };
            i = i + 4 + end + 3;
            continue;
        }
        if s[i..].starts_with("<![CDATA[") {
            let Some(end) = s[i + 9..].find("]]>") else {
                return false;
            };
            let cdata = &s[i + 9..i + 9 + end];
            if !stack.is_empty() && !cdata.is_empty() {
                let text_ptr = alloc_xml_node(XmlNodeData {
                    kind: XML_KIND_TEXT,
                    parent: 0,
                    name: String::new(),
                    local_name: String::new(),
                    uri: None,
                    text: cdata.to_string(),
                    children: Vec::new(),
                    attributes: Vec::new(),
                });
                if text_ptr != 0 {
                    stack.last_mut().unwrap().children.push(text_ptr);
                }
            }
            i = i + 9 + end + 3;
            continue;
        }
        if s[i..].starts_with("<?") {
            let Some(end) = s[i + 2..].find("?>") else {
                return false;
            };
            i = i + 2 + end + 2;
            continue;
        }
        if s[i..].starts_with("<!") {
            let Some(end) = skip_doctype(s, i + 2) else {
                return false;
            };
            i = end;
            continue;
        }
        if s[i..].starts_with("</") {
            i = skip_ws(bytes, i + 2);
            let name_start = i;
            while i < len && is_name_char(bytes[i]) {
                i += 1;
            }
            if i == name_start {
                return false;
            }
            let close_name = &s[name_start..i];
            i = skip_ws(bytes, i);
            if i >= len || bytes[i] != b'>' {
                return false;
            }
            i += 1;

            if let Some(pos) = stack.iter().rposition(|f| f.name == close_name) {
                while stack.len() > pos {
                    let frame = stack.pop().unwrap();
                    attach_children(frame.ptr, frame.children);
                    if let Some(parent) = stack.last_mut() {
                        parent.children.push(frame.ptr);
                    } else {
                        root_children.push(frame.ptr);
                    }
                }
            }
            continue;
        }

        // Opening or self-closing tag.
        i += 1;
        let name_start = i;
        while i < len && is_name_char(bytes[i]) {
            i += 1;
        }
        if i == name_start {
            return false;
        }
        let tag_name = s[name_start..i].to_string();

        let mut raw_attrs: Vec<(String, String)> = Vec::new();
        let mut self_closing = false;
        loop {
            i = skip_ws(bytes, i);
            if i >= len {
                return false;
            }
            if bytes[i] == b'>' {
                i += 1;
                break;
            }
            if bytes[i] == b'/' && i + 1 < len && bytes[i + 1] == b'>' {
                self_closing = true;
                i += 2;
                break;
            }
            let aname_start = i;
            while i < len && is_name_char(bytes[i]) {
                i += 1;
            }
            if i == aname_start {
                return false;
            }
            let attr_name = s[aname_start..i].to_string();
            i = skip_ws(bytes, i);
            if i >= len || bytes[i] != b'=' {
                raw_attrs.push((attr_name, String::new()));
                continue;
            }
            i = skip_ws(bytes, i + 1);
            if i >= len {
                return false;
            }
            let val = if bytes[i] == b'"' || bytes[i] == b'\'' {
                let q = bytes[i];
                i += 1;
                let vstart = i;
                while i < len && bytes[i] != q {
                    i += 1;
                }
                if i >= len {
                    return false;
                }
                let v = decode_xml_entities(&s[vstart..i]);
                i += 1;
                v
            } else {
                let vstart = i;
                while i < len && is_name_char(bytes[i]) {
                    i += 1;
                }
                decode_xml_entities(&s[vstart..i])
            };
            raw_attrs.push((attr_name, val));
        }

        // Build inherited namespace scope and apply xmlns declarations first.
        let mut ns = stack
            .last()
            .map(|f| f.namespaces.clone())
            .unwrap_or_default();
        for (aname, aval) in &raw_attrs {
            if aname == "xmlns" {
                ns.insert(String::new(), aval.clone());
            } else if let Some(prefix) = aname.strip_prefix("xmlns:") {
                ns.insert(prefix.to_string(), aval.clone());
            }
        }

        let mut attr_ptrs = Vec::new();
        for (aname, aval) in raw_attrs {
            if aname == "xmlns" || aname.starts_with("xmlns:") {
                continue;
            }
            let (aprefix, alocal) = split_qname(&aname);
            // Per XML Namespaces, unprefixed attributes do not inherit the default namespace.
            let auri = if aprefix.is_empty() {
                None
            } else {
                ns.get(aprefix).cloned()
            };
            let local_name = alocal.to_string();
            let aptr = alloc_xml_node(XmlNodeData {
                kind: XML_KIND_ATTRIBUTE,
                parent: 0,
                name: aname,
                local_name,
                uri: auri,
                text: aval,
                children: Vec::new(),
                attributes: Vec::new(),
            });
            if aptr != 0 {
                attr_ptrs.push(aptr);
            }
        }

        let (prefix, local) = split_qname(&tag_name);
        let uri = ns.get(prefix).cloned();
        let elem_ptr = alloc_xml_node(XmlNodeData {
            kind: XML_KIND_ELEMENT,
            parent: 0,
            name: tag_name.clone(),
            local_name: local.to_string(),
            uri,
            text: String::new(),
            children: Vec::new(),
            attributes: attr_ptrs,
        });
        if elem_ptr == 0 {
            return false;
        }
        if stack.is_empty() {
            saw_root = true;
        }
        if self_closing {
            if let Some(parent) = stack.last_mut() {
                parent.children.push(elem_ptr);
            } else {
                root_children.push(elem_ptr);
            }
        } else {
            stack.push(StackFrame {
                ptr: elem_ptr,
                name: tag_name,
                namespaces: ns,
                children: Vec::new(),
            });
        }
    }

    // Flush any unclosed frames safely rather than dropping them.
    while let Some(frame) = stack.pop() {
        attach_children(frame.ptr, frame.children);
        if let Some(parent) = stack.last_mut() {
            parent.children.push(frame.ptr);
        } else {
            root_children.push(frame.ptr);
        }
    }

    if !saw_root || root_children.is_empty() {
        return false;
    }

    XML_NODES.lock().insert(
        doc_ptr,
        XmlNodeData {
            kind: XML_KIND_DOCUMENT,
            parent: 0,
            name: String::new(),
            local_name: String::new(),
            uri: None,
            text: String::new(),
            children: Vec::new(),
            attributes: Vec::new(),
        },
    );
    attach_children(doc_ptr, root_children);
    true
}

/// Compute `-[NSXMLNode stringValue]` without holding `XML_NODES` recursively.
pub(in crate::objc) fn xml_node_string_value(ptr: usize) -> String {
    let mut out = String::new();
    let mut stack = vec![ptr];
    let guard = XML_NODES.lock();
    while let Some(cur) = stack.pop() {
        let Some(node) = guard.get(&cur) else {
            continue;
        };
        if node.kind == XML_KIND_ATTRIBUTE || node.kind == XML_KIND_TEXT {
            out.push_str(&node.text);
        } else {
            for &ch in node.children.iter().rev() {
                stack.push(ch);
            }
        }
    }
    out
}

fn node_matches_name(node: &XmlNodeData, seg: &str) -> bool {
    seg == "*" || node.name == seg || node.local_name == seg
}

/// Evaluate a practical subset of XPath (`/a/b/c`, `//item`, `/rss//item`, `a/b`, `*`, trailing `@attr`).
pub(in crate::objc) fn xml_nodes_for_xpath(root_ptr: usize, xpath: &str) -> Vec<usize> {
    let xp = xpath.trim();
    if xp.is_empty() {
        return Vec::new();
    }
    let mut steps: Vec<(bool, &str)> = Vec::new();
    let mut rest = xp;
    if rest.starts_with("//") {
        rest = &rest[2..];
        let mut first = true;
        for part in rest.split('/') {
            if part.is_empty() {
                continue;
            }
            steps.push((first, part));
            first = false;
        }
    } else {
        let bytes = rest.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            let mut descendant = false;
            if bytes[i] == b'/' {
                if i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                    descendant = true;
                    i += 2;
                } else {
                    i += 1;
                }
            }
            let start = i;
            while i < bytes.len() && bytes[i] != b'/' {
                i += 1;
            }
            let seg = &rest[start..i];
            if !seg.is_empty() {
                steps.push((descendant, seg));
            }
        }
    }
    if steps.is_empty() {
        return Vec::new();
    }

    let guard = XML_NODES.lock();
    if !guard.contains_key(&root_ptr) {
        return Vec::new();
    }
    let mut current = vec![root_ptr];
    for (descendant, seg) in steps {
        let mut next = Vec::new();
        if let Some(attr_name) = seg.strip_prefix('@') {
            for &ptr in &current {
                if descendant {
                    let mut stack = vec![ptr];
                    while let Some(c) = stack.pop() {
                        if let Some(n) = guard.get(&c) {
                            for &ap in &n.attributes {
                                if let Some(an) = guard.get(&ap) {
                                    if node_matches_name(an, attr_name) {
                                        next.push(ap);
                                    }
                                }
                            }
                            for &ch in n.children.iter().rev() {
                                stack.push(ch);
                            }
                        }
                    }
                } else if let Some(n) = guard.get(&ptr) {
                    for &ap in &n.attributes {
                        if let Some(an) = guard.get(&ap) {
                            if node_matches_name(an, attr_name) {
                                next.push(ap);
                            }
                        }
                    }
                }
            }
        } else {
            for &ptr in &current {
                if seg == "." {
                    next.push(ptr);
                    continue;
                }
                if descendant {
                    let mut stack = Vec::new();
                    if let Some(n) = guard.get(&ptr) {
                        for &ch in n.children.iter().rev() {
                            stack.push(ch);
                        }
                    }
                    while let Some(c) = stack.pop() {
                        if let Some(n) = guard.get(&c) {
                            if n.kind == XML_KIND_ELEMENT && node_matches_name(n, seg) {
                                next.push(c);
                            }
                            for &ch in n.children.iter().rev() {
                                stack.push(ch);
                            }
                        }
                    }
                } else if let Some(n) = guard.get(&ptr) {
                    for &ch in &n.children {
                        if let Some(cn) = guard.get(&ch) {
                            if cn.kind == XML_KIND_ELEMENT && node_matches_name(cn, seg) {
                                next.push(ch);
                            }
                        }
                    }
                }
            }
        }
        current = next;
        if current.is_empty() {
            break;
        }
    }
    current
}
