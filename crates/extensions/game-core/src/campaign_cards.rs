//! Our campaigns' level pictures in the level select
//! (docs/games/h1-runtime/campaign-picker.md, "Pictures").
//!
//! The level select draws each level's picture from its record in the
//! globals' level list (`campaign_list::UI_LEVEL_PICTURE`, a `bitm`
//! reference). Retail's are mainmenu's `ui\code_global_bitmaps\campaign0`
//! to `campaign19`, one per list slot (15 used, the last 5 the free slots'
//! own). A converted level's card is its game's own menu picture, kept by the
//! import beside the level (`level_store::MENU_PICTURE`, `h1_convert::ui`),
//! else a rendered card (`<data>/campaigns/<key>/cards/<map>.png`, [`read_cards`]). The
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
//! map and its table together across boots, keyed by the compiler sources, the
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

use anyhow::{Context, Result, bail};
use map::{FourCC, Map};
use tags::rgba_bitmap::Template;

pub use ::campaign_cards::*;
pub mod picker;

use hostfs::PathExt;

use crate::hires;

/// A card file: an 8-bit RGBA or RGB PNG.
pub fn read_png(path: &Path) -> Result<(u32, u32, Vec<u8>)> {
    let d = png::Decoder::new(BufReader::new(hostfs::File::open(path)?));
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
        // The level's own game's menu picture, kept by the import beside
        // the level (`level_store::MENU_PICTURE`), wins; then an authored
        // or rendered campaign card; then the level's other pictures (a
        // rendered `preview.png`, a Halo 3 disc's JPEG).
        let game_dir = level_store::key::Game::from_dir(key).map(|g| content::store::tags_root(data_root).join(g.dir()));
        let menu = game_dir.as_ref().is_some_and(|d| level_store::level_dir(d, &map).join(level_store::MENU_PICTURE).fs_is_file());
        let (path, image) = if !menu && path.fs_is_file() {
            let image = read_png(&path);
            (path, image)
        } else {
            let Some(game_dir) = game_dir else { continue };
            let Some(path) = level_store::preview_path(&game_dir, &map) else { continue };
            let image = hostfs::read(&path).map_err(anyhow::Error::from).and_then(|bytes| {
                content::map_list::decode_image(&bytes)
                    .map(|(w, h, rgba)| (w as u32, h as u32, rgba))
                    .map_err(anyhow::Error::msg)
            });
            (path, image)
        };
        match image {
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
