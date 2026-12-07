//! Our campaigns' level pictures in the level select
//! (docs/games/h1-runtime/campaign-picker.md, "Pictures").
//!
//! The level select draws each level's picture from its record in the
//! globals' level list (`campaign_list::UI_LEVEL_PICTURE`, a `bitm`
//! reference). Retail's are mainmenu's `ui\code_global_bitmaps\campaign0`
//! to `campaign19`, one per list slot (15 used, the last 5 the free slots'
//! own). A converted level's card is Halo 1's own picture (written at import
//! as `<data>/campaigns/<key>/cards/<map>.png`, `h1_convert::ui`). The
//! campaign picker supplies one additional card per game with art ([`picker`]).
//!
//! The VFS serves mainmenu with the cards as new tags ([`add_cards`], which
//! the `campaign-cards` kit of the game's one rewrite runs,
//! `workspace::kits`): the disc's map decomposed (`TagSet::from_map`, every tag where it was),
//! the index given room for more (and the tag-memory bound, which retail
//! mainmenu already meets, lifted for a few kilobytes), one `bitm` per
//! card shaped like
//! `campaign0` ([`TEMPLATE`]; `tags::rgba_bitmap`), scaled to cover its
//! 220x207, put in the template's frame ([`framed`]: retail's frame is in
//! each picture's pixels, not drawn by the screen), and the map built
//! again. The rewrite's cache (`<data>/packages/cache`) keeps the rewritten
//! map and its table together across boots, keyed by [`SOURCE_HASH`], the
//! disc's mainmenu and the cards. The free slots' bitmaps are left alone.
//! The same build grows the multiplayer map list ([`rewrite_mainmenu`],
//! [`map_list`]): with no cards, the rewrite still runs for it
//! (`workspace::KitInputs::map_slots`).
//! Each card's datum goes into a table the level lists read
//! (`campaigns::extend`). Each card is also kept at 4x (880x828, the frame
//! upscaled to match) in [`crate::hires`] under that datum, for the native
//! menu overlay to draw ([`register_large`]). The rebuilt map's checksum is the builder's; the
//! cache copy's compare at `0x214616` (the header checksum's one reader,
//! `0x214618`) passes.

use std::collections::BTreeMap;
use std::io::{BufReader, Cursor};
use std::path::Path;
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result, bail};
use map::build::TagSet;
use map::{FourCC, Map, TagId};
use tags::rgba_bitmap::{self, Template};

pub mod map_list;
pub mod picker;

use crate::hires;

/// FNV-1a over this module, the map writer and the tag encoders it calls
/// (`build.rs`): a cached mainmenu with the cards is built again whenever
/// one of them changes.
pub const SOURCE_HASH: &str = env!("CAMPAIGN_CARDS_SOURCE_HASH");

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

/// A card file: an 8-bit RGBA or RGB PNG.
pub fn read_png(path: &Path) -> Result<(u32, u32, Vec<u8>)> {
    let d = png::Decoder::new(BufReader::new(std::fs::File::open(path)?));
    let mut r = d.read_info()?;
    let mut buf = vec![0; r.output_buffer_size().context("png size")?];
    let info = r.next_frame(&mut buf)?;
    let rgba = match (info.color_type, info.bit_depth) {
        (png::ColorType::Rgba, png::BitDepth::Eight) => buf[..info.buffer_size()].to_vec(),
        (png::ColorType::Rgb, png::BitDepth::Eight) => buf[..info.buffer_size()]
            .chunks(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        (t, d) => bail!("{t:?} {d:?} png"),
    };
    Ok((info.width, info.height, rgba))
}

/// The cards of `levels` (key, map) found under `data_root`; a level
/// without one keeps the picture `campaigns::extend` gives it. Says what
/// it skipped.
pub fn read_cards(data_root: &Path, levels: &[(String, String)]) -> Vec<Card> {
    let mut out = Vec::new();
    for (key, map) in levels {
        let map = map.to_ascii_lowercase();
        let path = data_root
            .join("campaigns")
            .join(key)
            .join(CARDS_DIR)
            .join(format!("{map}.png"));
        if !path.is_file() {
            continue;
        }
        match read_png(&path) {
            Ok((width, height, rgba)) if width > 0 && height > 0 => out.push(Card {
                name: tag_name(key, &map),
                map,
                width,
                height,
                rgba,
            }),
            Ok(_) => logging::warn!(target: "campaigns", "{}: an empty card; skipped", path.display()),
            Err(e) => logging::warn!(target: "campaigns", "{}: {e:#}; skipped", path.display()),
        }
    }
    out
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
    // The index takes more tags (h1_assets::sounds::convert::make_index_room).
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

/// `rgba` (`w` x `h`) with every pixel repeated `k` x `k` times.
pub fn upscale(rgba: &[u8], w: u32, h: u32, k: u32) -> Vec<u8> {
    let (w, h, k) = (w as usize, h as usize, k as usize);
    let mut out = Vec::with_capacity(w * h * k * k * 4);
    for y in 0..h * k {
        for x in 0..w * k {
            let at = ((y / k) * w + x / k) * 4;
            out.extend_from_slice(&rgba[at..at + 4]);
        }
    }
    out
}

/// Each card of `cards` the table has a datum for, at [`hires::SCALE`]
/// times the template's size, registered as the datum's substitute
/// ([`hires`]; the overlay draws it in place of the 220x207): covered to
/// 4x, in the template's frame upscaled by pixel repetition, so the cut
/// and the border line up with the 1x frame at every fourth pixel.
/// `mainmenu` is the served map (the original or the rewritten: the
/// template is the same in both); `table` is [`Added::table`] or its
/// cached copy. Returns how many it registered.
pub fn register_large(
    mainmenu: &[u8],
    cards: &[Card],
    table: &BTreeMap<String, u32>,
) -> Result<usize> {
    let mut map = Map::from_reader(Cursor::new(mainmenu))?;
    let template_id = map
        .tags()
        .iter()
        .find(|t| t.group == FourCC(*b"bitm") && t.name.as_deref() == Some(TEMPLATE))
        .map(|t| t.id)
        .with_context(|| format!("no {TEMPLATE}"))?;
    let template = Template::read(&mut map, template_id)?;
    let (w, h) = template.size();
    let (w, h) = (u32::from(w), u32::from(h));
    let frame = template
        .rgba(&mut map)
        .ok()
        .filter(|px| px.len() == (w * h * 4) as usize && has_frame(px))
        .map(|px| upscale(&px, w, h, hires::SCALE));
    let (lw, lh) = (w * hires::SCALE, h * hires::SCALE);
    let mut n = 0;
    for c in cards {
        let Some(&datum) = table.get(&c.map) else { continue };
        let mut rgba = cover(c.width, c.height, &c.rgba, lw, lh);
        if let Some(f) = &frame {
            rgba = framed(&rgba, f);
        }
        hires::register(
            datum,
            hires::Picture { width: lw, height: lh, rgba: rgba.into() },
        );
        n += 1;
    }
    Ok(n)
}

#[cfg(test)]
#[path = "campaign_cards_tests.rs"]
mod tests;
