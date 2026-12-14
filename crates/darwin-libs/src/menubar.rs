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
    popup_x: i32,
    popup_y: i32,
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
static ACTIVE_DROPDOWNS: Mutex<Vec<OpenMenuDropdown>> = Mutex::new(Vec::new());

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

pub fn clone_menu_into(src_menu: usize, dst_menu: usize, mut alloc_item: impl FnMut() -> usize) {
    let (title, autoenables, src_items) = {
        let g = MENUS.lock().unwrap();
        let Some(src) = g.as_ref().and_then(|m| m.get(&src_menu)) else {
            return;
        };
        (src.title.clone(), src.autoenables_items, src.items.clone())
    };
    let item_copies: Vec<NsMenuItemData> = {
        let ig = MENU_ITEMS.lock().unwrap();
        src_items
            .iter()
            .filter_map(|id| ig.as_ref().and_then(|m| m.get(id).cloned()))
            .collect()
    };
    let mut dst_items = Vec::with_capacity(item_copies.len());
    {
        let mut ig = MENU_ITEMS.lock().unwrap();
        let imap = ig.get_or_insert_with(HashMap::new);
        for mut item in item_copies {
            let new_id = alloc_item();
            if new_id == 0 {
                continue;
            }
            item.parent_menu = dst_menu;
            imap.insert(new_id, item);
            dst_items.push(new_id);
        }
    }
    let mut mg = MENUS.lock().unwrap();
    let mmap = mg.get_or_insert_with(HashMap::new);
    let entry = mmap.entry(dst_menu).or_default();
    entry.title = title;
    entry.autoenables_items = autoenables;
    entry.items = dst_items;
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

pub fn menu_item_with_title(menu_ptr: usize, title: &str) -> usize {
    let items = menu_items(menu_ptr);
    let ig = MENU_ITEMS.lock().unwrap();
    let Some(imap) = ig.as_ref() else {
        return 0;
    };
    for item_ptr in items {
        if imap.get(&item_ptr).is_some_and(|it| it.title == title) {
            return item_ptr;
        }
    }
    0
}

pub fn menu_index_of_item_with_title(menu_ptr: usize, title: &str) -> isize {
    let items = menu_items(menu_ptr);
    let ig = MENU_ITEMS.lock().unwrap();
    let Some(imap) = ig.as_ref() else {
        return -1;
    };
    for (idx, item_ptr) in items.into_iter().enumerate() {
        if imap.get(&item_ptr).is_some_and(|it| it.title == title) {
            return idx as isize;
        }
    }
    -1
}

pub fn menu_index_of_item_with_represented_object(menu_ptr: usize, obj: usize) -> isize {
    let items = menu_items(menu_ptr);
    let ig = MENU_ITEMS.lock().unwrap();
    let Some(imap) = ig.as_ref() else {
        return -1;
    };
    for (idx, item_ptr) in items.into_iter().enumerate() {
        if imap.get(&item_ptr).is_some_and(|it| it.represented_object == obj) {
            return idx as isize;
        }
    }
    -1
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
        let g = ACTIVE_DROPDOWNS.lock().unwrap();
        g.first()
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
    build_dropdown_rows_ex(menu_ptr, false)
}

fn build_dropdown_rows_ex(menu_ptr: usize, allow_actionless: bool) -> (Vec<DropdownRow>, u32, u32) {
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

    // Filter empty non-action/non-submenu placeholder items, then collapse separators cleanly.
    let mut filtered = Vec::new();
    let mut prev_sep = true;
    for it in raw_items {
        if it.is_separator {
            if !prev_sep {
                filtered.push(it);
                prev_sep = true;
            }
        } else {
            let clean = it.title.replace('&', "");
            if clean.trim().is_empty() && it.action == 0 && it.submenu == 0 {
                continue;
            }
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
    let mut y = 5i32;

    for it in filtered {
        let item_ptr = it.represented_object;
        if it.is_separator {
            rows.push(DropdownRow {
                item_ptr,
                target: 0,
                action: 0,
                submenu: 0,
                y_top: y,
                y_bottom: y + 11,
                is_separator: true,
                enabled: false,
                checked: false,
                title: String::new(),
                shortcut: String::new(),
            });
            y += 11;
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
            let row_h = 22i32;
            rows.push(DropdownRow {
                item_ptr,
                target: it.target,
                action: it.action,
                submenu: it.submenu,
                y_top: y,
                y_bottom: y + row_h,
                is_separator: false,
                enabled: it.enabled && (allow_actionless || it.action != 0 || it.submenu != 0),
                checked: it.state > 0,
                title: clean_title,
                shortcut,
            });
            y += row_h;
        }
    }

    let width = (24 + max_title_w + max_short_w + 18).clamp(180, 480) as u32;
    let height = (y + 5).max(28) as u32;
    (rows, width, height)
}

fn put_pixel_bgra(buf: &mut [u8], buf_w: usize, buf_h: usize, x: i32, y: i32, bgra: [u8; 4]) {
    if x >= 0 && y >= 0 && (x as usize) < buf_w && (y as usize) < buf_h {
        let off = (y as usize * buf_w + x as usize) * 4;
        buf[off..off + 4].copy_from_slice(&bgra);
    }
}

fn draw_line_2px_bgra(
    buf: &mut [u8],
    buf_w: usize,
    buf_h: usize,
    x0: i32,
    y0: i32,
    x1: i32,
    y1: i32,
    bgra: [u8; 4],
) {
    let steps = (x1 - x0).abs().max((y1 - y0).abs()).max(1);
    for i in 0..=steps {
        let px = x0 + ((x1 - x0) * i + steps / 2) / steps;
        let py = y0 + ((y1 - y0) * i + steps / 2) / steps;
        put_pixel_bgra(buf, buf_w, buf_h, px, py, bgra);
        put_pixel_bgra(buf, buf_w, buf_h, px, py + 1, bgra);
    }
}

fn draw_checkmark_bgra(
    buf: &mut [u8],
    buf_w: usize,
    buf_h: usize,
    x: i32,
    cy: i32,
    bgra: [u8; 4],
) {
    draw_line_2px_bgra(buf, buf_w, buf_h, x + 1, cy, x + 4, cy + 3, bgra);
    draw_line_2px_bgra(buf, buf_w, buf_h, x + 4, cy + 3, x + 10, cy - 4, bgra);
}

fn draw_dropdown(d: &OpenMenuDropdown) {
    let w = d.popup_w as usize;
    let h = d.popup_h as usize;
    if w == 0 || h == 0 {
        return;
    }
    let mut pixels = vec![0u8; w * h * 4];
    fill_rect_bgra(&mut pixels, w, h, 0, 0, w as i32, h as i32, [0x2b, 0x2b, 0x2b, 0xff]);
    // Subtle 1px border #525252
    fill_rect_bgra(&mut pixels, w, h, 0, 0, w as i32, 1, [0x52, 0x52, 0x52, 0xff]);
    fill_rect_bgra(
        &mut pixels,
        w,
        h,
        0,
        h as i32 - 1,
        w as i32,
        1,
        [0x52, 0x52, 0x52, 0xff],
    );
    fill_rect_bgra(&mut pixels, w, h, 0, 0, 1, h as i32, [0x52, 0x52, 0x52, 0xff]);
    fill_rect_bgra(
        &mut pixels,
        w,
        h,
        w as i32 - 1,
        0,
        1,
        h as i32,
        [0x52, 0x52, 0x52, 0xff],
    );

    for (idx, row) in d.rows.iter().enumerate() {
        if row.is_separator {
            let cy = (row.y_top + row.y_bottom) / 2;
            fill_rect_bgra(
                &mut pixels,
                w,
                h,
                12,
                cy,
                w as i32 - 24,
                1,
                [0x58, 0x58, 0x58, 0xff],
            );
            continue;
        }
        let is_hov = d.hovered_row == Some(idx) && row.enabled;
        if is_hov {
            fill_rect_bgra(
                &mut pixels,
                w,
                h,
                4,
                row.y_top + 1,
                w as i32 - 8,
                row.y_bottom - row.y_top - 2,
                [0xb3, 0x64, 0x2d, 0xff],
            );
        }
        let text_rgba = if !row.enabled {
            [0x7a, 0x7a, 0x7a, 0xff]
        } else {
            [0xf2, 0xf2, 0xf2, 0xff]
        };
        let baseline = row.y_top + 15;
        if row.checked {
            draw_checkmark_bgra(&mut pixels, w, h, 7, row.y_top + 11, text_rgba);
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

fn close_dropdowns_from(start_level: usize, notify_did_close: fn(usize)) {
    let (closed, owner_win_id) = {
        let mut g = ACTIVE_DROPDOWNS.lock().unwrap();
        if start_level >= g.len() {
            return;
        }
        let owner = g.first().map(|d| d.owner_win_id).unwrap_or(0);
        let drained: Vec<OpenMenuDropdown> = g.drain(start_level..).collect();
        (drained, owner)
    };
    for d in closed.into_iter().rev() {
        x11_backend::destroy_window(d.popup_win_id);
        notify_did_close(d.menu_ptr);
    }
    if start_level == 0 && owner_win_id != 0 {
        if let Some((w, _)) = x11_backend::window_content_size(owner_win_id) {
            draw_menubar_for_window(owner_win_id, w);
        }
    }
}

pub fn close_dropdown(notify_did_close: fn(usize)) {
    close_dropdowns_from(0, notify_did_close);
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
    let (sw, sh) = x11_backend::screen_dimensions();
    let (rx, ry) = x11_backend::get_window_root_pos(owner_win_id).unwrap_or((100, 100));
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
        popup_x: px,
        popup_y: py,
        popup_w,
        popup_h,
        hovered_row: None,
        rows,
    };
    *ACTIVE_DROPDOWNS.lock().unwrap() = vec![dd.clone()];
    x11_backend::show_window(popup_win_id);
    draw_dropdown(&dd);
    if let Some((w, _)) = x11_backend::window_content_size(owner_win_id) {
        draw_menubar_for_window(owner_win_id, w);
    }
}

pub fn has_active_dropdown() -> bool {
    !ACTIVE_DROPDOWNS.lock().unwrap().is_empty()
}

pub fn active_dropdown_win_id() -> Option<u64> {
    ACTIVE_DROPDOWNS.lock().unwrap().last().map(|d| d.popup_win_id)
}

pub fn open_context_menu(
    owner_nswin: usize,
    owner_win_id: u64,
    menu_ptr: usize,
    win_x: i32,
    win_y: i32,
    notify_will_open: fn(usize),
    notify_did_close: fn(usize),
) {
    close_dropdown(notify_did_close);
    if menu_ptr == 0 {
        return;
    }
    notify_will_open(menu_ptr);
    let (rows, popup_w, popup_h) = build_dropdown_rows_ex(menu_ptr, true);
    if rows.is_empty() {
        notify_did_close(menu_ptr);
        return;
    }
    let (sw, sh) = x11_backend::screen_dimensions();
    let (rx, ry) = x11_backend::get_window_root_pos(owner_win_id).unwrap_or((100, 100));
    let top_inset = x11_backend::window_top_inset(owner_win_id) as i32;
    let px = (rx + win_x).clamp(0, (sw as i32 - popup_w as i32).max(0));
    let py = (ry + top_inset + win_y).clamp(0, (sh as i32 - popup_h as i32).max(0));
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
        notify_did_close(menu_ptr);
        return;
    }
    let dd = OpenMenuDropdown {
        owner_nswin,
        owner_win_id,
        top_index: usize::MAX,
        menu_ptr,
        popup_win_id,
        popup_x: px,
        popup_y: py,
        popup_w,
        popup_h,
        hovered_row: None,
        rows,
    };
    *ACTIVE_DROPDOWNS.lock().unwrap() = vec![dd.clone()];
    x11_backend::show_window(popup_win_id);
    draw_dropdown(&dd);
}

fn open_submenu_for_level(
    parent_level: usize,
    parent: &OpenMenuDropdown,
    row: &DropdownRow,
    notify_will_open: fn(usize),
    notify_did_close: fn(usize),
) {
    if !row.enabled || row.submenu == 0 {
        return;
    }
    let already_open = {
        let g = ACTIVE_DROPDOWNS.lock().unwrap();
        g.get(parent_level + 1)
            .is_some_and(|child| child.menu_ptr == row.submenu)
    };
    if already_open {
        return;
    }
    close_dropdowns_from(parent_level + 1, notify_did_close);
    notify_will_open(row.submenu);
    let (rows, popup_w, popup_h) = build_dropdown_rows(row.submenu);
    if rows.is_empty() {
        notify_did_close(row.submenu);
        return;
    }
    let (sw, sh) = x11_backend::screen_dimensions();
    let right_x = parent.popup_x + parent.popup_w as i32 - 2;
    let raw_px = if right_x + popup_w as i32 > sw as i32 && parent.popup_x >= popup_w as i32 - 2 {
        parent.popup_x - popup_w as i32 + 2
    } else {
        right_x
    };
    let raw_py = parent.popup_y + row.y_top - 5;
    let px = raw_px.clamp(0, (sw as i32 - popup_w as i32).max(0));
    let py = raw_py.clamp(0, (sh as i32 - popup_h as i32).max(0));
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
        notify_did_close(row.submenu);
        return;
    }
    let dd = OpenMenuDropdown {
        owner_nswin: parent.owner_nswin,
        owner_win_id: parent.owner_win_id,
        top_index: parent.top_index,
        menu_ptr: row.submenu,
        popup_win_id,
        popup_x: px,
        popup_y: py,
        popup_w,
        popup_h,
        hovered_row: None,
        rows,
    };
    {
        let mut g = ACTIVE_DROPDOWNS.lock().unwrap();
        if g.len() > parent_level + 1 {
            g.truncate(parent_level + 1);
        }
        g.push(dd.clone());
    }
    x11_backend::show_window(popup_win_id);
    draw_dropdown(&dd);
}

pub fn handle_x11_event(
    ev: &x11_backend::X11Event,
    find_nswin: fn(u64) -> Option<usize>,
    notify_will_open: fn(usize),
    notify_did_close: fn(usize),
) -> MenuEventAction {
    let stack = ACTIVE_DROPDOWNS.lock().unwrap().clone();
    match ev {
        x11_backend::X11Event::Expose { win_id } => {
            if let Some(dd) = stack.iter().find(|d| d.popup_win_id == *win_id) {
                draw_dropdown(dd);
                return MenuEventAction::Consumed;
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
            if stack.iter().any(|d| d.popup_win_id == *win_id) {
                if *keysym == 0xff1b {
                    close_dropdown(notify_did_close);
                }
                return MenuEventAction::Consumed;
            }
            MenuEventAction::PassThrough
        }
        x11_backend::X11Event::KeyUp { win_id, .. } => {
            if stack.iter().any(|d| d.popup_win_id == *win_id) {
                MenuEventAction::Consumed
            } else {
                MenuEventAction::PassThrough
            }
        }
        x11_backend::X11Event::MouseMove { win_id, x, y, .. } => {
            if let Some(level) = stack.iter().position(|d| d.popup_win_id == *win_id) {
                let row_idx = stack[level]
                    .rows
                    .iter()
                    .position(|r| !r.is_separator && *y >= r.y_top && *y < r.y_bottom);
                if stack[level].hovered_row != row_idx {
                    let updated_dd = {
                        let mut g = ACTIVE_DROPDOWNS.lock().unwrap();
                        if let Some(cur) = g.get_mut(level) {
                            cur.hovered_row = row_idx;
                            Some(cur.clone())
                        } else {
                            None
                        }
                    };
                    if let Some(ref snap) = updated_dd {
                        draw_dropdown(snap);
                    }
                    if let Some(idx) = row_idx {
                        if let Some(row) = stack[level].rows.get(idx) {
                            if row.enabled && row.submenu != 0 {
                                open_submenu_for_level(
                                    level,
                                    &stack[level],
                                    row,
                                    notify_will_open,
                                    notify_did_close,
                                );
                            } else {
                                close_dropdowns_from(level + 1, notify_did_close);
                            }
                        }
                    } else {
                        close_dropdowns_from(level + 1, notify_did_close);
                    }
                }
                return MenuEventAction::Consumed;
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
                if let (Some(idx), Some(dd)) = (hit, stack.first()) {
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
            if let Some(level) = stack.iter().position(|d| d.popup_win_id == *win_id) {
                let clicked_row = stack[level]
                    .rows
                    .iter()
                    .find(|r| !r.is_separator && *y >= r.y_top && *y < r.y_bottom);
                if let Some(row) = clicked_row {
                    if row.enabled {
                        if row.submenu != 0 {
                            open_submenu_for_level(
                                level,
                                &stack[level],
                                row,
                                notify_will_open,
                                notify_did_close,
                            );
                        } else {
                            let item_ptr = row.item_ptr;
                            let target = row.target;
                            let action = row.action;
                            close_dropdown(notify_did_close);
                            return MenuEventAction::InvokeItem {
                                item_ptr,
                                target,
                                action,
                            };
                        }
                    }
                } else {
                    close_dropdown(notify_did_close);
                }
                return MenuEventAction::Consumed;
            }
            if has_menubar(*win_id) && *y < MENU_BAR_HEIGHT as i32 {
                let slots = compute_top_bar_items();
                if let Some(idx) = slots.iter().position(|s| *x >= s.x0 && *x < s.x1) {
                    if stack
                        .first()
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
                } else if !stack.is_empty() {
                    close_dropdown(notify_did_close);
                }
                return MenuEventAction::Consumed;
            }
            if !stack.is_empty() {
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
            if stack.iter().any(|d| d.popup_win_id == *win_id) {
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

    #[test]
    fn empty_placeholders_collapse_separators_and_submenu_precedence() {
        let menu = 0x9200_0001usize;
        let lead_sep = 0x9200_0010usize;
        let empty_item = 0x9200_0011usize;
        let first_item = 0x9200_0012usize;
        let mid_sep1 = 0x9200_0013usize;
        let mid_sep2 = 0x9200_0014usize;
        let sub_item = 0x9200_0015usize;
        let sub_menu = 0x9200_0020usize;
        let sub_child = 0x9200_0021usize;

        register_menu(menu, "File");
        register_menu(sub_menu, "Services");
        register_menu_item(lead_sep, true);
        init_menu_item(empty_item, "", 0, "");
        init_menu_item(first_item, "Restore", 0x1001, "r");
        register_menu_item(mid_sep1, true);
        register_menu_item(mid_sep2, true);
        init_menu_item(sub_item, "Services", 0x2002, "");
        set_item_submenu(sub_item, sub_menu);
        init_menu_item(sub_child, "Item", 0x3003, "");

        menu_insert_item(menu, lead_sep, None);
        menu_insert_item(menu, empty_item, None);
        menu_insert_item(menu, first_item, None);
        menu_insert_item(menu, mid_sep1, None);
        menu_insert_item(menu, mid_sep2, None);
        menu_insert_item(menu, sub_item, None);
        menu_insert_item(sub_menu, sub_child, None);

        let (rows, pw, ph) = build_dropdown_rows(menu);
        assert_eq!(rows.len(), 3);
        assert!(!rows[0].is_separator);
        assert_eq!(rows[0].title, "Restore");
        assert!(rows[1].is_separator);
        assert!(!rows[2].is_separator);
        assert_eq!(rows[2].title, "Services");
        assert_eq!(rows[2].submenu, sub_menu);
        assert_eq!(rows[2].action, 0x2002);
        assert!(pw >= 180 && ph >= 40);

        // Simulate clicking row[2] which has both submenu != 0 and action != 0:
        // must attempt opening submenu (Consumed) rather than returning InvokeItem.
        fn noop_hook(_: usize) {}
        fn no_nswin(_: u64) -> Option<usize> {
            None
        }
        static DROPDOWN_TEST_GUARD: Mutex<()> = Mutex::new(());
        let _guard = DROPDOWN_TEST_GUARD.lock().unwrap();

        let popup_win_id = 0x9999_0001u64;
        *ACTIVE_DROPDOWNS.lock().unwrap() = vec![OpenMenuDropdown {
            owner_nswin: 0,
            owner_win_id: 0,
            top_index: 0,
            menu_ptr: menu,
            popup_win_id,
            popup_x: 100,
            popup_y: 100,
            popup_w: pw,
            popup_h: ph,
            hovered_row: None,
            rows: rows.clone(),
        }];
        let ev = x11_backend::X11Event::MouseDown {
            win_id: popup_win_id,
            button: 1,
            x: 20,
            y: rows[2].y_top + 4,
            state: 0,
        };
        let res = handle_x11_event(&ev, no_nswin, noop_hook, noop_hook);
        assert_eq!(res, MenuEventAction::Consumed);
        close_dropdown(noop_hook);

        // Also verify hovering a submenu row opens child cascading submenu, and hovering a
        // non-submenu row closes the child while keeping the parent open.
        static LAST_WILL_OPEN: AtomicUsize = AtomicUsize::new(0);
        static LAST_DID_CLOSE: AtomicUsize = AtomicUsize::new(0);
        fn track_open(ptr: usize) {
            LAST_WILL_OPEN.store(ptr, Ordering::SeqCst);
        }
        fn track_close(ptr: usize) {
            LAST_DID_CLOSE.store(ptr, Ordering::SeqCst);
        }

        LAST_WILL_OPEN.store(0, Ordering::SeqCst);
        LAST_DID_CLOSE.store(0, Ordering::SeqCst);
        *ACTIVE_DROPDOWNS.lock().unwrap() = vec![OpenMenuDropdown {
            owner_nswin: 0,
            owner_win_id: 0,
            top_index: 0,
            menu_ptr: menu,
            popup_win_id,
            popup_x: 100,
            popup_y: 100,
            popup_w: pw,
            popup_h: ph,
            hovered_row: None,
            rows: rows.clone(),
        }];

        let hover_sub = x11_backend::X11Event::MouseMove {
            win_id: popup_win_id,
            x: 20,
            y: rows[2].y_top + 4,
            state: 0,
        };
        assert_eq!(
            handle_x11_event(&hover_sub, no_nswin, track_open, track_close),
            MenuEventAction::Consumed
        );
        assert_eq!(LAST_WILL_OPEN.load(Ordering::SeqCst), sub_menu);
        {
            let stack = ACTIVE_DROPDOWNS.lock().unwrap();
            assert_eq!(stack[0].hovered_row, Some(2));
        }

        let hover_regular = x11_backend::X11Event::MouseMove {
            win_id: popup_win_id,
            x: 20,
            y: rows[0].y_top + 4,
            state: 0,
        };
        assert_eq!(
            handle_x11_event(&hover_regular, no_nswin, track_open, track_close),
            MenuEventAction::Consumed
        );
        assert_eq!(LAST_DID_CLOSE.load(Ordering::SeqCst), sub_menu);
        {
            let stack = ACTIVE_DROPDOWNS.lock().unwrap();
            assert_eq!(stack.len(), 1);
            assert_eq!(stack[0].hovered_row, Some(0));
        }

        // Only remove fake popup entry (popup_win_id wasn't created via X11 backend).
        close_dropdowns_from(1, noop_hook);
        ACTIVE_DROPDOWNS.lock().unwrap().clear();
    }
}
