//! What a build asks of the game's other maps ([`Assets`]), read off the maps
//! of a disc where they lie. The browser's Studio has no tag tree to ask, and
//! has the disc (`crates/apps/h2-web/src/package_build.rs`).
//!
//! | Asked for | From |
//! |---|---|
//! | a sky's pieces, the light a level was baked under | the map they are of |
//! | a tag of another level | that map: the tag, what it names that this one lacks, and its sounds' rows of that map's gestalt |
//! | a picture's own pixels | the shared map that has them |
//!
//! A tag's own hash stands for its asset's, as in [`build_map`](crate::build_map)
//! and with [`Takes`](crate::assets::Takes).

use std::collections::BTreeSet;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

use content_hash::Sha256;
use hostfs::File;
use map::build::TagSet;
use map::{Map, ResourceFile};
use tag_repo_build::build::add_closure;
use tag_repo_build::extract::{MapSource, SharedFiles};
use tag_writers::sounds::gestalt::UGH;
use tag_writers::sounds::repo::RepoSounds;
use tags::repo::{LooseTag, TagKey, TagSource};
use tags::schema::Schema;

use crate::assets::{Assets, SharedPlace};
use crate::edits::key_text;
use crate::take::{Added, Brought, Why};
use crate::take_sounds::SND;

/// The maps the levels share, by their files' names.
const SHARED: [(&str, ResourceFile); 3] =
    [("mainmenu", ResourceFile::MainMenu), ("shared", ResourceFile::Shared), ("single_player_shared", ResourceFile::SinglePlayerShared)];

/// The maps of a disc: a folder of them, each `<name>.map`.
pub struct OfDisc(pub PathBuf);

impl OfDisc {
    fn file(&self, map: &str) -> Result<File, String> {
        File::open(self.0.join(format!("{map}.map"))).map_err(|e| format!("the disc's {map}: {e}"))
    }

    /// The tags of `map`. What is read of the shared maps stays held until the
    /// program ends, a list of their tags each: the program that builds with
    /// this is a worker that ends with its build.
    fn tags(&self, map: &str) -> Result<MapSource<'static, File>, String> {
        let opened = |map: &str| Map::from_reader(self.file(map)?).map_err(|e| format!("{map}: {e}"));
        let of = opened(map)?;
        let shared: &'static mut SharedFiles<File> = Box::leak(Box::default());
        for (name, file) in SHARED {
            // A tag that needs one the disc has not says so as it is read.
            if let Ok(map) = opened(name) {
                shared.set_unread(file, map);
            }
        }
        MapSource::new(Schema::builtin(), of, shared).map_err(|e| format!("{map}: {e}"))
    }
}

impl Assets for OfDisc {
    fn hash(&mut self, _key: &TagKey) -> Result<Option<Sha256>, String> {
        Ok(None)
    }

    fn hash_of(&mut self, _tag: &LooseTag) -> Result<Sha256, String> {
        Err("the build was given no asset hashes".into())
    }

    fn take(&mut self, set: &mut TagSet, key: &TagKey, from: &str, drive: Option<&TagKey>, _map: &str, _brought: &mut Brought) -> Result<Added, Why> {
        let refused = |why: String| Why::Refused(format!("taking {} from {from}: {why}", key_text(key)));
        if drive.is_some() {
            return Err(refused("a map of the disc has Halo 2's physics, and no other to run it on".into()));
        }
        let mut src = self.tags(from).map_err(refused)?;
        add(&mut src, set, key, from)
    }

    fn another(&mut self, map: &str) -> Result<Box<dyn TagSource>, String> {
        Ok(Box::new(self.tags(map)?))
    }

    fn donor_map(&mut self, keys: &[TagKey]) -> Result<Option<(TagKey, String)>, String> {
        let mut maps = Vec::new();
        let entries = hostfs::read_dir(&self.0).map_err(|e| format!("listing disc maps: {e}"))?;
        for entry in entries {
            let entry = entry.map_err(|e| format!("listing disc maps: {e}"))?;
            if let Some(stem) = entry.file_name().to_str().and_then(|n| n.strip_suffix(".map")) {
                maps.push(stem.to_owned());
            }
        }
        maps.sort();
        crate::assets::find_donor(keys, maps, |name, candidates| {
            let map = Map::from_reader(self.file(name)?).map_err(|e| format!("reading disc map {name}: {e}"))?;
            Ok(candidates.iter().enumerate().find_map(|(i, key)| {
                map.tags().iter().find_map(|tag| {
                    let name = tag.name.as_ref()?;
                    (tag.group == key.group && name.eq_ignore_ascii_case(&key.path))
                        .then(|| (i, TagKey::new(tag.group, name.clone())))
                })
            }))
        })
    }

    fn shared(&mut self, key: &TagKey, _map: &str, (file, offset, len): SharedPlace) -> Result<Vec<u8>, String> {
        let named = SHARED.iter().find(|(_, f)| *f == file);
        let (name, _) = named.ok_or_else(|| format!("{}: its pixels are in the level's own file", key_text(key)))?;
        let mut file = self.file(name)?;
        let mut bytes = vec![0; len as usize];
        let read = file.seek(SeekFrom::Start(offset.into())).and_then(|_| file.read_exact(&mut bytes));
        read.map_err(|e| format!("{}: reading its pixels in {name}: {e}", key_text(key)))?;
        Ok(bytes)
    }
}

/// Adds `key` to `set` as the map `from`, whose tags are `src`, has it, with
/// what it names that `set` lacks.
fn add(src: &mut dyn TagSource, set: &mut TagSet, key: &TagKey, from: &str) -> Result<Added, Why> {
    let what = |why: String| format!("taking {} from {from}: {why}", key_text(key));
    let held = |s: &map::build::Slot| Some(TagKey::new(s.tag.as_ref()?.group, s.name.as_deref()?));
    let held: BTreeSet<TagKey> = set.slots.iter().filter_map(held).collect();
    let closure = crate::reach::reach(src, std::slice::from_ref(key), &held).map_err(|why| Why::Refused(what(why)))?;
    if !closure.ok() {
        return Err(Why::Refused(what(closure.blockers.join("; "))));
    }
    // A sound is rows of the gestalt of the map it is in.
    let mut sounds = RepoSounds::default();
    if let Some(ugh) = src.keys().into_iter().find(|k| k.group == UGH) {
        sounds.from_donor(from, ugh);
    }
    let broke = |why: String| Why::Broke(what(why));
    let added = add_closure(set, src, std::slice::from_ref(key), Some(&mut sounds)).map_err(|e| broke(e.to_string()))?;
    sounds.finish(set).map_err(|e| broke(format!("the sound gestalt: {e}")))?;
    let placed = added.keys.iter().filter(|k| k.group == SND).count();
    Ok(Added { keys: added.keys, sounds: placed })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{A, base, cc, target};
    use crate::{Loaded, build_map_streamed};

    /// A folder with the invented map, and one of its tags as a file that is
    /// brought into another.
    fn disc(name: &str) -> OfDisc {
        let dir = std::env::temp_dir().join(format!("workspace-disc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut donor = base();
        crate::tests::zeroed_tag(&mut donor, b"jpt!", "invented\\dmg\\far");
        std::fs::write(dir.join("donor.map"), donor.build().unwrap().0).unwrap();
        OfDisc(dir)
    }

    #[test]
    fn a_tag_of_another_map_comes_with_the_build() {
        let mut disc = disc("take");
        let file = "far.jpt!.yaml";
        let brought: Loaded = crate::tests::pkg("mine", &[], &[("tag", file, Some("invented\\dmg\\far"), "all")], &[(file, b"take: donor\n")]);
        let map = base().build().unwrap().0;
        let built = build_map_streamed((&map).into(), &[brought], &target(), None, Some(&mut disc)).unwrap();
        assert_eq!(built.report.added, [TagKey::new(cc(b"jpt!"), "invented\\dmg\\far")]);
        let _ = std::fs::remove_dir_all(disc.0);
    }

    #[test]
    fn a_map_is_read_by_its_name_and_one_that_is_not_there_is_named() {
        let mut disc = disc("another");
        let mut tags = disc.another("donor").unwrap();
        assert!(tags.read(&TagKey::new(cc(b"jpt!"), A)).unwrap().is_some());
        assert!(disc.another("gone").err().unwrap().contains("gone"));
        let _ = std::fs::remove_dir_all(disc.0);
    }

    #[test]
    fn pixels_are_read_where_the_shared_map_has_them() {
        let mut disc = disc("pixels");
        std::fs::write(disc.0.join("shared.map"), [1, 2, 3, 4, 5]).unwrap();
        let key = TagKey::new(cc(b"bitm"), "invented\\picture");
        assert_eq!(disc.shared(&key, "donor", (ResourceFile::Shared, 1, 3)), Ok(vec![2, 3, 4]));
        assert!(disc.shared(&key, "donor", (ResourceFile::Shared, 4, 3)).is_err());
        let _ = std::fs::remove_dir_all(disc.0);
    }
}
