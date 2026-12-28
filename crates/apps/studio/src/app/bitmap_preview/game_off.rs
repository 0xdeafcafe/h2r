//! What wears the picture as the game's own renderer draws it, in the
//! browser: it does not. There the renderer has the pictures of the disc
//! alone, not one that is being painted, so the page and its cards are drawn
//! plainly, by the desktop's own plain drawing.

use super::ways::Sight;
use super::{App, Worn};
use crate::app::in_hands::seen::Way;
use crate::app::object_picture::{Shot, Stood};

#[cfg_attr(test, heard_macro::heard)]
impl App {
    pub(crate) fn bitmap_in_game(&mut self, _: [u32; 2], _: Option<f64>) -> Result<(Vec<Stood>, Shot), String> {
        Err("Painted pictures are drawn plainly in the browser".to_owned())
    }

    pub(crate) fn bitmap_way_in_game(&self, _: &Sight, _: Way, _: [u32; 2], _: Option<f64>) -> Option<(Vec<Stood>, Shot)> {
        None
    }

    pub(crate) fn bitmap_worn_in_game(&self, _: &Worn, _: [u32; 2], _: Option<f64>) -> Option<(Vec<Stood>, Shot)> {
        None
    }
}
