//! Clean-room AppKit layout engine: `NSAutoresizingMaskOptions` spring-and-strut resizing,
//! superview-relative `NSLayoutConstraint` solver, and `NSLayoutAnchor` tracking.
//!
//! All geometry math is pure and unit-tested without requiring a live Mach-O guest.

use std::collections::HashMap;
use std::sync::Mutex;

use darwin_gui::coregraphics::{CGPoint, CGRect, CGSize};

// Verified against Xcode 27.2 AppKit/NSView.h (`NSAutoresizingMaskOptions`).
pub const NS_VIEW_NOT_SIZABLE: u32 = 0;
pub const NS_VIEW_MIN_X_MARGIN: u32 = 1;
pub const NS_VIEW_WIDTH_SIZABLE: u32 = 2;
pub const NS_VIEW_MAX_X_MARGIN: u32 = 4;
pub const NS_VIEW_MIN_Y_MARGIN: u32 = 8;
pub const NS_VIEW_HEIGHT_SIZABLE: u32 = 16;
pub const NS_VIEW_MAX_Y_MARGIN: u32 = 32;

// Verified against Xcode 27.2 AppKit/NSLayoutConstraint.h (`NSLayoutAttribute`).
pub const ATTR_NOT_AN_ATTRIBUTE: isize = 0;
pub const ATTR_LEFT: isize = 1;
pub const ATTR_RIGHT: isize = 2;
pub const ATTR_TOP: isize = 3;
pub const ATTR_BOTTOM: isize = 4;
pub const ATTR_LEADING: isize = 5;
pub const ATTR_TRAILING: isize = 6;
pub const ATTR_WIDTH: isize = 7;
pub const ATTR_HEIGHT: isize = 8;
pub const ATTR_CENTER_X: isize = 9;
pub const ATTR_CENTER_Y: isize = 10;
pub const ATTR_LAST_BASELINE: isize = 11;
pub const ATTR_FIRST_BASELINE: isize = 12;

// Verified against Xcode 27.2 AppKit/NSLayoutConstraint.h (`NSLayoutRelation`).
pub const REL_LESS_THAN_OR_EQUAL: isize = -1;
pub const REL_EQUAL: isize = 0;
pub const REL_GREATER_THAN_OR_EQUAL: isize = 1;

#[derive(Debug, Clone, Copy)]
pub struct ViewLayoutProps {
    pub autoresizing_mask: u32,
    pub autoresizes_subviews: bool,
    pub translates_autoresizing_mask: bool,
}

impl Default for ViewLayoutProps {
    fn default() -> Self {
        Self {
            autoresizing_mask: NS_VIEW_NOT_SIZABLE,
            autoresizes_subviews: true,
            translates_autoresizing_mask: true,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ConstraintSpec {
    pub holder: usize,
    pub first_item: usize,
    pub first_attr: isize,
    pub relation: isize,
    pub second_item: usize,
    pub second_attr: isize,
    pub multiplier: f64,
    pub constant: f64,
    pub priority: f64,
    pub active: bool,
}

#[derive(Debug, Clone, Copy)]
pub struct LayoutAnchorRef {
    pub view: usize,
    pub attr: isize,
}

static VIEW_LAYOUT_PROPS: Mutex<Option<HashMap<usize, ViewLayoutProps>>> = Mutex::new(None);
static VIEW_CONSTRAINTS: Mutex<Option<HashMap<usize, Vec<usize>>>> = Mutex::new(None);
static LAYOUT_ANCHORS: Mutex<Option<HashMap<usize, LayoutAnchorRef>>> = Mutex::new(None);
static CONSTRAINTS_STORE: Mutex<Option<HashMap<usize, ConstraintSpec>>> = Mutex::new(None);

pub fn set_view_layout_props(view: usize, props: ViewLayoutProps) {
    if view == 0 {
        return;
    }
    VIEW_LAYOUT_PROPS
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(view, props);
}

pub fn get_view_layout_props(view: usize) -> ViewLayoutProps {
    VIEW_LAYOUT_PROPS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&view).copied())
        .unwrap_or_default()
}

pub fn set_autoresizing_mask(view: usize, mask: u32) {
    if view == 0 {
        return;
    }
    let mut g = VIEW_LAYOUT_PROPS.lock().unwrap();
    let e = g.get_or_insert_with(HashMap::new).entry(view).or_default();
    e.autoresizing_mask = mask & 0x3f;
}

pub fn set_autoresizes_subviews(view: usize, flag: bool) {
    if view == 0 {
        return;
    }
    let mut g = VIEW_LAYOUT_PROPS.lock().unwrap();
    let e = g.get_or_insert_with(HashMap::new).entry(view).or_default();
    e.autoresizes_subviews = flag;
}

pub fn set_translates_autoresizing_mask(view: usize, flag: bool) {
    if view == 0 {
        return;
    }
    let mut g = VIEW_LAYOUT_PROPS.lock().unwrap();
    let e = g.get_or_insert_with(HashMap::new).entry(view).or_default();
    e.translates_autoresizing_mask = flag;
}

pub fn register_anchor(anchor_ptr: usize, view: usize, attr: isize) {
    if anchor_ptr == 0 {
        return;
    }
    LAYOUT_ANCHORS
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(anchor_ptr, LayoutAnchorRef { view, attr });
}

pub fn get_anchor(anchor_ptr: usize) -> Option<LayoutAnchorRef> {
    LAYOUT_ANCHORS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&anchor_ptr).copied())
}

pub fn insert_constraint(ptr: usize, spec: ConstraintSpec) {
    if ptr == 0 {
        return;
    }
    CONSTRAINTS_STORE
        .lock()
        .unwrap()
        .get_or_insert_with(HashMap::new)
        .insert(ptr, spec);
    if spec.holder != 0 {
        let mut vg = VIEW_CONSTRAINTS.lock().unwrap();
        let list = vg.get_or_insert_with(HashMap::new).entry(spec.holder).or_default();
        if !list.contains(&ptr) {
            list.push(ptr);
        }
    }
}

pub fn get_constraint(ptr: usize) -> Option<ConstraintSpec> {
    CONSTRAINTS_STORE
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&ptr).copied())
}

pub fn set_constraint_active(ptr: usize, active: bool) -> Option<ConstraintSpec> {
    let mut g = CONSTRAINTS_STORE.lock().unwrap();
    let c = g.as_mut()?.get_mut(&ptr)?;
    c.active = active;
    Some(*c)
}

pub fn set_constraint_constant(ptr: usize, constant: f64) -> Option<ConstraintSpec> {
    if !constant.is_finite() {
        return None;
    }
    let mut g = CONSTRAINTS_STORE.lock().unwrap();
    let c = g.as_mut()?.get_mut(&ptr)?;
    c.constant = constant;
    Some(*c)
}

pub fn attach_constraint_to_view(holder: usize, constraint_ptr: usize) {
    if holder == 0 || constraint_ptr == 0 {
        return;
    }
    if let Some(c) = CONSTRAINTS_STORE
        .lock()
        .unwrap()
        .as_mut()
        .and_then(|m| m.get_mut(&constraint_ptr))
    {
        c.holder = holder;
        c.active = true;
    }
    let mut vg = VIEW_CONSTRAINTS.lock().unwrap();
    let list = vg.get_or_insert_with(HashMap::new).entry(holder).or_default();
    if !list.contains(&constraint_ptr) {
        list.push(constraint_ptr);
    }
}

pub fn detach_constraint_from_view(holder: usize, constraint_ptr: usize) {
    if holder == 0 || constraint_ptr == 0 {
        return;
    }
    if let Some(c) = CONSTRAINTS_STORE
        .lock()
        .unwrap()
        .as_mut()
        .and_then(|m| m.get_mut(&constraint_ptr))
    {
        c.active = false;
    }
    if let Some(list) = VIEW_CONSTRAINTS
        .lock()
        .unwrap()
        .as_mut()
        .and_then(|m| m.get_mut(&holder))
    {
        list.retain(|&p| p != constraint_ptr);
    }
}

pub fn constraints_for_view(holder: usize) -> Vec<usize> {
    VIEW_CONSTRAINTS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&holder).cloned())
        .unwrap_or_default()
}

pub fn active_constraints_for_container(
    container: usize,
    children: &[usize],
) -> Vec<ConstraintSpec> {
    let store = CONSTRAINTS_STORE.lock().unwrap();
    let Some(map) = store.as_ref() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    // Collect constraints held by the container itself, self-size constraints held by direct
    // children (e.g. `child.height == 30`, `child.width == 1.62 * child.height`), and active
    // holderless constraints created via `NSLayoutConstraint.activateConstraints:` referencing them.
    // Never pull a child's internal constraints referencing its own grandchildren into the parent solve.
    for &c in map.values() {
        if !c.active || c.first_item == 0 {
            continue;
        }
        let child_self_constraint = children.contains(&c.holder)
            && c.first_item == c.holder
            && (c.second_item == 0 || c.second_item == c.holder);
        let holderless_in_scope = c.holder == 0
            && (c.first_item == container || children.contains(&c.first_item))
            && (c.second_item == 0
                || c.second_item == container
                || children.contains(&c.second_item));
        if c.holder == container || child_self_constraint || holderless_in_scope {
            out.push(c);
        }
    }
    out
}

/// 1D AppKit spring-and-strut solver along a single axis (X or Y).
///
/// `min_margin` = `origin` (distance from 0 edge), `size` = `extent`,
/// `max_margin` = `old_super - (origin + size)`.
#[inline]
fn resize_axis_1d(
    origin: f64,
    size: f64,
    old_super: f64,
    new_super: f64,
    flex_min: bool,
    flex_size: bool,
    flex_max: bool,
) -> (f64, f64) {
    let delta = new_super - old_super;
    if delta.abs() < 1e-6 || (!flex_min && !flex_size && !flex_max) {
        return (origin, size);
    }
    let min_m = origin;
    let max_m = old_super - (origin + size);

    let mut flex_total = 0.0;
    let mut flex_count = 0u32;
    if flex_min {
        flex_total += min_m.max(0.0);
        flex_count += 1;
    }
    if flex_size {
        flex_total += size.max(0.0);
        flex_count += 1;
    }
    if flex_max {
        flex_total += max_m.max(0.0);
        flex_count += 1;
    }

    let (d_min, d_size) = if flex_count == 1 {
        (
            if flex_min { delta } else { 0.0 },
            if flex_size { delta } else { 0.0 },
        )
    } else if flex_total > 1e-6 {
        (
            if flex_min { delta * (min_m.max(0.0) / flex_total) } else { 0.0 },
            if flex_size { delta * (size.max(0.0) / flex_total) } else { 0.0 },
        )
    } else {
        let share = delta / (flex_count as f64);
        (
            if flex_min { share } else { 0.0 },
            if flex_size { share } else { 0.0 },
        )
    };

    let new_origin = origin + d_min;
    let new_size = (size + d_size).max(0.0);
    (new_origin, new_size)
}

/// Apply macOS `NSView -resizeWithOldSuperviewSize:` using `NSAutoresizingMaskOptions`.
///
/// In both flipped and non-flipped AppKit coordinate systems, `MinYMargin` controls the
/// flexible space between `0` and `frame.origin.y`, while `MaxYMargin` controls the
/// flexible space between `frame.origin.y + frame.size.height` and `superview.height`.
pub fn autoresizing_resize_rect(
    child: CGRect,
    old_super: CGSize,
    new_super: CGSize,
    mask: u32,
) -> CGRect {
    if !old_super.width.is_finite()
        || !old_super.height.is_finite()
        || !new_super.width.is_finite()
        || !new_super.height.is_finite()
        || old_super.width <= 0.0
        || old_super.height <= 0.0
    {
        return child;
    }
    let (nx, nw) = resize_axis_1d(
        child.origin.x,
        child.size.width,
        old_super.width,
        new_super.width,
        (mask & NS_VIEW_MIN_X_MARGIN) != 0,
        (mask & NS_VIEW_WIDTH_SIZABLE) != 0,
        (mask & NS_VIEW_MAX_X_MARGIN) != 0,
    );
    let (ny, nh) = resize_axis_1d(
        child.origin.y,
        child.size.height,
        old_super.height,
        new_super.height,
        (mask & NS_VIEW_MIN_Y_MARGIN) != 0,
        (mask & NS_VIEW_HEIGHT_SIZABLE) != 0,
        (mask & NS_VIEW_MAX_Y_MARGIN) != 0,
    );
    CGRect {
        origin: CGPoint { x: nx, y: ny },
        size: CGSize { width: nw, height: nh },
    }
}

/// Read an attribute coordinate of `rect` in a container whose Y axis is `is_flipped`.
#[inline]
fn eval_attr(rect: CGRect, attr: isize, is_flipped: bool) -> Option<f64> {
    match attr {
        ATTR_LEFT | ATTR_LEADING => Some(rect.origin.x),
        ATTR_RIGHT | ATTR_TRAILING => Some(rect.origin.x + rect.size.width),
        ATTR_TOP => Some(if is_flipped {
            rect.origin.y
        } else {
            rect.origin.y + rect.size.height
        }),
        ATTR_BOTTOM | ATTR_LAST_BASELINE | ATTR_FIRST_BASELINE => Some(if is_flipped {
            rect.origin.y + rect.size.height
        } else {
            rect.origin.y
        }),
        ATTR_WIDTH => Some(rect.size.width),
        ATTR_HEIGHT => Some(rect.size.height),
        ATTR_CENTER_X => Some(rect.origin.x + rect.size.width * 0.5),
        ATTR_CENTER_Y => Some(rect.origin.y + rect.size.height * 0.5),
        _ => None,
    }
}

/// Solve a set of active `NSLayoutConstraint`s scoped to `container` (with local bounds
/// `(0, 0, container_size.width, container_size.height)`).
///
/// Crucially:
/// - `container` itself is NEVER mutated and its local bounds are `(0, 0, W, H)` rather than
///   its frame inside its own grandparent.
/// - Handles Interface Builder's reversed `superview.attr = child.attr * m + c` constraints
///   by algebraically inverting for `child.attr = (superview.attr - c) / m`.
/// - Tracks pinned opposite edges (`Left`+`Right`, `Top`+`Bottom`) so pinning both edges
///   computes both origin and size cleanly without drift.
pub fn solve_constraints_for_container(
    container: usize,
    container_size: CGSize,
    container_is_flipped: bool,
    constraints: &[ConstraintSpec],
    frames: &mut HashMap<usize, CGRect>,
) {
    if constraints.is_empty()
        || !container_size.width.is_finite()
        || !container_size.height.is_finite()
        || container_size.width <= 0.0
        || container_size.height <= 0.0
    {
        return;
    }
    let container_bounds = CGRect {
        origin: CGPoint { x: 0.0, y: 0.0 },
        size: container_size,
    };

    // Sort highest priority first so required (1000) constraints dominate lower priorities.
    let mut ordered: Vec<ConstraintSpec> = constraints
        .iter()
        .copied()
        .filter(|c| c.active && c.first_item != 0)
        .collect();
    ordered.sort_by(|a, b| {
        b.priority
            .partial_cmp(&a.priority)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    // Track per-child pinned edges to distinguish edge+size vs dual-edge pinning.
    let mut has_left: HashMap<usize, bool> = HashMap::new();
    let mut has_right: HashMap<usize, bool> = HashMap::new();
    let mut has_top: HashMap<usize, bool> = HashMap::new();
    let mut has_bottom: HashMap<usize, bool> = HashMap::new();

    // Normalize each constraint so if `first_item == container && second_item != 0 && second_item != container`,
    // we invert it to solve for the child (`second_item`).
    let mut normalized: Vec<ConstraintSpec> = Vec::with_capacity(ordered.len());
    for mut c in ordered {
        let mult = if c.multiplier.is_finite() && c.multiplier.abs() > 1e-9 {
            c.multiplier
        } else {
            1.0
        };
        let constant = if c.constant.is_finite() { c.constant } else { 0.0 };
        c.multiplier = mult;
        c.constant = constant;

        if c.first_item == container && c.second_item != 0 && c.second_item != container {
            // container.a1 (rel) child.a2 * m + c
            // => child.a2 (inv_rel) container.a1 * (1/m) + (-c/m)
            let inv_rel = if mult > 0.0 { -c.relation } else { c.relation };
            c = ConstraintSpec {
                holder: c.holder,
                first_item: c.second_item,
                first_attr: c.second_attr,
                relation: inv_rel,
                second_item: container,
                second_attr: c.first_attr,
                multiplier: 1.0 / mult,
                constant: -constant / mult,
                priority: c.priority,
                active: true,
            };
        } else if c.first_item == container {
            // Constraint solely on container itself (e.g. min width); never overwrite container size here.
            continue;
        }

        if c.relation == REL_EQUAL {
            match c.first_attr {
                ATTR_LEFT | ATTR_LEADING => {
                    has_left.insert(c.first_item, true);
                }
                ATTR_RIGHT | ATTR_TRAILING => {
                    has_right.insert(c.first_item, true);
                }
                ATTR_TOP => {
                    has_top.insert(c.first_item, true);
                }
                ATTR_BOTTOM | ATTR_LAST_BASELINE | ATTR_FIRST_BASELINE => {
                    has_bottom.insert(c.first_item, true);
                }
                _ => {}
            }
        }
        normalized.push(c);
    }

    // Track computed left/right/top/bottom edges per pass for dual-edge views.
    for _pass in 0..6 {
        for c in &normalized {
            let rhs_base = if c.second_item == 0 || c.second_attr == ATTR_NOT_AN_ATTRIBUTE {
                0.0
            } else if c.second_item == container {
                match eval_attr(container_bounds, c.second_attr, container_is_flipped) {
                    Some(v) => v,
                    None => continue,
                }
            } else {
                let r2 = frames.get(&c.second_item).copied().unwrap_or_default();
                match eval_attr(r2, c.second_attr, container_is_flipped) {
                    Some(v) => v,
                    None => continue,
                }
            };

            let target = rhs_base * c.multiplier + c.constant;
            if !target.is_finite() {
                continue;
            }

            let r1 = frames.entry(c.first_item).or_default();
            let apply_rel = |cur: f64, tgt: f64| -> f64 {
                match c.relation {
                    REL_LESS_THAN_OR_EQUAL => cur.min(tgt),
                    REL_GREATER_THAN_OR_EQUAL => cur.max(tgt),
                    _ => tgt,
                }
            };

            let dual_x = has_left.get(&c.first_item).copied().unwrap_or(false)
                && has_right.get(&c.first_item).copied().unwrap_or(false);
            let dual_y = has_top.get(&c.first_item).copied().unwrap_or(false)
                && has_bottom.get(&c.first_item).copied().unwrap_or(false);

            match c.first_attr {
                ATTR_LEFT | ATTR_LEADING => {
                    let old_right = r1.origin.x + r1.size.width;
                    let nx = apply_rel(r1.origin.x, target);
                    r1.origin.x = nx;
                    if dual_x {
                        r1.size.width = (old_right - nx).max(0.0);
                    }
                }
                ATTR_RIGHT | ATTR_TRAILING => {
                    let cur_right = r1.origin.x + r1.size.width;
                    let nr = apply_rel(cur_right, target);
                    if dual_x {
                        r1.size.width = (nr - r1.origin.x).max(0.0);
                    } else {
                        r1.origin.x = nr - r1.size.width;
                    }
                }
                ATTR_TOP => {
                    if container_is_flipped {
                        // Top == origin.y
                        let old_bot = r1.origin.y + r1.size.height;
                        let nt = apply_rel(r1.origin.y, target);
                        r1.origin.y = nt;
                        if dual_y {
                            r1.size.height = (old_bot - nt).max(0.0);
                        }
                    } else {
                        // Top == origin.y + height (y-up)
                        // Note: in AppKit y-up coordinates, `child.top = super.top + constant` with
                        // Interface Builder encodes distance DOWN from top (`super.top - constant` when
                        // stored as `NSFirstAttribute=Top(3), NSSecondAttribute=Top(3)`!).
                        // Wait: in Cocoa Auto Layout, Top is ALWAYS measured downward in Auto Layout
                        // layout-space (`child.top = super.top + 8` means 8pt BELOW top edge!).
                        // So in y-up Cocoa frame coordinates:
                        //   top_from_top_of_super = container_size.height - (r.origin.y + r.size.height)
                        // Let's handle top-down layout-space accurately via `solve_constraints_layout_space`!
                        let cur_top = r1.origin.y + r1.size.height;
                        let nt = apply_rel(cur_top, target);
                        if dual_y {
                            r1.size.height = (nt - r1.origin.y).max(0.0);
                        } else {
                            r1.origin.y = nt - r1.size.height;
                        }
                    }
                }
                ATTR_BOTTOM | ATTR_LAST_BASELINE | ATTR_FIRST_BASELINE => {
                    if container_is_flipped {
                        let cur_bot = r1.origin.y + r1.size.height;
                        let nb = apply_rel(cur_bot, target);
                        if dual_y {
                            r1.size.height = (nb - r1.origin.y).max(0.0);
                        } else {
                            r1.origin.y = nb - r1.size.height;
                        }
                    } else {
                        let old_top = r1.origin.y + r1.size.height;
                        let nb = apply_rel(r1.origin.y, target);
                        r1.origin.y = nb;
                        if dual_y {
                            r1.size.height = (old_top - nb).max(0.0);
                        }
                    }
                }
                ATTR_WIDTH => {
                    r1.size.width = apply_rel(r1.size.width, target).max(0.0);
                }
                ATTR_HEIGHT => {
                    r1.size.height = apply_rel(r1.size.height, target).max(0.0);
                }
                ATTR_CENTER_X => {
                    let cur_cx = r1.origin.x + r1.size.width * 0.5;
                    let ncx = apply_rel(cur_cx, target);
                    r1.origin.x = ncx - r1.size.width * 0.5;
                }
                ATTR_CENTER_Y => {
                    let cur_cy = r1.origin.y + r1.size.height * 0.5;
                    let ncy = apply_rel(cur_cy, target);
                    r1.origin.y = ncy - r1.size.height * 0.5;
                }
                _ => {}
            }
        }
    }
}

/// Solve `NSLayoutConstraint`s in Apple Auto Layout's canonical **top-down** coordinate space
/// (where `Top = 0`, `Bottom = H`, and positive `constant` moves downward/rightward), then
/// convert back to Cocoa frame coordinates (`is_flipped == false` => y-up, `is_flipped == true` => y-down).
///
/// Verified directly against `Base.lproj/Workspace.nib` constraints:
/// - `#32(NSButton).Top(3) == #30(TabBarView).Top(3) + 8.0` -> `NSButton` frame `{1490, 8, 14, 14}` inside `TabBarView` `{0, 339, 1514, 30}` (`30 - (8 + 14) = 8` from top!).
/// - `#495(NSTextField).Top(3) == #493(QLabDeckView).Top(3) + 6.0` and `#493.Bottom(4) == #495.Bottom(4) + 6.0` -> `31 - 6 - 6 = 19` tall, `y = 6`!
pub fn solve_constraints_auto_layout(
    container: usize,
    container_size: CGSize,
    container_is_flipped: bool,
    constraints: &[ConstraintSpec],
    frames: &mut HashMap<usize, CGRect>,
) {
    if constraints.is_empty()
        || !container_size.width.is_finite()
        || !container_size.height.is_finite()
        || container_size.width <= 0.0
        || container_size.height <= 0.0
    {
        return;
    }

    // Collect every child item referenced by these constraints.
    let mut items: Vec<usize> = Vec::new();
    for c in constraints {
        if !c.active {
            continue;
        }
        if c.first_item != 0 && c.first_item != container && !items.contains(&c.first_item) {
            items.push(c.first_item);
        }
        if c.second_item != 0 && c.second_item != container && !items.contains(&c.second_item) {
            items.push(c.second_item);
        }
    }
    if items.is_empty() {
        return;
    }

    // Convert child frames to top-down Auto Layout coordinates if the container is y-up.
    let h = container_size.height;
    let mut topdown: HashMap<usize, CGRect> = HashMap::with_capacity(items.len());
    for &item in &items {
        let r = frames.get(&item).copied().unwrap_or_default();
        let td = if container_is_flipped {
            r
        } else {
            CGRect {
                origin: CGPoint {
                    x: r.origin.x,
                    y: h - (r.origin.y + r.size.height),
                },
                size: r.size,
            }
        };
        topdown.insert(item, td);
    }

    // Solve in top-down space (`is_flipped = true`).
    solve_constraints_for_container(container, container_size, true, constraints, &mut topdown);

    // Convert solved frames back to the container's native coordinate system.
    for &item in &items {
        if let Some(td) = topdown.get(&item).copied() {
            let out = if container_is_flipped {
                td
            } else {
                CGRect {
                    origin: CGPoint {
                        x: td.origin.x,
                        y: h - (td.origin.y + td.size.height),
                    },
                    size: td.size,
                }
            };
            frames.insert(item, out);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rect(x: f64, y: f64, w: f64, h: f64) -> CGRect {
        CGRect {
            origin: CGPoint { x, y },
            size: CGSize { width: w, height: h },
        }
    }

    #[test]
    fn autoresizing_qlab_workspace_menubar_inset_shrink() {
        // Real QLab Workspace.nib: window 880x625 -> 880x599 (-26px menubar inset).
        // QLabBackgroundView has frame (0, 36, 880, 590), mask = W|H (0x12).
        // Bottom bar has frame (0, 0, 880, 36), mask = W|MaxY (0x22).
        let old_s = CGSize { width: 880.0, height: 625.0 };
        let new_s = CGSize { width: 880.0, height: 599.0 };

        let bg = autoresizing_resize_rect(
            rect(0.0, 36.0, 880.0, 590.0),
            old_s,
            new_s,
            NS_VIEW_WIDTH_SIZABLE | NS_VIEW_HEIGHT_SIZABLE,
        );
        assert!((bg.origin.y - 36.0).abs() < 1e-6);
        assert!((bg.size.height - 564.0).abs() < 1e-6);

        let bar = autoresizing_resize_rect(
            rect(0.0, 0.0, 880.0, 36.0),
            old_s,
            new_s,
            NS_VIEW_WIDTH_SIZABLE | NS_VIEW_MAX_Y_MARGIN,
        );
        assert!((bar.origin.y - 0.0).abs() < 1e-6);
        assert!((bar.size.height - 36.0).abs() < 1e-6);

        // Top-pinned TabBarView (mask = W|MinY = 0x0a) inside 500 -> 518 container:
        let tb = autoresizing_resize_rect(
            rect(0.0, 470.0, 890.0, 30.0),
            CGSize { width: 890.0, height: 500.0 },
            CGSize { width: 894.0, height: 518.0 },
            NS_VIEW_WIDTH_SIZABLE | NS_VIEW_MIN_Y_MARGIN,
        );
        assert!((tb.origin.y - 488.0).abs() < 1e-6); // pinned flush to top (488 + 30 = 518)!
        assert!((tb.size.width - 894.0).abs() < 1e-6);
        assert!((tb.size.height - 30.0).abs() < 1e-6);

        // Bottom-right button (mask = MinX|MaxY = 0x21) in widening window:
        let done_btn = autoresizing_resize_rect(
            rect(929.0, 1.0, 89.0, 32.0),
            CGSize { width: 1020.0, height: 555.0 },
            CGSize { width: 1120.0, height: 600.0 },
            NS_VIEW_MIN_X_MARGIN | NS_VIEW_MAX_Y_MARGIN,
        );
        assert!((done_btn.origin.x - 1029.0).abs() < 1e-6);
        assert!((done_btn.origin.y - 1.0).abs() < 1e-6);
        assert!((done_btn.size.width - 89.0).abs() < 1e-6);
    }

    #[test]
    fn auto_layout_solves_qlab_workspace_ib_constraints() {
        // Real Workspace.nib InspectorContainerView (#28, 880x300 y-up) -> TabBarView (#30)
        // Constraint #48: TabBar.Height == 30
        // Constraint #55: Inspector.Trailing == TabBar.Trailing + 0
        // Constraint #56: TabBar.Leading == Inspector.Leading + 0
        // Constraint #57: TabBar.Top == Inspector.Top + 0
        let container = 0x1000;
        let tabbar = 0x2000;
        let mut frames = HashMap::new();
        frames.insert(tabbar, rect(0.0, 339.0, 1514.0, 30.0));

        let cons = vec![
            ConstraintSpec {
                holder: tabbar,
                first_item: tabbar,
                first_attr: ATTR_HEIGHT,
                relation: REL_EQUAL,
                second_item: 0,
                second_attr: ATTR_NOT_AN_ATTRIBUTE,
                multiplier: 1.0,
                constant: 30.0,
                priority: 1000.0,
                active: true,
            },
            ConstraintSpec {
                holder: container,
                first_item: container,
                first_attr: ATTR_TRAILING,
                relation: REL_EQUAL,
                second_item: tabbar,
                second_attr: ATTR_TRAILING,
                multiplier: 1.0,
                constant: 0.0,
                priority: 1000.0,
                active: true,
            },
            ConstraintSpec {
                holder: container,
                first_item: tabbar,
                first_attr: ATTR_LEADING,
                relation: REL_EQUAL,
                second_item: container,
                second_attr: ATTR_LEADING,
                multiplier: 1.0,
                constant: 0.0,
                priority: 1000.0,
                active: true,
            },
            ConstraintSpec {
                holder: container,
                first_item: tabbar,
                first_attr: ATTR_TOP,
                relation: REL_EQUAL,
                second_item: container,
                second_attr: ATTR_TOP,
                multiplier: 1.0,
                constant: 0.0,
                priority: 1000.0,
                active: true,
            },
        ];

        solve_constraints_auto_layout(
            container,
            CGSize { width: 880.0, height: 300.0 },
            false,
            &cons,
            &mut frames,
        );
        let tb = frames[&tabbar];
        assert!((tb.origin.x - 0.0).abs() < 1e-6);
        assert!((tb.size.width - 880.0).abs() < 1e-6);
        assert!((tb.size.height - 30.0).abs() < 1e-6);
        // Top-pinned in 300px y-up container => y = 270!
        assert!((tb.origin.y - 270.0).abs() < 1e-6, "got y={}", tb.origin.y);
    }

    #[test]
    fn auto_layout_solves_centered_label_and_sibling_edges() {
        // Real Workspace.nib QLabDeckView (#493, 726x31) -> NSTextField (#495):
        // Trailing: deck.trailing == label.trailing + 8
        // Leading:  label.leading == deck.leading + 11
        // Bottom:   deck.bottom == label.bottom + 6
        // Top:      label.top == deck.top + 6
        let deck = 0x3000;
        let lbl = 0x3001;
        let mut frames = HashMap::new();
        frames.insert(lbl, rect(9.0, 6.0, 828.0, 19.0));
        let cons = vec![
            ConstraintSpec {
                holder: deck,
                first_item: deck,
                first_attr: ATTR_TRAILING,
                relation: REL_EQUAL,
                second_item: lbl,
                second_attr: ATTR_TRAILING,
                multiplier: 1.0,
                constant: 8.0,
                priority: 1000.0,
                active: true,
            },
            ConstraintSpec {
                holder: deck,
                first_item: lbl,
                first_attr: ATTR_LEADING,
                relation: REL_EQUAL,
                second_item: deck,
                second_attr: ATTR_LEADING,
                multiplier: 1.0,
                constant: 11.0,
                priority: 1000.0,
                active: true,
            },
            ConstraintSpec {
                holder: deck,
                first_item: deck,
                first_attr: ATTR_BOTTOM,
                relation: REL_EQUAL,
                second_item: lbl,
                second_attr: ATTR_BOTTOM,
                multiplier: 1.0,
                constant: 6.0,
                priority: 1000.0,
                active: true,
            },
            ConstraintSpec {
                holder: deck,
                first_item: lbl,
                first_attr: ATTR_TOP,
                relation: REL_EQUAL,
                second_item: deck,
                second_attr: ATTR_TOP,
                multiplier: 1.0,
                constant: 6.0,
                priority: 1000.0,
                active: true,
            },
        ];
        solve_constraints_auto_layout(
            deck,
            CGSize { width: 726.0, height: 31.0 },
            false,
            &cons,
            &mut frames,
        );
        let lr = frames[&lbl];
        assert!((lr.origin.x - 11.0).abs() < 1e-6);
        assert!((lr.size.width - 707.0).abs() < 1e-6);
        assert!((lr.origin.y - 6.0).abs() < 1e-6);
        assert!((lr.size.height - 19.0).abs() < 1e-6);
    }
}
