//! Geometry of the detailed rows, their toolbar opener, and menu tiles.

use super::{size, space};

pub(crate) const MENU_ROW_H: f32 = 44.0;
pub(crate) const MENU_ROW_H_BARE: f32 = size::MENU_ROW;
pub(crate) const MENU_PAD_X: f32 = space::WORD;
pub(crate) const MENU_ICON_COL: f32 = 28.0;
pub(crate) const MENU_ICON_SIZE: f32 = size::ICON;
pub(crate) const MENU_GAP: f32 = 24.0;
pub(crate) const MENU_RULE_H: f32 = 11.0;
pub(crate) const MENU_MAX_W: f32 = 420.0;
pub(crate) const MENU_MIN_ROW_W: f32 = 240.0;

pub(crate) const MENU_MARK: f32 = 12.0;
pub(crate) const MENU_ARROW_SIZE: f32 = 14.0;
pub(crate) const MENU_ARROW_ROOM: f32 = 18.0;
pub(crate) const MENU_SUBMENU_ROOM: f32 = 10.0;

pub(crate) const MENU_SWITCH_W: f32 = 28.0;
pub(crate) const MENU_SWITCH_H: f32 = 16.0;
pub(crate) const SWITCH_INSET: f32 = 3.0;

pub(crate) const MENU_TILE_W: f32 = 104.0;
pub(crate) const MENU_TILE_H: f32 = 76.0;
pub(crate) const MENU_TILE_GAP: f32 = space::WORD;
pub(crate) const MENU_TILE_ICON: f32 = size::TOOL;
pub(crate) const MENU_TILE_INSET: f32 = 12.0;
