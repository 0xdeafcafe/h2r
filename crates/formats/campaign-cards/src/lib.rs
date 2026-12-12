//! The campaign pictures and multiplayer slots in mainmenu.map
//! (docs/games/h1-runtime/campaign-picker.md, "Pictures").
//!
//! The caller supplies the map and the decoded pictures. Each new bitmap
//! uses the dimensions and frame pixels of the map's own [`TEMPLATE`].
//! [`rewrite_mainmenu`] builds both lists in one pass and returns the map
//! together with the card datums for the level select.

use std::collections::BTreeMap;
use std::io::Cursor;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use map::build::TagSet;
use map::{FourCC, Map, TagId};
use tags::rgba_bitmap::{self, Template};

pub mod map_list;

/// The map the level select lives in, as the VFS names it.
pub const MAINMENU: &str = "maps\\mainmenu.map";
/// The retail level picture the cards are shaped like.
pub const TEMPLATE: &str = "ui\\code_global_bitmaps\\campaign0";
pub use content::names::CARDS_DIR;

/// Card datums in the rewritten mainmenu, by level map name (lower case).
pub type Table = Arc<Mutex<BTreeMap<String, u32>>>;

/// One level's card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Card {
    /// The level's map name, lower case.
    pub map: String,
    /// The tag's name in mainmenu.
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The tag name of `key`'s card for `map`.
pub fn tag_name(key: &str, map: &str) -> String {
    format!("ui\\code_global_bitmaps\\{key}_{map}").to_ascii_lowercase()
}

/// `rgba` (`sw` x `sh`) scaled to cover `dw` x `dh`: the smaller scale
/// that fills both, centred, the overflow cropped; bilinear.
pub fn cover(sw: u32, sh: u32, rgba: &[u8], dw: u32, dh: u32) -> Vec<u8> {
    let scale = (dw as f32 / sw as f32).max(dh as f32 / sh as f32);
    let (ox, oy) = (
        (sw as f32 - dw as f32 / scale) / 2.0,
        (sh as f32 - dh as f32 / scale) / 2.0,
    );
    let px = |x: i64, y: i64, c: usize| {
        let x = x.clamp(0, i64::from(sw) - 1) as usize;
        let y = y.clamp(0, i64::from(sh) - 1) as usize;
        f32::from(rgba[(y * sw as usize + x) * 4 + c])
    };
    let mut out = Vec::with_capacity((dw * dh * 4) as usize);
    for y in 0..dh {
        let fy = oy + (y as f32 + 0.5) / scale - 0.5;
        let (y0, ty) = (fy.floor() as i64, fy - fy.floor());
        for x in 0..dw {
            let fx = ox + (x as f32 + 0.5) / scale - 0.5;
            let (x0, tx) = (fx.floor() as i64, fx - fx.floor());
            for c in 0..4 {
                let top = px(x0, y0, c) * (1.0 - tx) + px(x0 + 1, y0, c) * tx;
                let bottom = px(x0, y0 + 1, c) * (1.0 - tx) + px(x0 + 1, y0 + 1, c) * tx;
                out.push((top * (1.0 - ty) + bottom * ty).round() as u8);
            }
        }
    }
    out
}

/// Whether `template`'s pixels (RGBA) carry the level pictures' frame:
/// every retail picture (`campaign0` to `campaign14`, V) is 220x207 with a
/// one-pixel opaque border (alpha 255, a pale blue), a bottom-right corner
/// cut off on the diagonal (alpha 0 past it, 136 pixels), and the picture
/// inside at alpha 191, so the screen shows it a quarter see-through. The
/// screen draws no frame of its own: the bitmap is the frame. A template
/// is taken as a frame when it has opaque pixels and more part
/// see-through ones than those (retail: 834 and 44,570), so a plain
/// picture is never stamped over a card.
pub fn has_frame(template: &[u8]) -> bool {
    let (mut inside, mut border) = (0usize, 0usize);
    for p in template.chunks_exact(4) {
        match p[3] {
            255 => border += 1,
            0 => {}
            _ => inside += 1,
        }
    }
    border > 0 && inside > border
}

/// `card` (RGBA, the template's size) in the frame of `template`, pixel by
/// pixel from the template's alpha: opaque, the template's own pixel (the
/// border); clear, clear (the cut corner); anything else, the card's
/// colour at the template's alpha (the see-through inside). Only the
/// user's disc's pixels go in: nothing of the frame is kept here.
pub fn framed(card: &[u8], template: &[u8]) -> Vec<u8> {
    card.chunks_exact(4)
        .zip(template.chunks_exact(4))
        .flat_map(|(c, t)| match t[3] {
            255 => [t[0], t[1], t[2], 255],
            0 => [0; 4],
            a => [c[0], c[1], c[2], a],
        })
        .collect()
}

/// What [`add_cards`] made.
#[derive(Debug)]
pub struct Added {
    pub map: Vec<u8>,
    /// Each card's datum by map name.
    pub table: BTreeMap<String, u32>,
    /// Whether the cards took [`TEMPLATE`]'s frame ([`framed`]); when its
    /// pixels can't be read or hold none, the cards go in plain.
    pub framed: bool,
    /// The multiplayer list's length after the rewrite ([`map_list::grow`]);
    /// 0 when it was not asked to grow.
    pub slots: usize,
}

/// `mainmenu` with one new `bitm` per card, shaped like [`TEMPLATE`] and
/// in its frame.
pub fn add_cards(mainmenu: &[u8], cards: &[Card]) -> Result<Added> {
    rewrite_mainmenu(mainmenu, cards, 0)
}

/// [`add_cards`], and the multiplayer map list grown to `slots` slots
/// ([`map_list::grow`]; 0, or a list that long already, leaves it). The
/// cards and the slots' pictures go in the same build.
pub fn rewrite_mainmenu(mainmenu: &[u8], cards: &[Card], slots: usize) -> Result<Added> {
    let mut map = Map::from_reader(Cursor::new(mainmenu))?;
    let template_id = map
        .tags()
        .iter()
        .find(|t| t.group == FourCC(*b"bitm") && t.name.as_deref() == Some(TEMPLATE))
        .map(|t| t.id)
        .with_context(|| format!("no {TEMPLATE}"))?;
    let template = Template::read(&mut map, template_id)?;
    let (w, h) = template.size();
    let frame = template
        .rgba(&mut map)
        .ok()
        .filter(|px| px.len() == usize::from(w) * usize::from(h) * 4 && has_frame(px));
    let mut set = TagSet::from_map(&mut map)?;
    // The new bitmaps need room in the index.
    let pinned = set
        .pinned
        .as_mut()
        .context("a decomposed map has its image")?;
    pinned.clear_index_tail();
    pinned.index_entries_end = pinned.index.len() as u32;
    // Retail mainmenu is the largest of its type, which is all the
    // builder's tag-memory bound knows (map-format.md: `+0x1c`'s bound is
    // empirical; no loader constant limits it, the arena does, and it
    // holds a campaign map's 0xc24000). The cards add a few kilobytes
    // (the disc test bounds it); each slot of the list adds 0xc64 bytes
    // and a picture's tag, at most `content::map_list::MAX_SLOTS` of them.
    set.check_tag_memory = false;
    let mut table = BTreeMap::new();
    for c in cards {
        let mut rgba = cover(c.width, c.height, &c.rgba, u32::from(w), u32::from(h));
        if let Some(f) = &frame {
            rgba = framed(&rgba, f);
        }
        let id: TagId = rgba_bitmap::install(&mut set, &template, &c.name, w, h, &rgba)
            .with_context(|| c.name.clone())?;
        table.insert(c.map.clone(), id.0);
    }
    let slots = if slots == 0 {
        0
    } else {
        map_list::grow(&mut set, &template, w, h, slots).context("growing the map list")?
    };
    let (map, _) = set.build()?;
    Ok(Added {
        map,
        table,
        framed: frame.is_some(),
        slots,
    })
}

#[cfg(test)]
mod tests;
