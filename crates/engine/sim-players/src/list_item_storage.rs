//! The item widgets the recent players and saved game file action lists
//! keep inside themselves.

const ITEMS: u32 = 0x8c;

/// The first item widget of `list`.
pub fn list_item_storage(list: u32) -> u32 {
    list.wrapping_add(ITEMS)
}
