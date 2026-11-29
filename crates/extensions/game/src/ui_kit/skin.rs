//! List skins as data (docs/game/adding-ui.md, "Scroll arrows").
//!
//! A list draws its scroll arrows at its skin's offsets (`skin +0xc`,
//! `+0x10`; `0x24bda2`), so a list that wants them elsewhere uses a skin
//! whose offsets put them there. A skin of ours is a file under
//! `content/ui/skins/` ([`DIR`]) that the package's `skin` item builds:
//! a copy of a skin of the map (`from`) with its arrows moved, added to
//! the shared UI globals' skins (`wigl +0x138`) after the map's own.
//!
//! ```yaml
//! name: 'ui\list_skins\ours\wide_arrows'
//! from: 'ui\list_skins\default\default'
//! arrows:
//!   up: [224, 46]
//!   down: [224, -272]
//! ```
//!
//! `name` is the new tag's path, `from` the skin it copies, and the
//! arrows are top-left offsets from the list's animated left and top, in
//! UI units. The skin's index is the map's skin count when the item is
//! built, so a `set_list_skin` edit names it by number: the first skin
//! the package adds is the map's own count, the next that plus one. The
//! file names its index (`index`) when it must be a given one, and the
//! build stops, naming the number it would have, when the map differs.
//! Nothing of the disc is in a file: numbers we chose and names of our
//! own.

use map::build::Block;
use serde::{Deserialize, Serialize};

/// Where the files are, from the checkout's root.
pub const DIR: &str = "content/ui/skins";

/// The skin tag's up arrow offset (`x, y`, two `i16`).
pub const SKIN_UP: usize = 0x0c;
/// The skin tag's down arrow offset.
pub const SKIN_DOWN: usize = 0x10;
/// A skin tag's root size.
pub const SKIN_SIZE: usize = 0x3c;
/// The shared UI globals' skins block (count, address) and one element's
/// size (a tag reference).
pub const GLOBALS_SKINS: u32 = 0x138;
pub const SKIN_ELEMENT: usize = 8;

/// Top-left offsets of the two arrows from the list's animated left and
/// top.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Arrows {
    pub up: [i16; 2],
    pub down: [i16; 2],
}

/// One file: a skin of ours.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkinFile {
    /// The new tag's path (`ui\list_skins\...`), as the map names tags.
    pub name: String,
    /// The skin of the map it copies.
    pub from: String,
    /// The skin index the build must give it, when the file cares.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub index: Option<i16>,
    pub arrows: Arrows,
}

impl SkinFile {
    /// What is wrong with the file without a map to build it on, or
    /// nothing.
    pub fn check(&self) -> Result<(), String> {
        for (what, path) in [("name", &self.name), ("from", &self.from)] {
            if path.trim().is_empty() {
                return Err(format!("{what}: empty"));
            }
            if path.contains('/') {
                return Err(format!("{what}: {path:?}: a tag path is written with backslashes"));
            }
        }
        if self.name.eq_ignore_ascii_case(&self.from) {
            return Err("name: the skin is its own copy; name another tag".into());
        }
        if let Some(index) = self.index
            && !(0..=super::retail_edits::MAX_SKIN).contains(&index)
        {
            return Err(format!(
                "index: {index} is not 0 to {}",
                super::retail_edits::MAX_SKIN
            ));
        }
        Ok(())
    }
}

/// File `name`'s text as a skin file, checked ([`SkinFile::check`]). The
/// error names the file.
pub fn parse(name: &str, text: &str) -> Result<SkinFile, String> {
    let file: SkinFile = serde_yaml_ng::from_str(text).map_err(|e| format!("{name}.yaml: {e}"))?;
    file.check().map_err(|e| format!("{name}.yaml: {e}"))?;
    Ok(file)
}

fn put_point(bytes: &mut [u8], at: usize, p: [i16; 2]) {
    bytes[at..at + 2].copy_from_slice(&p[0].to_le_bytes());
    bytes[at + 2..at + 4].copy_from_slice(&p[1].to_le_bytes());
}

fn point(bytes: &[u8], at: usize) -> [i16; 2] {
    [
        i16::from_le_bytes([bytes[at], bytes[at + 1]]),
        i16::from_le_bytes([bytes[at + 2], bytes[at + 3]]),
    ]
}

/// A skin tag's arrows as its root block has them.
pub fn arrows_of(skin: &Block) -> Result<Arrows, String> {
    if skin.bytes.len() < SKIN_SIZE {
        return Err(format!("the skin holds {} bytes, not {SKIN_SIZE}", skin.bytes.len()));
    }
    Ok(Arrows {
        up: point(&skin.bytes, SKIN_UP),
        down: point(&skin.bytes, SKIN_DOWN),
    })
}

/// Writes `arrows` into a copy of a skin's root block.
pub fn set_arrows(skin: &mut Block, arrows: Arrows) -> Result<(), String> {
    arrows_of(skin)?;
    put_point(&mut skin.bytes, SKIN_UP, arrows.up);
    put_point(&mut skin.bytes, SKIN_DOWN, arrows.down);
    // Placed for this tag alone.
    skin.share = None;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "name: 'ui\\list_skins\\ours\\wide'\nfrom: 'ui\\list_skins\\default\\default'\narrows:\n  up: [224, 46]\n  down: [224, -272]\n";

    #[test]
    fn a_skin_file_reads_and_writes_the_arrows() {
        let f = parse("wide", GOOD).unwrap();
        assert_eq!(f.index, None);
        assert_eq!(f.arrows.down, [224, -272]);
        let mut block = Block::zeroed(SKIN_SIZE);
        set_arrows(&mut block, f.arrows).unwrap();
        assert_eq!(arrows_of(&block).unwrap(), f.arrows);
        // Nothing else of the skin moved.
        assert!(block.bytes[..SKIN_UP].iter().all(|b| *b == 0));
        assert!(block.bytes[SKIN_DOWN + 4..].iter().all(|b| *b == 0));
        assert!(set_arrows(&mut Block::zeroed(8), f.arrows).is_err());
    }

    #[test]
    fn a_skin_file_that_cannot_build_is_named() {
        let cases = [
            (GOOD.replace("ours\\wide", "ours/wide"), "backslashes"),
            (GOOD.replace("name: 'ui\\list_skins\\ours\\wide'", "name: ''"), "name: empty"),
            (
                GOOD.replace("ours\\wide", "default\\default"),
                "its own copy",
            ),
            (format!("{GOOD}index: 999\n"), "0 to 255"),
            (format!("{GOOD}extra: 1\n"), "unknown field"),
            (GOOD.replace("[224, 46]", "[224]"), "invalid length"),
        ];
        for (text, want) in cases {
            let e = parse("broken", &text).unwrap_err();
            assert!(e.starts_with("broken.yaml: "), "{e}");
            assert!(e.contains(want), "{text}: {e}");
        }
        assert_eq!(parse("ok", &format!("{GOOD}index: 23\n")).unwrap().index, Some(23));
    }
}
