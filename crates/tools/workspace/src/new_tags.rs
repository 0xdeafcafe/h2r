//! [`new_tags`]: the tags a package adds, as block trees and not a map, for
//! a copy of the map an editor writes with them in it
//! (`scenario_core::save::PreviewSnapshot`; docs/apps/studio/level-lights.md,
//! "New lights").
use std::cell::{OnceCell, RefCell};
use std::io::{Read, Seek};

use map::build::{Block, TagPayload, TagSet};
use map::{Map, TagId};
use tags::repo::TagKey;

use crate::build::{Loaded, Target, Unpin, build};
use crate::onto::scope_of;
use crate::unpin::MapUnpin;

/// Build `package`'s items on `map`, the disc's or a copy of it, and answer
/// the tags they add, which must be `want` in that order. Their references to
/// each other are the ids the map's next index slots get
/// (`map::build::new_tag_id`), so `MapEditor::add_tag` takes them in turn.
/// The map itself is not laid out, and its own tags are read only when an
/// item starts from one (`like`).
pub fn new_tags<R: Read + Seek>(
    map: &mut Map<R>,
    package: &Loaded,
    name: &str,
    want: &[TagKey],
) -> Result<Vec<Block>, String> {
    let scope = scope_of(map.header().cache_type);
    let mut set = TagSet::from_map_streamed(map).map_err(|e| format!("reading the map's tags: {e}"))?;
    let first = set.slots.len();
    let reader = OnUse { map: RefCell::new(map), made: OnceCell::new() };
    let target = Target { name, scope };
    build(&mut set, std::slice::from_ref(package), &target, Some(&reader)).map_err(|e| e.to_string())?;
    let mut added = set.slots.split_off(first).into_iter();
    let mut out = Vec::with_capacity(want.len());
    for key in want {
        let slot = added.next().ok_or_else(|| format!("{key} was not built"))?;
        let named = slot.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&key.path));
        match slot.tag.map(|t| (t.group, t.payload)) {
            Some((group, TagPayload::Built(block))) if named && group == key.group => out.push(block),
            _ => return Err(format!("{key} was not built in its turn")),
        }
    }
    match added.next() {
        Some(slot) => Err(format!("{} was built and not asked for", slot.name.unwrap_or_default())),
        None => Ok(out),
    }
}

/// The map's reader, made when an item first asks for one of its tags: it
/// reads the map's whole metadata.
struct OnUse<'a, R> {
    map: RefCell<&'a mut Map<R>>,
    made: OnceCell<Result<MapUnpin, String>>,
}

impl<R: Read + Seek> OnUse<'_, R> {
    fn get(&self) -> Result<&MapUnpin, String> {
        self.made
            .get_or_init(|| MapUnpin::new(&mut **self.map.borrow_mut()))
            .as_ref()
            .map_err(Clone::clone)
    }
}

impl<R: Read + Seek> Unpin for OnUse<'_, R> {
    fn tree(&self, id: TagId) -> Result<Block, String> {
        self.get()?.tree(id)
    }
    fn owned_tree(&self, id: TagId) -> Result<Block, String> {
        self.get()?.owned_tree(id)
    }
    fn relocate(&self, set: &mut TagSet, id: TagId) -> Result<(), String> {
        self.get()?.relocate(set, id)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use map::FourCC;

    use super::*;
    use crate::tests::{A, base, pkg};

    /// A package's two tags, one made like a tag of the map and one that
    /// names it, go into a copy of the map as the package's own build makes
    /// them, and the copy is still a map a package builds on.
    #[test]
    fn a_packages_tags_go_into_a_copy_of_the_map() {
        let jpt = FourCC(*b"jpt!");
        let keys = [TagKey::new(jpt, "invented\\one"), TagKey::new(jpt, "invented\\two")];
        let like = format!("like: 'jpt!:{A}'\nfields:\n  damage_lower_bound: 3.5\n");
        let package = pkg(
            "mine",
            &[],
            &[
                ("tag", "one.jpt!.yaml", Some(&keys[0].path), "all"),
                ("tag", "two.jpt!.yaml", Some(&keys[1].path), "all"),
            ],
            &[("one.jpt!.yaml", like.as_bytes()), ("two.jpt!.yaml", b"fields:\n  damage_lower_bound: 5.0\n")],
        );
        let bytes = base().build().unwrap().0;
        let mut map = Map::from_reader(Cursor::new(bytes)).unwrap();
        let blocks = new_tags(&mut map, &package, "tiny", &keys).unwrap();
        assert_eq!(blocks.len(), 2);
        // In another order, or with one that is not there, it says so.
        assert!(new_tags(&mut map, &package, "tiny", &keys[..1]).unwrap_err().contains("not asked for"));
        let wrong = [keys[1].clone(), keys[0].clone()];
        assert!(new_tags(&mut map, &package, "tiny", &wrong).unwrap_err().contains("in its turn"));

        let mut edit = map.edit();
        let ids: Vec<_> = keys.iter().zip(&blocks).map(|(k, b)| edit.add_tag(k.group, &k.path, b).unwrap()).collect();
        let mut out = Cursor::new(Vec::new());
        edit.write_to(&mut out).unwrap();
        let mut copy = Map::from_reader(Cursor::new(out.into_inner())).unwrap();
        copy.validate_checksum().unwrap();
        for ((key, id), want) in keys.iter().zip(&ids).zip([3.5f32, 5.0]) {
            assert_eq!(copy.tag(*id).unwrap().name.as_deref(), Some(key.path.as_str()));
            let found = copy.read_tag_bytes(*id).unwrap();
            assert!(found.as_chunks::<4>().0.contains(&want.to_le_bytes()), "{key}");
        }
        let next = pkg(
            "next",
            &[],
            &[("tag", "three.jpt!.yaml", Some("invented\\three"), "all")],
            &[("three.jpt!.yaml", format!("like: 'jpt!:{}'\n", keys[0].path).as_bytes())],
        );
        assert_eq!(new_tags(&mut copy, &next, "tiny", &[TagKey::new(jpt, "invented\\three")]).unwrap().len(), 1);
    }
}
