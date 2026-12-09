//! In-window macOS `NSMenu` / `NSMenuItem` model and X11 menu bar + dropdown renderer.
//!
//! Because macOS apps render their application menu bar via `NSApplication.mainMenu` (`QCocoaMenuBar`)
//! rather than inside client Qt widget space, `macrun` reserves a `MENU_BAR_HEIGHT`-pixel strip at
//! the top of main application windows and draws/dispatches the guest `NSMenu` hierarchy there.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use darwin_gui::{coretext, x11_backend};

pub const MENU_BAR_HEIGHT: u32 = 26;
pub const NS_WINDOW_STYLE_MASK_TITLED: usize = 1 << 0;
pub const NS_WINDOW_STYLE_MASK_RESIZABLE: usize = 1 << 3;
pub const NS_WINDOW_STYLE_MASK_NONACTIVATING_PANEL: usize = 1 << 7;

#[derive(Clone, Debug)]
struct NsMenuData {
    title: String,
    items: Vec<usize>,
    delegate: usize,
    supermenu: usize,
    autoenables_items: bool,
}

impl Default for NsMenuData {
    fn default() -> Self {
        Self {
            title: String::new(),
            items: Vec::new(),
            delegate: 0,
            supermenu: 0,
            autoenables_items: true,
        }
    }
}

#[derive(Clone, Debug)]
struct NsMenuItemData {
    title: String,
    submenu: usize,
    parent_menu: usize,
    target: usize,
    action: usize,
    tag: isize,
    enabled: bool,
    hidden: bool,
    is_separator: bool,
    state: isize,
    key_equivalent: String,
    key_equiv_modifiers: usize,
    represented_object: usize,
}

impl Default for NsMenuItemData {
    fn default() -> Self {
        Self {
            title: String::new(),
            submenu: 0,
            parent_menu: 0,
            target: 0,
            action: 0,
            tag: 0,
            enabled: true,
            hidden: false,
            is_separator: false,
            state: 0,
            key_equivalent: String::new(),
            key_equiv_modifiers: 0,
            represented_object: 0,
        }
    }
}

#[derive(Clone, Debug)]
pub struct TopMenuSlot {
    pub x0: i32,
    pub x1: i32,
    pub title: String,
    pub submenu_ptr: usize,
}

#[derive(Clone, Debug)]
struct DropdownRow {
    item_ptr: usize,
    target: usize,
    action: usize,
    submenu: usize,
    y_top: i32,
    y_bottom: i32,
    is_separator: bool,
    enabled: bool,
    checked: bool,
    title: String,
    shortcut: String,
}

#[derive(Clone)]
struct OpenMenuDropdown {
    owner_nswin: usize,
    owner_win_id: u64,
    top_index: usize,
    menu_ptr: usize,
    popup_win_id: u64,
    popup_w: u32,
    popup_h: u32,
    hovered_row: Option<usize>,
    rows: Vec<DropdownRow>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MenuEventAction {
    /// Event is not handled by menu bar/dropdown; forward unmodified event to Cocoa.
    PassThrough,
    /// Event was inside content area of a window with a menu bar; forward with adjusted `y`.
    ForwardAdjustedY { y: i32 },
    /// Event was completely consumed by menu bar / dropdown UI.
    Consumed,
    /// User clicked an enabled dropdown menu item; caller should invoke its Cocoa action.
    InvokeItem {
        item_ptr: usize,
        target: usize,
        action: usize,
    },
}

static MENUS: Mutex<Option<HashMap<usize, NsMenuData>>> = Mutex::new(None);
static MENU_ITEMS: Mutex<Option<HashMap<usize, NsMenuItemData>>> = Mutex::new(None);
static MAIN_MENU: AtomicUsize = AtomicUsize::new(0);
static MENUBAR_WIN_IDS: Mutex<Option<HashSet<u64>>> = Mutex::new(None);
static TOP_BAR_HOVER: Mutex<Option<(u64, usize)>> = Mutex::new(None);
static ACTIVE_DROPDOWN: Mutex<Option<OpenMenuDropdown>> = Mutex::new(None);

pub fn register_menu(menu_ptr: usize, title: &str) {
    if menu_ptr == 0 {
        return;
    }
    let mut g = MENUS.lock().unwrap();
    let map = g.get_or_insert_with(HashMap::new);
    let entry = map.entry(menu_ptr).or_default();
    if !title.is_empty() {
        entry.title = title.to_string();
    }
}

pub fn register_menu_item(item_ptr: usize, is_separator: bool) {
    if item_ptr == 0 {
        return;
    }
    let mut g = MENU_ITEMS.lock().unwrap();
    let map = g.get_or_insert_with(HashMap::new);
    let entry = map.entry(item_ptr).or_default();
    if is_separator {
        entry.is_separator = true;
        entry.enabled = false;
    }
}

pub fn is_menu(ptr: usize) -> bool {
    ptr != 0
        && MENUS
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|m| m.contains_key(&ptr))
}

pub fn is_menu_item(ptr: usize) -> bool {
    ptr != 0
        && MENU_ITEMS
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|m| m.contains_key(&ptr))
}

pub fn init_menu_item(item_ptr: usize, title: &str, action: usize, key_equiv: &str) {
    if item_ptr == 0 {
        return;
    }
    let mut g = MENU_ITEMS.lock().unwrap();
    let map = g.get_or_insert_with(HashMap::new);
    let entry = map.entry(item_ptr).or_default();
    entry.title = title.to_string();
    entry.action = action;
    entry.key_equivalent = key_equiv.to_string();
    entry.is_separator = false;
    entry.enabled = true;
}

pub fn set_menu_title(menu_ptr: usize, title: &str) {
    let mut g = MENUS.lock().unwrap();
    let map = g.get_or_insert_with(HashMap::new);
    map.entry(menu_ptr).or_default().title = title.to_string();
}

pub fn menu_title(menu_ptr: usize) -> String {
    MENUS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&menu_ptr))
        .map(|d| d.title.clone())
        .unwrap_or_default()
}

pub fn set_menu_delegate(menu_ptr: usize, delegate: usize) {
    let mut g = MENUS.lock().unwrap();
    let map = g.get_or_insert_with(HashMap::new);
    map.entry(menu_ptr).or_default().delegate = delegate;
}

pub fn menu_delegate(menu_ptr: usize) -> usize {
    MENUS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&menu_ptr))
        .map(|d| d.delegate)
        .unwrap_or(0)
}

pub fn set_menu_autoenables_items(menu_ptr: usize, auto_enable: bool) {
    let mut g = MENUS.lock().unwrap();
    let map = g.get_or_insert_with(HashMap::new);
    map.entry(menu_ptr).or_default().autoenables_items = auto_enable;
}

pub fn menu_autoenables_items(menu_ptr: usize) -> bool {
    MENUS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&menu_ptr))
        .map(|d| d.autoenables_items)
        .unwrap_or(true)
}

pub fn menu_supermenu(menu_ptr: usize) -> usize {
    MENUS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&menu_ptr))
        .map(|d| d.supermenu)
        .unwrap_or(0)
}

pub fn menu_insert_item(menu_ptr: usize, item_ptr: usize, index: Option<usize>) {
    if menu_ptr == 0 || item_ptr == 0 {
        return;
    }
    {
        let mut mg = MENUS.lock().unwrap();
        let mmap = mg.get_or_insert_with(HashMap::new);
        let menu = mmap.entry(menu_ptr).or_default();
        if let Some(old_pos) = menu.items.iter().position(|&x| x == item_ptr) {
            menu.items.remove(old_pos);
        }
        let pos = index.unwrap_or(menu.items.len()).min(menu.items.len());
        menu.items.insert(pos, item_ptr);
    }
    let sub = {
        let mut ig = MENU_ITEMS.lock().unwrap();
        let imap = ig.get_or_insert_with(HashMap::new);
        let item = imap.entry(item_ptr).or_default();
        item.parent_menu = menu_ptr;
        item.submenu
    };
    if sub != 0 {
        let mut mg = MENUS.lock().unwrap();
        let mmap = mg.get_or_insert_with(HashMap::new);
        mmap.entry(sub).or_default().supermenu = menu_ptr;
    }
}

pub fn menu_remove_item(menu_ptr: usize, item_ptr: usize) {
    {
        let mut mg = MENUS.lock().unwrap();
        if let Some(menu) = mg.as_mut().and_then(|m| m.get_mut(&menu_ptr)) {
            menu.items.retain(|&x| x != item_ptr);
        }
    }
    let sub = {
        let mut ig = MENU_ITEMS.lock().unwrap();
        if let Some(item) = ig.as_mut().and_then(|m| m.get_mut(&item_ptr)) {
            if item.parent_menu == menu_ptr {
                item.parent_menu = 0;
            }
            item.submenu
        } else {
            0
        }
    };
    if sub != 0 {
        let mut mg = MENUS.lock().unwrap();
        if let Some(sub_menu) = mg.as_mut().and_then(|m| m.get_mut(&sub)) {
            if sub_menu.supermenu == menu_ptr {
                sub_menu.supermenu = 0;
            }
        }
    }
}

pub fn menu_remove_item_at_index(menu_ptr: usize, index: usize) {
    let removed = {
        let mut mg = MENUS.lock().unwrap();
        mg.as_mut()
            .and_then(|m| m.get_mut(&menu_ptr))
            .and_then(|menu| {
                if index < menu.items.len() {
                    Some(menu.items.remove(index))
                } else {
                    None
                }
            })
    };
    if let Some(item_ptr) = removed {
        let mut ig = MENU_ITEMS.lock().unwrap();
        if let Some(item) = ig.as_mut().and_then(|m| m.get_mut(&item_ptr)) {
            if item.parent_menu == menu_ptr {
                item.parent_menu = 0;
            }
        }
    }
}

pub fn menu_remove_all_items(menu_ptr: usize) {
    let old_items = {
        let mut mg = MENUS.lock().unwrap();
        mg.as_mut()
            .and_then(|m| m.get_mut(&menu_ptr))
            .map(|menu| core::mem::take(&mut menu.items))
            .unwrap_or_default()
    };
    let mut ig = MENU_ITEMS.lock().unwrap();
    if let Some(imap) = ig.as_mut() {
        for item_ptr in old_items {
            if let Some(item) = imap.get_mut(&item_ptr) {
                if item.parent_menu == menu_ptr {
                    item.parent_menu = 0;
                }
            }
        }
    }
}

pub fn menu_items(menu_ptr: usize) -> Vec<usize> {
    MENUS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&menu_ptr))
        .map(|d| d.items.clone())
        .unwrap_or_default()
}

pub fn menu_number_of_items(menu_ptr: usize) -> usize {
    MENUS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&menu_ptr))
        .map(|d| d.items.len())
        .unwrap_or(0)
}

pub fn menu_item_at_index(menu_ptr: usize, index: usize) -> usize {
    MENUS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&menu_ptr))
        .and_then(|d| d.items.get(index).copied())
        .unwrap_or(0)
}

pub fn menu_index_of_item(menu_ptr: usize, item_ptr: usize) -> isize {
    MENUS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&menu_ptr))
        .and_then(|d| d.items.iter().position(|&x| x == item_ptr))
        .map(|i| i as isize)
        .unwrap_or(-1)
}

pub fn menu_index_of_item_with_tag(menu_ptr: usize, tag: isize) -> isize {
    let items = menu_items(menu_ptr);
    let ig = MENU_ITEMS.lock().unwrap();
    let Some(imap) = ig.as_ref() else {
        return -1;
    };
    for (idx, item_ptr) in items.into_iter().enumerate() {
        if imap.get(&item_ptr).is_some_and(|it| it.tag == tag) {
            return idx as isize;
        }
    }
    -1
}

pub fn menu_item_with_tag(menu_ptr: usize, tag: isize) -> usize {
    let items = menu_items(menu_ptr);
    let ig = MENU_ITEMS.lock().unwrap();
    let Some(imap) = ig.as_ref() else {
        return 0;
    };
    for item_ptr in items {
        if imap.get(&item_ptr).is_some_and(|it| it.tag == tag) {
            return item_ptr;
        }
    }
    0
}

pub fn menu_index_of_item_with_submenu(menu_ptr: usize, submenu_ptr: usize) -> isize {
    if submenu_ptr == 0 {
        return -1;
    }
    let items = menu_items(menu_ptr);
    let ig = MENU_ITEMS.lock().unwrap();
    let Some(imap) = ig.as_ref() else {
        return -1;
    };
    for (idx, item_ptr) in items.into_iter().enumerate() {
        if imap.get(&item_ptr).is_some_and(|it| it.submenu == submenu_ptr) {
            return idx as isize;
        }
    }
    -1
}

pub fn menu_index_of_item_with_target_and_action(
    menu_ptr: usize,
    target: usize,
    action: usize,
) -> isize {
    let items = menu_items(menu_ptr);
    let ig = MENU_ITEMS.lock().unwrap();
    let Some(imap) = ig.as_ref() else {
        return -1;
    };
    for (idx, item_ptr) in items.into_iter().enumerate() {
        if let Some(it) = imap.get(&item_ptr) {
            if (target == 0 || it.target == target) && it.action == action {
                return idx as isize;
            }
        }
    }
    -1
}

pub fn set_item_submenu(item_ptr: usize, submenu_ptr: usize) {
    if item_ptr == 0 {
        return;
    }
    let parent = {
        let mut ig = MENU_ITEMS.lock().unwrap();
        let imap = ig.get_or_insert_with(HashMap::new);
        let item = imap.entry(item_ptr).or_default();
        item.submenu = submenu_ptr;
        item.parent_menu
    };
    if submenu_ptr != 0 {
        let mut mg = MENUS.lock().unwrap();
        let mmap = mg.get_or_insert_with(HashMap::new);
        mmap.entry(submenu_ptr).or_default().supermenu = parent;
    }
}

pub fn item_submenu(item_ptr: usize) -> usize {
    MENU_ITEMS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&item_ptr))
        .map(|it| it.submenu)
        .unwrap_or(0)
}

pub fn item_parent_menu(item_ptr: usize) -> usize {
    MENU_ITEMS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&item_ptr))
        .map(|it| it.parent_menu)
        .unwrap_or(0)
}

pub fn set_item_title(item_ptr: usize, title: &str) {
    let mut ig = MENU_ITEMS.lock().unwrap();
    let imap = ig.get_or_insert_with(HashMap::new);
    imap.entry(item_ptr).or_default().title = title.to_string();
}

pub fn item_title(item_ptr: usize) -> String {
    MENU_ITEMS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&item_ptr))
        .map(|it| it.title.clone())
        .unwrap_or_default()
}

pub fn set_item_target(item_ptr: usize, target: usize) {
    let mut ig = MENU_ITEMS.lock().unwrap();
    ig.get_or_insert_with(HashMap::new)
        .entry(item_ptr)
        .or_default()
        .target = target;
}

pub fn item_target(item_ptr: usize) -> usize {
    MENU_ITEMS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&item_ptr))
        .map(|it| it.target)
        .unwrap_or(0)
}

pub fn set_item_action(item_ptr: usize, action: usize) {
    let mut ig = MENU_ITEMS.lock().unwrap();
    ig.get_or_insert_with(HashMap::new)
        .entry(item_ptr)
        .or_default()
        .action = action;
}

pub fn item_action(item_ptr: usize) -> usize {
    MENU_ITEMS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&item_ptr))
        .map(|it| it.action)
        .unwrap_or(0)
}

pub fn set_item_tag(item_ptr: usize, tag: isize) {
    let mut ig = MENU_ITEMS.lock().unwrap();
    ig.get_or_insert_with(HashMap::new)
        .entry(item_ptr)
        .or_default()
        .tag = tag;
}

pub fn item_tag(item_ptr: usize) -> isize {
    MENU_ITEMS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&item_ptr))
        .map(|it| it.tag)
        .unwrap_or(0)
}

pub fn set_item_enabled(item_ptr: usize, enabled: bool) {
    let mut ig = MENU_ITEMS.lock().unwrap();
    ig.get_or_insert_with(HashMap::new)
        .entry(item_ptr)
        .or_default()
        .enabled = enabled;
}

pub fn item_enabled(item_ptr: usize) -> bool {
    MENU_ITEMS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&item_ptr))
        .map(|it| it.enabled)
        .unwrap_or(false)
}

pub fn set_item_hidden(item_ptr: usize, hidden: bool) {
    let mut ig = MENU_ITEMS.lock().unwrap();
    ig.get_or_insert_with(HashMap::new)
        .entry(item_ptr)
        .or_default()
        .hidden = hidden;
}

pub fn item_hidden(item_ptr: usize) -> bool {
    MENU_ITEMS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&item_ptr))
        .map(|it| it.hidden)
        .unwrap_or(false)
}

pub fn set_item_state(item_ptr: usize, state: isize) {
    let mut ig = MENU_ITEMS.lock().unwrap();
    ig.get_or_insert_with(HashMap::new)
        .entry(item_ptr)
        .or_default()
        .state = state;
}

pub fn item_state(item_ptr: usize) -> isize {
    MENU_ITEMS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&item_ptr))
        .map(|it| it.state)
        .unwrap_or(0)
}

pub fn item_is_separator(item_ptr: usize) -> bool {
    MENU_ITEMS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&item_ptr))
        .is_some_and(|it| it.is_separator)
}

pub fn set_item_key_equivalent(item_ptr: usize, key: &str) {
    let mut ig = MENU_ITEMS.lock().unwrap();
    ig.get_or_insert_with(HashMap::new)
        .entry(item_ptr)
        .or_default()
        .key_equivalent = key.to_string();
}

pub fn item_key_equivalent(item_ptr: usize) -> String {
    MENU_ITEMS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&item_ptr))
        .map(|it| it.key_equivalent.clone())
        .unwrap_or_default()
}

pub fn set_item_key_modifier_mask(item_ptr: usize, mask: usize) {
    let mut ig = MENU_ITEMS.lock().unwrap();
    ig.get_or_insert_with(HashMap::new)
        .entry(item_ptr)
        .or_default()
        .key_equiv_modifiers = mask;
}

pub fn item_key_modifier_mask(item_ptr: usize) -> usize {
    MENU_ITEMS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&item_ptr))
        .map(|it| it.key_equiv_modifiers)
        .unwrap_or(0)
}

pub fn set_item_represented_object(item_ptr: usize, obj: usize) {
    let mut ig = MENU_ITEMS.lock().unwrap();
    ig.get_or_insert_with(HashMap::new)
        .entry(item_ptr)
        .or_default()
        .represented_object = obj;
}

pub fn item_represented_object(item_ptr: usize) -> usize {
    MENU_ITEMS
        .lock()
        .unwrap()
        .as_ref()
        .and_then(|m| m.get(&item_ptr))
        .map(|it| it.represented_object)
        .unwrap_or(0)
}

pub fn set_main_menu(menu_ptr: usize) {
    MAIN_MENU.store(menu_ptr, Ordering::Release);
}

pub fn main_menu() -> usize {
    MAIN_MENU.load(Ordering::Acquire)
}

pub fn window_eligible_for_menubar(style_mask: usize, is_panel: bool) -> bool {
    !is_panel
        && (style_mask & NS_WINDOW_STYLE_MASK_TITLED) != 0
        && (style_mask & NS_WINDOW_STYLE_MASK_RESIZABLE) != 0
}

pub fn mark_window_has_menubar(win_id: u64) {
    if win_id != 0 {
        MENUBAR_WIN_IDS
            .lock()
            .unwrap()
            .get_or_insert_with(HashSet::new)
            .insert(win_id);
    }
}

pub fn unmark_window_menubar(win_id: u64) {
    if let Some(s) = MENUBAR_WIN_IDS.lock().unwrap().as_mut() {
        s.remove(&win_id);
    }
}

pub fn has_menubar(win_id: u64) -> bool {
    win_id != 0
        && MENUBAR_WIN_IDS
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|s| s.contains(&win_id))
}

fn app_display_name() -> String {
    let exe = crate::get_executable_path();
    let stem = std::path::Path::new(&exe)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("Application")
        .trim();
    if stem.is_empty() {
        "Application".to_string()
    } else {
        stem.to_string()
    }
}

/// Compute clickable top-level menu bar slots from `MAIN_MENU`.
pub fn compute_top_bar_items() -> Vec<TopMenuSlot> {
    let main_ptr = main_menu();
    if main_ptr == 0 {
        return Vec::new();
    }
    let item_ptrs = menu_items(main_ptr);
    if item_ptrs.is_empty() {
        return Vec::new();
    }

    let snapshot: Vec<(usize, String, usize, String, bool, bool)> = {
        let ig = MENU_ITEMS.lock().unwrap();
        let mg = MENUS.lock().unwrap();
        let Some(imap) = ig.as_ref() else {
            return Vec::new();
        };
        item_ptrs
            .into_iter()
            .filter_map(|p| {
                let it = imap.get(&p)?;
                let sub_title = if it.submenu != 0 {
                    mg.as_ref()
                        .and_then(|m| m.get(&it.submenu))
                        .map(|s| s.title.clone())
                        .unwrap_or_default()
                } else {
                    String::new()
                };
                Some((
                    p,
                    it.title.clone(),
                    it.submenu,
                    sub_title,
                    it.hidden,
                    it.is_separator,
                ))
            })
            .collect()
    };

    let mut slots = Vec::new();
    let mut x = 6i32;
    let mut app_name_used = false;
    for (idx, (_item_ptr, item_title, sub_ptr, sub_title, hidden, is_sep)) in
        snapshot.into_iter().enumerate()
    {
        if hidden || is_sep {
            continue;
        }
        let raw_title = if !sub_title.is_empty() {
            sub_title
        } else {
            item_title
        };
        let mut clean = raw_title.replace('&', "");
        if idx == 0
            && (clean.is_empty()
                || clean == "Apple"
                || clean == "NSApplication"
                || clean == "Application")
        {
            clean = app_display_name();
            app_name_used = true;
        } else if idx == 0 && !app_name_used && clean.len() <= 2 {
            clean = app_display_name();
            app_name_used = true;
        }
        if clean.is_empty() {
            continue;
        }
        let tw = coretext::measure_text_px(13.0, &clean).max(20);
        let pad_x = 11i32;
        let slot_w = tw + pad_x * 2;
        slots.push(TopMenuSlot {
            x0: x,
            x1: x + slot_w,
            title: clean,
            submenu_ptr: sub_ptr,
        });
        x += slot_w + 2;
    }
    slots
}

fn fill_rect_bgra(
    buf: &mut [u8],
    buf_w: usize,
    buf_h: usize,
    x: i32,
    y: i32,
    w: i32,
    h: i32,
    bgra: [u8; 4],
) {
    let x0 = x.max(0) as usize;
    let y0 = y.max(0) as usize;
    let x1 = (x + w).min(buf_w as i32).max(0) as usize;
    let y1 = (y + h).min(buf_h as i32).max(0) as usize;
    for py in y0..y1 {
        let row = py * buf_w * 4;
        for px in x0..x1 {
            let off = row + px * 4;
            buf[off..off + 4].copy_from_slice(&bgra);
        }
    }
}

pub fn draw_menubar_for_window(win_id: u64, width: u32) {
    if !has_menubar(win_id) || width == 0 {
        return;
    }
    let w = width as usize;
    let h = MENU_BAR_HEIGHT as usize;
    let mut pixels = vec![0u8; w * h * 4];
    // Dark bar #262626 -> BGRA [0x26, 0x26, 0x26, 0xff]
    fill_rect_bgra(&mut pixels, w, h, 0, 0, w as i32, h as i32, [0x26, 0x26, 0x26, 0xff]);
    // 1px bottom divider #3f3f3f
    fill_rect_bgra(
        &mut pixels,
        w,
        h,
        0,
        h as i32 - 1,
        w as i32,
        1,
        [0x3f, 0x3f, 0x3f, 0xff],
    );

    let open_idx = {
        let g = ACTIVE_DROPDOWN.lock().unwrap();
        g.as_ref()
            .filter(|d| d.owner_win_id == win_id)
            .map(|d| d.top_index)
    };
    let hover_idx = {
        let g = TOP_BAR_HOVER.lock().unwrap();
        g.and_then(|(wid, idx)| if wid == win_id { Some(idx) } else { None })
    };

    let slots = compute_top_bar_items();
    for (idx, slot) in slots.iter().enumerate() {
        if slot.x0 >= w as i32 {
            break;
        }
        if open_idx == Some(idx) {
            fill_rect_bgra(
                &mut pixels,
                w,
                h,
                slot.x0,
                2,
                slot.x1 - slot.x0,
                h as i32 - 5,
                [0xb3, 0x64, 0x2d, 0xff], // #2d64b3 highlight in BGRA
            );
        } else if hover_idx == Some(idx) {
            fill_rect_bgra(
                &mut pixels,
                w,
                h,
                slot.x0,
                2,
                slot.x1 - slot.x0,
                h as i32 - 5,
                [0x3a, 0x3a, 0x3a, 0xff],
            );
        }
        coretext::draw_text_bgra(
            &mut pixels,
            w,
            h,
            slot.x0 + 11,
            17,
            13.0,
            [0xea, 0xea, 0xea, 0xff],
            &slot.title,
        );
    }

    x11_backend::present_bgra_region(
        win_id,
        0,
        0,
        width,
        MENU_BAR_HEIGHT,
        width * 4,
        pixels.as_mut_ptr(),
    );
}

fn format_shortcut(key: &str, mods: usize) -> String {
    if key.is_empty() {
        return String::new();
    }
    let mut s = String::new();
    if (mods & (1 << 18)) != 0 {
        s.push('^');
    }
    if (mods & (1 << 19)) != 0 {
        s.push_str("Alt+");
    }
    if (mods & (1 << 17)) != 0 {
        s.push_str("Shift+");
    }
    if (mods & (1 << 20)) != 0 || mods == 0 {
        s.push_str("Cmd+");
    }
    let disp = if key == "\r" {
        "Return".to_string()
    } else if key == "\x1b" {
        "Esc".to_string()
    } else if key == "\t" {
        "Tab".to_string()
    } else {
        key.to_ascii_uppercase()
    };
    s.push_str(&disp);
    s
}

fn build_dropdown_rows(menu_ptr: usize) -> (Vec<DropdownRow>, u32, u32) {
    let item_ptrs = menu_items(menu_ptr);
    let raw_items: Vec<NsMenuItemData> = {
        let ig = MENU_ITEMS.lock().unwrap();
        let Some(imap) = ig.as_ref() else {
            return (Vec::new(), 180, 32);
        };
        item_ptrs
            .into_iter()
            .filter_map(|p| {
                let mut d = imap.get(&p)?.clone();
                // Carry pointer via tag? Better store tuple
                if d.hidden {
                    return None;
                }
                d.represented_object = p; // temporary carrier for item_ptr locally
                Some(d)
            })
            .collect()
    };

    // Collapse leading/trailing/consecutive separators cleanly
    let mut filtered = Vec::new();
    let mut prev_sep = true;
    for it in raw_items {
        if it.is_separator {
            if !prev_sep {
                filtered.push(it);
                prev_sep = true;
            }
        } else {
            filtered.push(it);
            prev_sep = false;
        }
    }
    if filtered.last().is_some_and(|it| it.is_separator) {
        filtered.pop();
    }

    let mut max_title_w = 100i32;
    let mut max_short_w = 0i32;
    let mut rows = Vec::with_capacity(filtered.len());
    let mut y = 4i32;

    for it in filtered {
        let item_ptr = it.represented_object;
        if it.is_separator {
            rows.push(DropdownRow {
                item_ptr,
                target: 0,
                action: 0,
                submenu: 0,
                y_top: y,
                y_bottom: y + 9,
                is_separator: true,
                enabled: false,
                checked: false,
                title: String::new(),
                shortcut: String::new(),
            });
            y += 9;
        } else {
            let clean_title = it.title.replace('&', "");
            let mut shortcut = if it.submenu != 0 {
                ">".to_string()
            } else {
                format_shortcut(&it.key_equivalent, it.key_equiv_modifiers)
            };
            if clean_title.is_empty() && shortcut.is_empty() {
                shortcut = String::new();
            }
            let tw = coretext::measure_text_px(13.0, &clean_title);
            let sw = if shortcut.is_empty() {
                0
            } else {
                coretext::measure_text_px(12.0, &shortcut) + 20
            };
            max_title_w = max_title_w.max(tw);
            max_short_w = max_short_w.max(sw);
            let row_h = 24i32;
            rows.push(DropdownRow {
                item_ptr,
                target: it.target,
                action: it.action,
                submenu: it.submenu,
                y_top: y,
                y_bottom: y + row_h,
                is_separator: false,
                enabled: it.enabled && (it.action != 0 || it.submenu != 0),
                checked: it.state > 0,
                title: clean_title,
                shortcut,
            });
            y += row_h;
        }
    }

    let width = (24 + max_title_w + max_short_w + 18).clamp(180, 480) as u32;
    let height = (y + 4).max(28) as u32;
    (rows, width, height)
}

fn draw_dropdown(d: &OpenMenuDropdown) {
    let w = d.popup_w as usize;
    let h = d.popup_h as usize;
    if w == 0 || h == 0 {
        return;
    }
    let mut pixels = vec![0u8; w * h * 4];
    fill_rect_bgra(&mut pixels, w, h, 0, 0, w as i32, h as i32, [0x2b, 0x2b, 0x2b, 0xff]);
    // Subtle 1px border #4e4e4e
    fill_rect_bgra(&mut pixels, w, h, 0, 0, w as i32, 1, [0x4e, 0x4e, 0x4e, 0xff]);
    fill_rect_bgra(
        &mut pixels,
        w,
        h,
        0,
        h as i32 - 1,
        w as i32,
        1,
        [0x4e, 0x4e, 0x4e, 0xff],
    );
    fill_rect_bgra(&mut pixels, w, h, 0, 0, 1, h as i32, [0x4e, 0x4e, 0x4e, 0xff]);
    fill_rect_bgra(
        &mut pixels,
        w,
        h,
        w as i32 - 1,
        0,
        1,
        h as i32,
        [0x4e, 0x4e, 0x4e, 0xff],
    );

    for (idx, row) in d.rows.iter().enumerate() {
        if row.is_separator {
            let cy = (row.y_top + row.y_bottom) / 2;
            fill_rect_bgra(
                &mut pixels,
                w,
                h,
                8,
                cy,
                w as i32 - 16,
                1,
                [0x48, 0x48, 0x48, 0xff],
            );
            continue;
        }
        let is_hov = d.hovered_row == Some(idx) && row.enabled;
        if is_hov {
            fill_rect_bgra(
                &mut pixels,
                w,
                h,
                3,
                row.y_top + 1,
                w as i32 - 6,
                row.y_bottom - row.y_top - 2,
                [0xb3, 0x64, 0x2d, 0xff],
            );
        }
        let text_rgba = if !row.enabled {
            [0x7a, 0x7a, 0x7a, 0xff]
        } else {
            [0xf2, 0xf2, 0xf2, 0xff]
        };
        let baseline = row.y_top + 16;
        if row.checked {
            coretext::draw_text_bgra(&mut pixels, w, h, 7, baseline, 13.0, text_rgba, "*");
        }
        coretext::draw_text_bgra(&mut pixels, w, h, 22, baseline, 13.0, text_rgba, &row.title);
        if !row.shortcut.is_empty() {
            let sw = coretext::measure_text_px(12.0, &row.shortcut);
            let sx = (w as i32 - sw - 12).max(24);
            let sc_rgba = if is_hov {
                [0xea, 0xea, 0xea, 0xff]
            } else if row.enabled {
                [0xa8, 0xa8, 0xa8, 0xff]
            } else {
                [0x66, 0x66, 0x66, 0xff]
            };
            coretext::draw_text_bgra(&mut pixels, w, h, sx, baseline, 12.0, sc_rgba, &row.shortcut);
        }
    }

    x11_backend::present_bgra_region(
        d.popup_win_id,
        0,
        0,
        d.popup_w,
        d.popup_h,
        d.popup_w * 4,
        pixels.as_mut_ptr(),
    );
}

pub fn close_dropdown(notify_did_close: fn(usize)) {
    let closed = ACTIVE_DROPDOWN.lock().unwrap().take();
    if let Some(d) = closed {
        x11_backend::destroy_window(d.popup_win_id);
        notify_did_close(d.menu_ptr);
        if let Some((w, _)) = x11_backend::window_content_size(d.owner_win_id) {
            draw_menubar_for_window(d.owner_win_id, w);
        }
    }
}

pub fn open_dropdown(
    owner_nswin: usize,
    owner_win_id: u64,
    top_index: usize,
    slot: &TopMenuSlot,
    notify_will_open: fn(usize),
    notify_did_close: fn(usize),
) {
    close_dropdown(notify_did_close);
    if slot.submenu_ptr == 0 {
        return;
    }
    // Notify Cocoa menu delegate BEFORE building rows so Qt populates & validates items.
    notify_will_open(slot.submenu_ptr);
    let (rows, popup_w, popup_h) = build_dropdown_rows(slot.submenu_ptr);
    if rows.is_empty() {
        notify_did_close(slot.submenu_ptr);
        return;
    }
    let (rx, ry) = x11_backend::get_window_root_pos(owner_win_id).unwrap_or((100, 100));
    let (sw, sh) = x11_backend::screen_dimensions();
    let px = (rx + slot.x0).clamp(0, (sw as i32 - popup_w as i32).max(0));
    let py = (ry + MENU_BAR_HEIGHT as i32).clamp(0, (sh as i32 - popup_h as i32).max(0));
    let popup_win_id = x11_backend::create_window_ex(
        px,
        py,
        popup_w,
        popup_h,
        "macrun-menu",
        true,
        0,
    );
    if popup_win_id == 0 {
        notify_did_close(slot.submenu_ptr);
        return;
    }
    let dd = OpenMenuDropdown {
        owner_nswin,
        owner_win_id,
        top_index,
        menu_ptr: slot.submenu_ptr,
        popup_win_id,
        popup_w,
        popup_h,
        hovered_row: None,
        rows,
    };
    *ACTIVE_DROPDOWN.lock().unwrap() = Some(dd.clone());
    x11_backend::show_window(popup_win_id);
    draw_dropdown(&dd);
    if let Some((w, _)) = x11_backend::window_content_size(owner_win_id) {
        draw_menubar_for_window(owner_win_id, w);
    }
}

pub fn handle_x11_event(
    ev: &x11_backend::X11Event,
    find_nswin: fn(u64) -> Option<usize>,
    notify_will_open: fn(usize),
    notify_did_close: fn(usize),
) -> MenuEventAction {
    let active = ACTIVE_DROPDOWN.lock().unwrap().clone();
    match ev {
        x11_backend::X11Event::Expose { win_id } => {
            if let Some(ref dd) = active {
                if dd.popup_win_id == *win_id {
                    draw_dropdown(dd);
                    return MenuEventAction::Consumed;
                }
            }
            if has_menubar(*win_id) {
                if let Some((w, _)) = x11_backend::window_content_size(*win_id) {
                    draw_menubar_for_window(*win_id, w);
                }
            }
            MenuEventAction::PassThrough
        }
        x11_backend::X11Event::Resize { win_id, width, .. } => {
            if has_menubar(*win_id) {
                draw_menubar_for_window(*win_id, *width);
            }
            MenuEventAction::PassThrough
        }
        x11_backend::X11Event::KeyDown {
            win_id, keysym, ..
        } => {
            if active.as_ref().is_some_and(|dd| dd.popup_win_id == *win_id) {
                if *keysym == 0xff1b {
                    close_dropdown(notify_did_close);
                }
                return MenuEventAction::Consumed;
            }
            MenuEventAction::PassThrough
        }
        x11_backend::X11Event::KeyUp { win_id, .. } => {
            if active.as_ref().is_some_and(|dd| dd.popup_win_id == *win_id) {
                MenuEventAction::Consumed
            } else {
                MenuEventAction::PassThrough
            }
        }
        x11_backend::X11Event::MouseMove { win_id, x, y, .. } => {
            if let Some(ref dd) = active {
                if dd.popup_win_id == *win_id {
                    let row_idx = dd
                        .rows
                        .iter()
                        .position(|r| !r.is_separator && *y >= r.y_top && *y < r.y_bottom);
                    if dd.hovered_row != row_idx {
                        let mut g = ACTIVE_DROPDOWN.lock().unwrap();
                        if let Some(ref mut cur) = *g {
                            cur.hovered_row = row_idx;
                            let snap = cur.clone();
                            drop(g);
                            draw_dropdown(&snap);
                        }
                    }
                    return MenuEventAction::Consumed;
                }
            }
            if !has_menubar(*win_id) {
                return MenuEventAction::PassThrough;
            }
            if *y < MENU_BAR_HEIGHT as i32 {
                let slots = compute_top_bar_items();
                let hit = slots.iter().position(|s| *x >= s.x0 && *x < s.x1);
                let prev = *TOP_BAR_HOVER.lock().unwrap();
                let next = hit.map(|i| (*win_id, i));
                if prev != next {
                    *TOP_BAR_HOVER.lock().unwrap() = next;
                    if let Some((w, _)) = x11_backend::window_content_size(*win_id) {
                        draw_menubar_for_window(*win_id, w);
                    }
                }
                if let (Some(idx), Some(dd)) = (hit, active) {
                    if dd.owner_win_id == *win_id && dd.top_index != idx {
                        if let Some(nswin) = find_nswin(*win_id) {
                            open_dropdown(
                                nswin,
                                *win_id,
                                idx,
                                &slots[idx],
                                notify_will_open,
                                notify_did_close,
                            );
                        }
                    }
                }
                return MenuEventAction::Consumed;
            }
            if TOP_BAR_HOVER
                .lock()
                .unwrap()
                .is_some_and(|(wid, _)| wid == *win_id)
            {
                *TOP_BAR_HOVER.lock().unwrap() = None;
                if let Some((w, _)) = x11_backend::window_content_size(*win_id) {
                    draw_menubar_for_window(*win_id, w);
                }
            }
            MenuEventAction::ForwardAdjustedY {
                y: *y - MENU_BAR_HEIGHT as i32,
            }
        }
        x11_backend::X11Event::MouseDown { win_id, x, y, .. } => {
            if let Some(ref dd) = active {
                if dd.popup_win_id == *win_id {
                    if let Some(row) = dd
                        .rows
                        .iter()
                        .find(|r| !r.is_separator && r.enabled && *y >= r.y_top && *y < r.y_bottom)
                        .cloned()
                    {
                        if row.action != 0 {
                            close_dropdown(notify_did_close);
                            return MenuEventAction::InvokeItem {
                                item_ptr: row.item_ptr,
                                target: row.target,
                                action: row.action,
                            };
                        } else if row.submenu != 0 {
                            let sub_slot = TopMenuSlot {
                                x0: 0,
                                x1: 0,
                                title: row.title,
                                submenu_ptr: row.submenu,
                            };
                            open_dropdown(
                                dd.owner_nswin,
                                dd.owner_win_id,
                                dd.top_index,
                                &sub_slot,
                                notify_will_open,
                                notify_did_close,
                            );
                        }
                    } else {
                        close_dropdown(notify_did_close);
                    }
                    return MenuEventAction::Consumed;
                }
            }
            if has_menubar(*win_id) && *y < MENU_BAR_HEIGHT as i32 {
                let slots = compute_top_bar_items();
                if let Some(idx) = slots.iter().position(|s| *x >= s.x0 && *x < s.x1) {
                    if active
                        .as_ref()
                        .is_some_and(|dd| dd.owner_win_id == *win_id && dd.top_index == idx)
                    {
                        close_dropdown(notify_did_close);
                    } else if let Some(nswin) = find_nswin(*win_id) {
                        open_dropdown(
                            nswin,
                            *win_id,
                            idx,
                            &slots[idx],
                            notify_will_open,
                            notify_did_close,
                        );
                    }
                } else if active.is_some() {
                    close_dropdown(notify_did_close);
                }
                return MenuEventAction::Consumed;
            }
            if active.is_some() {
                close_dropdown(notify_did_close);
            }
            if has_menubar(*win_id) {
                MenuEventAction::ForwardAdjustedY {
                    y: *y - MENU_BAR_HEIGHT as i32,
                }
            } else {
                MenuEventAction::PassThrough
            }
        }
        x11_backend::X11Event::MouseUp { win_id, y, .. }
        | x11_backend::X11Event::Scroll { win_id, y, .. } => {
            if active.as_ref().is_some_and(|dd| dd.popup_win_id == *win_id) {
                return MenuEventAction::Consumed;
            }
            if has_menubar(*win_id) {
                if *y < MENU_BAR_HEIGHT as i32 {
                    return MenuEventAction::Consumed;
                }
                return MenuEventAction::ForwardAdjustedY {
                    y: *y - MENU_BAR_HEIGHT as i32,
                };
            }
            MenuEventAction::PassThrough
        }
        _ => MenuEventAction::PassThrough,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nsmenu_hierarchy_and_top_bar_slots() {
        let root_menu = 0x9000_0001usize;
        let app_item = 0x9000_0010usize;
        let app_sub = 0x9000_0011usize;
        let file_item = 0x9000_0020usize;
        let file_sub = 0x9000_0021usize;
        let save_item = 0x9000_0022usize;
        let sep_item = 0x9000_0023usize;

        register_menu(root_menu, "MainMenu");
        register_menu(app_sub, "");
        register_menu(file_sub, "File");

        init_menu_item(app_item, "", 0, "");
        set_item_submenu(app_item, app_sub);

        init_menu_item(file_item, "File", 0, "");
        set_item_tag(file_item, 77);
        set_item_submenu(file_item, file_sub);

        init_menu_item(save_item, "Save", 0x1234, "s");
        set_item_key_modifier_mask(save_item, 1 << 20);

        register_menu_item(sep_item, true);

        menu_insert_item(root_menu, app_item, None);
        menu_insert_item(root_menu, file_item, None);
        menu_insert_item(file_sub, save_item, None);
        menu_insert_item(file_sub, sep_item, None);

        assert_eq!(menu_item_with_tag(root_menu, 77), file_item);
        assert_eq!(menu_index_of_item_with_submenu(root_menu, file_sub), 1);
        assert_eq!(menu_supermenu(file_sub), root_menu);
        assert!(item_is_separator(sep_item));

        set_main_menu(root_menu);
        let slots = compute_top_bar_items();
        assert_eq!(slots.len(), 2);
        assert_eq!(slots[1].title, "File");
        assert!(slots[1].x0 > slots[0].x0);

        let (rows, pw, ph) = build_dropdown_rows(file_sub);
        // Trailing separator should be collapsed cleanly
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Save");
        assert_eq!(rows[0].shortcut, "Cmd+S");
        assert!(pw >= 180 && ph >= 28);

        set_main_menu(0);
    }
}
