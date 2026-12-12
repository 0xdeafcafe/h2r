//! A level picture stored as the first raw resource of a bitmap tag.
use std::path::Path;

use map::FourCC;
use tags::repo::{TagKey, TagRepo};

use crate::key::Game;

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

/// The picture of level `stem` the store at `root` (the tags root) holds,
/// as [`WIDTH`] x [`HEIGHT`] RGBA; `None` when it holds none or it does not
/// read.
pub fn read(root: &Path, game: Game, stem: &str) -> Option<Vec<u8>> {
    let repo = TagRepo::open(root).ok()?;
    let file = repo.file(&key(game, stem)).ok()??;
    let tag = tags::repo::format::decode(&file).ok()?;
    let raw = tag.tree()?.raws.first()?;
    let bytes = repo.raw_by_hash(&raw.hex()).ok()?;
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
