//! In-window macOS `NSMenu` / `NSMenuItem` model and X11 menu bar + dropdown renderer.
//!
//! Because macOS apps render their application menu bar via `NSApplication.mainMenu` (`QCocoaMenuBar`)
//! rather than inside client Qt widget space, `macrun` reserves a `MENU_BAR_HEIGHT`-pixel strip at
//! the top of main application windows and draws/dispatches the guest `NSMenu` hierarchy there.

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

static MENUS: crate::StateMap<usize, NsMenuData> = crate::StateMap::new();
static MENU_ITEMS: crate::StateMap<usize, NsMenuItemData> = crate::StateMap::new();
static MAIN_MENU: AtomicUsize = AtomicUsize::new(0);
static MENUBAR_WIN_IDS: crate::StateSet<u64> = crate::StateSet::new();
static TOP_BAR_HOVER: Mutex<Option<(u64, usize)>> = Mutex::new(None);
static ACTIVE_DROPDOWNS: Mutex<Vec<OpenMenuDropdown>> = Mutex::new(Vec::new());

pub fn register_menu(menu_ptr: usize, title: &str) {
    if menu_ptr == 0 {
        return;
    }
    let mut g = MENUS.lock();
    let map = &mut *g;
    let entry = map.entry(menu_ptr).or_default();
    if !title.is_empty() {
        entry.title = title.to_string();
    }
}

pub fn register_menu_item(item_ptr: usize, is_separator: bool) {
    if item_ptr == 0 {
        return;
    }
    let mut g = MENU_ITEMS.lock();
    let map = &mut *g;
    let entry = map.entry(item_ptr).or_default();
    if is_separator {
        entry.is_separator = true;
        entry.enabled = false;
    }
}

pub fn is_menu(ptr: usize) -> bool {
    ptr != 0
        && MENUS.with(|m| m.contains_key(&ptr))
}

pub fn is_menu_item(ptr: usize) -> bool {
    ptr != 0
        && MENU_ITEMS.with(|m| m.contains_key(&ptr))
}

pub fn init_menu_item(item_ptr: usize, title: &str, action: usize, key_equiv: &str) {
    if item_ptr == 0 {
        return;
    }
    let mut g = MENU_ITEMS.lock();
    let map = &mut *g;
    let entry = map.entry(item_ptr).or_default();
    entry.title = title.to_string();
    entry.action = action;
    entry.key_equivalent = key_equiv.to_string();
    entry.is_separator = false;
    entry.enabled = true;
}

pub fn set_menu_title(menu_ptr: usize, title: &str) {
    let mut g = MENUS.lock();
    let map = &mut *g;
    map.entry(menu_ptr).or_default().title = title.to_string();
}

pub fn menu_title(menu_ptr: usize) -> String {
    MENUS.lock().get(&menu_ptr)
        .map(|d| d.title.clone())
        .unwrap_or_default()
}

pub fn set_menu_delegate(menu_ptr: usize, delegate: usize) {
    let mut g = MENUS.lock();
    let map = &mut *g;
    map.entry(menu_ptr).or_default().delegate = delegate;
}

pub fn menu_delegate(menu_ptr: usize) -> usize {
    MENUS.lock().get(&menu_ptr)
        .map(|d| d.delegate)
        .unwrap_or(0)
}

pub fn set_menu_autoenables_items(menu_ptr: usize, auto_enable: bool) {
    let mut g = MENUS.lock();
    let map = &mut *g;
    map.entry(menu_ptr).or_default().autoenables_items = auto_enable;
}

pub fn menu_autoenables_items(menu_ptr: usize) -> bool {
    MENUS.lock().get(&menu_ptr)
        .map(|d| d.autoenables_items)
        .unwrap_or(true)
}

pub fn menu_supermenu(menu_ptr: usize) -> usize {
    MENUS.lock().get(&menu_ptr)
        .map(|d| d.supermenu)
        .unwrap_or(0)
}

pub fn menu_insert_item(menu_ptr: usize, item_ptr: usize, index: Option<usize>) {
    if menu_ptr == 0 || item_ptr == 0 {
        return;
    }
    {
        let mut mg = MENUS.lock();
        let mmap = &mut *mg;
        let menu = mmap.entry(menu_ptr).or_default();
        if let Some(old_pos) = menu.items.iter().position(|&x| x == item_ptr) {
            menu.items.remove(old_pos);
        }
        let pos = index.unwrap_or(menu.items.len()).min(menu.items.len());
        menu.items.insert(pos, item_ptr);
    }
    let sub = {
        let mut ig = MENU_ITEMS.lock();
        let imap = &mut *ig;
        let item = imap.entry(item_ptr).or_default();
        item.parent_menu = menu_ptr;
        item.submenu
    };
    if sub != 0 {
        let mut mg = MENUS.lock();
        let mmap = &mut *mg;
        mmap.entry(sub).or_default().supermenu = menu_ptr;
    }
}

pub fn menu_remove_item(menu_ptr: usize, item_ptr: usize) {
    {
        let mut mg = MENUS.lock();
        if let Some(menu) = mg.get_mut(&menu_ptr) {
            menu.items.retain(|&x| x != item_ptr);
        }
    }
    let sub = {
        let mut ig = MENU_ITEMS.lock();
        if let Some(item) = ig.get_mut(&item_ptr) {
            if item.parent_menu == menu_ptr {
                item.parent_menu = 0;
            }
            item.submenu
        } else {
            0
        }
    };
    if sub != 0 {
        let mut mg = MENUS.lock();
        if let Some(sub_menu) = mg.get_mut(&sub) {
            if sub_menu.supermenu == menu_ptr {
                sub_menu.supermenu = 0;
            }
        }
    }
}

pub fn menu_remove_item_at_index(menu_ptr: usize, index: usize) {
    let removed = {
        let mut mg = MENUS.lock();
        mg.get_mut(&menu_ptr)
            .and_then(|menu| {
                if index < menu.items.len() {
                    Some(menu.items.remove(index))
                } else {
                    None
                }
            })
    };
    if let Some(item_ptr) = removed {
        let mut ig = MENU_ITEMS.lock();
        if let Some(item) = ig.get_mut(&item_ptr) {
            if item.parent_menu == menu_ptr {
                item.parent_menu = 0;
            }
        }
    }
}

pub fn menu_remove_all_items(menu_ptr: usize) {
    let old_items = {
        let mut mg = MENUS.lock();
        mg.get_mut(&menu_ptr)
            .map(|menu| core::mem::take(&mut menu.items))
            .unwrap_or_default()
    };
    let mut ig = MENU_ITEMS.lock();
    { let imap = &mut *ig;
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
    MENUS.lock().get(&menu_ptr)
        .map(|d| d.items.clone())
        .unwrap_or_default()
}

pub fn clone_menu_into(src_menu: usize, dst_menu: usize, mut alloc_item: impl FnMut() -> usize) {
    let (title, autoenables, src_items) = {
        let g = MENUS.lock();
        let Some(src) = g.get(&src_menu) else {
            return;
        };
        (src.title.clone(), src.autoenables_items, src.items.clone())
    };
    let item_copies: Vec<NsMenuItemData> = {
        let ig = MENU_ITEMS.lock();
        src_items
            .iter()
            .filter_map(|id| ig.get(id).cloned())
            .collect()
    };
    let mut dst_items = Vec::with_capacity(item_copies.len());
    {
        let mut ig = MENU_ITEMS.lock();
        let imap = &mut *ig;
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
    let mut mg = MENUS.lock();
    let mmap = &mut *mg;
    let entry = mmap.entry(dst_menu).or_default();
    entry.title = title;
    entry.autoenables_items = autoenables;
    entry.items = dst_items;
}

pub fn menu_number_of_items(menu_ptr: usize) -> usize {
    MENUS.lock().get(&menu_ptr)
        .map(|d| d.items.len())
        .unwrap_or(0)
}

pub fn menu_item_at_index(menu_ptr: usize, index: usize) -> usize {
    MENUS.lock().get(&menu_ptr)
        .and_then(|d| d.items.get(index).copied())
        .unwrap_or(0)
}

pub fn menu_index_of_item(menu_ptr: usize, item_ptr: usize) -> isize {
    MENUS.lock().get(&menu_ptr)
        .and_then(|d| d.items.iter().position(|&x| x == item_ptr))
        .map(|i| i as isize)
        .unwrap_or(-1)
}

pub fn menu_index_of_item_with_tag(menu_ptr: usize, tag: isize) -> isize {
    let items = menu_items(menu_ptr);
    let ig = MENU_ITEMS.lock();
    let imap = &*ig;
    for (idx, item_ptr) in items.into_iter().enumerate() {
        if imap.get(&item_ptr).is_some_and(|it| it.tag == tag) {
            return idx as isize;
        }
    }
    -1
}

pub fn menu_item_with_tag(menu_ptr: usize, tag: isize) -> usize {
    let items = menu_items(menu_ptr);
    let ig = MENU_ITEMS.lock();
    let imap = &*ig;
    for item_ptr in items {
        if imap.get(&item_ptr).is_some_and(|it| it.tag == tag) {
            return item_ptr;
        }
    }
    0
}

pub fn menu_item_with_title(menu_ptr: usize, title: &str) -> usize {
    let items = menu_items(menu_ptr);
    let ig = MENU_ITEMS.lock();
    let imap = &*ig;
    for item_ptr in items {
        if imap.get(&item_ptr).is_some_and(|it| it.title == title) {
            return item_ptr;
        }
    }
    0
}

pub fn menu_index_of_item_with_title(menu_ptr: usize, title: &str) -> isize {
    let items = menu_items(menu_ptr);
    let ig = MENU_ITEMS.lock();
    let imap = &*ig;
    for (idx, item_ptr) in items.into_iter().enumerate() {
        if imap.get(&item_ptr).is_some_and(|it| it.title == title) {
            return idx as isize;
        }
    }
    -1
}

pub fn menu_index_of_item_with_represented_object(menu_ptr: usize, obj: usize) -> isize {
    let items = menu_items(menu_ptr);
    let ig = MENU_ITEMS.lock();
    let imap = &*ig;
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
    let ig = MENU_ITEMS.lock();
    let imap = &*ig;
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
    let ig = MENU_ITEMS.lock();
    let imap = &*ig;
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
        let mut ig = MENU_ITEMS.lock();
        let imap = &mut *ig;
        let item = imap.entry(item_ptr).or_default();
        item.submenu = submenu_ptr;
        item.parent_menu
    };
    if submenu_ptr != 0 {
        let mut mg = MENUS.lock();
        let mmap = &mut *mg;
        mmap.entry(submenu_ptr).or_default().supermenu = parent;
    }
}

pub fn item_submenu(item_ptr: usize) -> usize {
    MENU_ITEMS.lock().get(&item_ptr)
        .map(|it| it.submenu)
        .unwrap_or(0)
}

pub fn item_parent_menu(item_ptr: usize) -> usize {
    MENU_ITEMS.lock().get(&item_ptr)
        .map(|it| it.parent_menu)
        .unwrap_or(0)
}

pub fn set_item_title(item_ptr: usize, title: &str) {
    let mut ig = MENU_ITEMS.lock();
    let imap = &mut *ig;
    imap.entry(item_ptr).or_default().title = title.to_string();
}

pub fn item_title(item_ptr: usize) -> String {
    MENU_ITEMS.lock().get(&item_ptr)
        .map(|it| it.title.clone())
        .unwrap_or_default()
}

pub fn set_item_target(item_ptr: usize, target: usize) {
    let mut ig = MENU_ITEMS.lock();
    ig
        .entry(item_ptr)
        .or_default()
        .target = target;
}

pub fn item_target(item_ptr: usize) -> usize {
    MENU_ITEMS.lock().get(&item_ptr)
        .map(|it| it.target)
        .unwrap_or(0)
}

pub fn set_item_action(item_ptr: usize, action: usize) {
    let mut ig = MENU_ITEMS.lock();
    ig
        .entry(item_ptr)
        .or_default()
        .action = action;
}

pub fn item_action(item_ptr: usize) -> usize {
    MENU_ITEMS.lock().get(&item_ptr)
        .map(|it| it.action)
        .unwrap_or(0)
}

pub fn set_item_tag(item_ptr: usize, tag: isize) {
    let mut ig = MENU_ITEMS.lock();
    ig
        .entry(item_ptr)
        .or_default()
        .tag = tag;
}

pub fn item_tag(item_ptr: usize) -> isize {
    MENU_ITEMS.lock().get(&item_ptr)
        .map(|it| it.tag)
        .unwrap_or(0)
}

pub fn set_item_enabled(item_ptr: usize, enabled: bool) {
    let mut ig = MENU_ITEMS.lock();
    ig
        .entry(item_ptr)
        .or_default()
        .enabled = enabled;
}

pub fn item_enabled(item_ptr: usize) -> bool {
    MENU_ITEMS.lock().get(&item_ptr)
        .map(|it| it.enabled)
        .unwrap_or(false)
}

pub fn set_item_hidden(item_ptr: usize, hidden: bool) {
    let mut ig = MENU_ITEMS.lock();
    ig
        .entry(item_ptr)
        .or_default()
        .hidden = hidden;
}

pub fn item_hidden(item_ptr: usize) -> bool {
    MENU_ITEMS.lock().get(&item_ptr)
        .map(|it| it.hidden)
        .unwrap_or(false)
}

pub fn set_item_state(item_ptr: usize, state: isize) {
    let mut ig = MENU_ITEMS.lock();
    ig
        .entry(item_ptr)
        .or_default()
        .state = state;
}

pub fn item_state(item_ptr: usize) -> isize {
    MENU_ITEMS.lock().get(&item_ptr)
        .map(|it| it.state)
        .unwrap_or(0)
}

pub fn item_is_separator(item_ptr: usize) -> bool {
    MENU_ITEMS.lock().get(&item_ptr)
        .is_some_and(|it| it.is_separator)
}

pub fn set_item_key_equivalent(item_ptr: usize, key: &str) {
    let mut ig = MENU_ITEMS.lock();
    ig
        .entry(item_ptr)
        .or_default()
        .key_equivalent = key.to_string();
}

pub fn item_key_equivalent(item_ptr: usize) -> String {
    MENU_ITEMS.lock().get(&item_ptr)
        .map(|it| it.key_equivalent.clone())
        .unwrap_or_default()
}

pub fn set_item_key_modifier_mask(item_ptr: usize, mask: usize) {
    let mut ig = MENU_ITEMS.lock();
    ig
        .entry(item_ptr)
        .or_default()
        .key_equiv_modifiers = mask;
}

pub fn item_key_modifier_mask(item_ptr: usize) -> usize {
    MENU_ITEMS.lock().get(&item_ptr)
        .map(|it| it.key_equiv_modifiers)
        .unwrap_or(0)
}

pub fn set_item_represented_object(item_ptr: usize, obj: usize) {
    let mut ig = MENU_ITEMS.lock();
    ig
        .entry(item_ptr)
        .or_default()
        .represented_object = obj;
}

pub fn item_represented_object(item_ptr: usize) -> usize {
    MENU_ITEMS.lock().get(&item_ptr)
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
        MENUBAR_WIN_IDS.lock()
            .insert(win_id);
    }
}

pub fn unmark_window_menubar(win_id: u64) {
    { let mut s = MENUBAR_WIN_IDS.lock();
        s.remove(&win_id);
    }
}

pub fn has_menubar(win_id: u64) -> bool {
    win_id != 0
        && MENUBAR_WIN_IDS.with(|s| s.contains(&win_id))
}


mod render;
mod input;

#[cfg(test)]
mod tests;

pub(crate) use render::*;
pub(crate) use input::*;
