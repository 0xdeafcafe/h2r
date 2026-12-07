//! The Halo 3 weapon glyphs of `h2 import halo3`: each weapon drawn from its
//! own render model and markers as the maps are opened, the grenades in code,
//! kept at [`content::store::h3_weapon_glyphs`]
//! (docs/platform/input/button-icons.md, "Halo 3 weapon glyphs"). A weapon
//! that cannot be drawn is said once, by name; the glyphs of the other
//! weapons stay.
use std::collections::BTreeSet;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use h3_convert::glyphs::{self, Set};
use h3_map::resource::MapSet;

/// The glyphs drawn so far, and what was kept from earlier imports.
pub struct WeaponGlyphs {
    file: PathBuf,
    before: Set,
    set: Set,
    said: BTreeSet<usize>,
}

impl WeaponGlyphs {
    /// The set kept from earlier imports, or none with `force`.
    pub fn start(data: &Path, force: bool) -> Self {
        let file = content::store::h3_weapon_glyphs(data);
        let before = if force { Set::new() } else { Set::read(&file).unwrap_or_default() };
        Self { file, set: before.clone(), before, said: BTreeSet::new() }
    }

    /// Whether a map that imported already is worth opening again: the
    /// glyphs were never drawn (no file, or a file of another version).
    pub fn wants_imported_maps(&self) -> bool {
        self.before.is_empty()
    }

    /// Draw the weapons of `set` that the glyphs lack.
    pub fn draw<R: Read + Seek>(&mut self, set: &mut MapSet<R>, stem: &str, prefix: &str, say: &mut dyn FnMut(String)) {
        if glyphs::is_complete(&self.set) {
            return;
        }
        for d in glyphs::add_to(&mut self.set, set, prefix) {
            if let Err(e) = d.result
                && self.said.insert(d.slot)
            {
                say(format!("{stem}: no weapon glyph: {e}"));
            }
        }
    }

    /// The grenades added, the set written if it changed.
    pub fn finish(self, say: &mut dyn FnMut(String)) -> Result<()> {
        let set = glyphs::with_grenades(self.set);
        if set == self.before {
            return Ok(());
        }
        set.write(&self.file).with_context(|| format!("writing {}", self.file.display()))?;
        say(format!("{} weapon glyphs written to {}", set.len(), self.file.display()));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_data_root_wants_the_imported_maps_and_writes_the_grenades() {
        let dir = tempfile::tempdir().unwrap();
        let g = WeaponGlyphs::start(dir.path(), false);
        assert!(g.wants_imported_maps());
        let mut said = vec![];
        g.finish(&mut |l| said.push(l)).unwrap();
        assert_eq!(said.len(), 1, "{said:?}");
        let file = content::store::h3_weapon_glyphs(dir.path());
        assert!(file.ends_with("h3/weapon-glyphs.h3wg") || file.ends_with("h3\\weapon-glyphs.h3wg"));
        let kept = Set::read(&file).unwrap();
        assert_eq!(kept.len(), 4, "the four grenades");
        // The next import has them, so no imported map is opened for them,
        // and finishing with nothing new writes nothing.
        let g = WeaponGlyphs::start(dir.path(), false);
        assert!(!g.wants_imported_maps());
        let mut said = vec![];
        g.finish(&mut |l| said.push(l)).unwrap();
        assert!(said.is_empty());
        // `force` starts over.
        assert!(WeaponGlyphs::start(dir.path(), true).wants_imported_maps());
    }
}
