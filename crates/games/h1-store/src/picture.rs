//! A level's picture as a bitmap tag of the store, so the map built from the
//! level carries it (docs/games/h3/level-info.md, "The picture in the map").
//!
//! The picture is Halo 2's `bitm` layout: one linear A8R8G8B8 image of
//! [`TEXTURE`] x [`TEXTURE`] (`map::flat_bitmap`) with the [`WIDTH`] x
//! [`HEIGHT`] picture in its top-left corner, and one sprite whose bounds
//! name that corner. The key is [`key`]; nothing in a scenario names it, so
//! a build adds it as a root of its own (`workspace::level_sandbox`).

use std::path::Path;

use map::FourCC;
use map::converted::SELF_ID;
use map::flat_bitmap::{FlatBitmap, Sequence, Sprite};
use tags::repo::{TagKey, TagRepo};

use crate::bridge::{Built, Refs};
use crate::key::Game;
use crate::{Error, Result};

/// The picture's width: the map list's preview size.
pub const WIDTH: usize = 220;
/// The picture's height.
pub const HEIGHT: usize = 207;
/// The bitmap's side: the next power of two over the picture.
pub const TEXTURE: usize = 256;

/// The key of level `stem`'s picture in `game`'s store: `<prefix>level_pictures\<stem>`.
pub fn key(game: Game, stem: &str) -> TagKey {
    TagKey::new(
        FourCC(*b"bitm"),
        format!("{}level_pictures\\{}", game.prefix(), stem.to_ascii_lowercase()),
    )
}

/// The picture of level `stem` as a stored tag: `rgba` is [`WIDTH`] x
/// [`HEIGHT`] pixels, R, G, B, A each, rows tight.
pub fn built(game: Game, stem: &str, rgba: &[u8]) -> Result<Built> {
    let key = key(game, stem);
    if rgba.len() != WIDTH * HEIGHT * 4 {
        return Err(Error::Unsupported {
            key,
            what: format!("a picture of {} bytes, not {WIDTH}x{HEIGHT} RGBA", rgba.len()),
        });
    }
    let mut pixels = vec![0u8; TEXTURE * TEXTURE * 4];
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let (from, to) = ((y * WIDTH + x) * 4, (y * TEXTURE + x) * 4);
            pixels[to..to + 4].copy_from_slice(&[rgba[from + 2], rgba[from + 1], rgba[from], rgba[from + 3]]);
        }
    }
    let bitmap = FlatBitmap {
        kind: 4,
        size: (TEXTURE as u16, TEXTURE as u16),
        sequences: vec![Sequence {
            name: "picture".into(),
            first_image: 0,
            image_count: 1,
            sprites: vec![Sprite {
                image: 0,
                bounds: [0.0, WIDTH as f32 / TEXTURE as f32, 0.0, HEIGHT as f32 / TEXTURE as f32],
                registration: [0.0, 0.0],
            }],
        }],
        pixels,
    };
    let c = bitmap.convert().map_err(|e| Error::Unsupported {
        key: key.clone(),
        what: e.to_string(),
    })?;
    Built::new_in(game, key, &c.root, &c.raw, Some(SELF_ID), &Refs::new(), None)
}

/// The picture of level `stem` the store at `root` (the tags root) holds,
/// as [`WIDTH`] x [`HEIGHT`] RGBA; `None` when it holds none or it does not
/// read.
pub fn read(root: &Path, game: Game, stem: &str) -> Option<Vec<u8>> {
    let repo = TagRepo::open(root).ok()?;
    let file = repo.file(&key(game, stem)).ok()??;
    let tag = tags::repo::format::decode(&file).ok()?;
    let raw = tag.tree()?.raws.first()?;
    let hash: String = raw.hash.iter().map(|b| format!("{b:02x}")).collect();
    let bytes = repo.raw_by_hash(&hash).ok()?;
    if bytes.len() < TEXTURE * TEXTURE * 4 {
        return None;
    }
    let mut out = Vec::with_capacity(WIDTH * HEIGHT * 4);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let at = (y * TEXTURE + x) * 4;
            out.extend_from_slice(&[bytes[at + 2], bytes[at + 1], bytes[at], bytes[at + 3]]);
        }
    }
    Some(out)
}
