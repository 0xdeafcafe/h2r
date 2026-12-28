//! The Index of maps whose tags came as lists, one map at a time: how the
//! browser makes it (docs/apps/studio-web/web-editor.md, "Every map's tags at
//! once"). A list has a tag's name and the tags it names, so two maps' copies
//! of a tag are one variant here when they name the same tags, and what raw
//! data a tag holds is not known.

use std::collections::{BTreeSet, HashMap};

use tags::repo::TagKey;

use super::{Builder, Index, MapEntry};

/// The lists there are so far.
#[derive(Default)]
pub struct Gathered {
    made: Builder,
    /// The variants of each tag (key id).
    variants: HashMap<u32, Vec<Option<u32>>>,
}

impl Gathered {
    /// Take in the tags of `map`, each with what it names by its place among
    /// them. `scenario` is the place of the map's own.
    pub fn add(&mut self, map: &str, scenario: Option<u32>, tags: Vec<(TagKey, Vec<u32>)>) {
        self.add_slots(map, scenario, tags.into_iter().map(|(key, uses)| (key, uses, Vec::new())).collect());
    }

    pub(crate) fn add_slots(&mut self, map: &str, scenario: Option<u32>, tags: Vec<(TagKey, Vec<u32>, super::objects::Slots)>) {
        let b = &mut self.made;
        let ids: Vec<u32> = tags.iter().map(|(key, ..)| b.key(key)).collect();
        let mut entry = MapEntry { set: "disc".to_owned(), scenario: None, tags: Vec::with_capacity(tags.len()) };
        entry.scenario = scenario.and_then(|at| tags.get(at as usize)).map(|(key, ..)| key.clone());
        for (&id, (_, uses, slots)) in ids.iter().zip(&tags) {
            let uses: Vec<u32> = uses.iter().filter_map(|&at| ids.get(at as usize).copied()).collect();
            let known = self.variants.entry(id).or_default();
            let same = known.iter().copied().find(|&v| {
                b.uses.get(&(id, v)).is_some_and(|(had, _)| *had == uses)
                    && b.slots.get(&(id, v)).map_or(&[][..], Vec::as_slice) == slots.as_slice()
            });
            let variant = same.unwrap_or_else(|| {
                // The first is the main one, and another goes by its map.
                let new = (!known.is_empty()).then(|| b.variants.str_id(map));
                known.push(new);
                b.uses.insert((id, new), (uses, Vec::new()));
                if !slots.is_empty() { b.slots.insert((id, new), slots.clone()); }
                new
            });
            entry.tags.push((id, variant));
        }
        b.maps.insert(map.to_owned(), entry);
    }

    /// Say of `map` why its tags are not in it.
    pub fn failed(&mut self, why: String) {
        self.made.problems.push(why);
    }

    /// How many maps are in.
    pub fn maps(&self) -> usize {
        self.made.maps.len()
    }

    pub fn finish(self) -> Index {
        self.made.finish()
    }
}

impl Index {
    /// Every tag of every map, by its class and its path.
    pub fn tags(&self) -> &[TagKey] {
        &self.names.keys
    }

    /// The tags that come with `key` out of the map `from` to one that `has`
    /// tells the tags of: what it names there, and what those name, as far
    /// as they are lacking.
    pub fn comes_with(&self, key: &TagKey, from: &str, has: &dyn Fn(&TagKey) -> bool) -> Vec<&TagKey> {
        let keys = &self.names.keys;
        let (Some(entry), Some(first)) = (self.maps.get(from), self.key_id(key)) else { return Vec::new() };
        let mut seen = BTreeSet::from([first]);
        let mut open = vec![first];
        while let Some(k) = open.pop() {
            let Ok(at) = entry.tags.binary_search_by_key(&k, |t| t.0) else { continue };
            for &used in self.files.get(&entry.tags[at]).into_iter().flat_map(|e| e.uses.iter()) {
                if !has(&keys[used as usize]) && seen.insert(used) {
                    open.push(used);
                }
            }
        }
        seen.remove(&first);
        seen.into_iter().map(|k| &keys[k as usize]).collect()
    }
}

#[cfg(test)]
mod tests {
    use map::FourCC;

    use crate::app::graph::{Address, Gathered};

    use super::*;

    fn key(group: &[u8; 4], path: &str) -> TagKey {
        TagKey::new(FourCC(*group), path)
    }

    /// Two levels that share a rifle, whose picture is another in the second.
    fn two() -> Index {
        let (rifle, first, second) = (key(b"weap", "a\\rifle"), key(b"bitm", "a\\one"), key(b"bitm", "a\\two"));
        let level = |name: &str| key(b"scnr", name);
        let mut all = Gathered::default();
        all.add("lockout", Some(0), vec![(level("lockout"), vec![1]), (rifle.clone(), vec![2]), (first.clone(), Vec::new())]);
        all.add("zanzibar", Some(2), vec![(rifle, vec![1]), (second, Vec::new()), (level("zanzibar"), vec![0]), (first, Vec::new())]);
        assert_eq!(all.maps(), 2);
        all.finish()
    }

    #[test]
    fn a_tag_of_two_maps_is_one_with_both_of_them() {
        let index = two();
        let reach = |group: &[u8; 4], path: &str| index.reach(&Address::tag(&key(group, path))).unwrap();
        assert_eq!(reach(b"weap", "a\\rifle"), ["lockout", "zanzibar"]);
        assert_eq!(reach(b"bitm", "a\\two"), ["zanzibar"]);
        assert_eq!(index.tags().len(), 5);
        assert_eq!(index.maps["zanzibar"].scenario, Some(key(b"scnr", "zanzibar")));
    }

    #[test]
    fn what_comes_with_a_tag_is_what_its_level_names_and_the_other_lacks() {
        let index = two();
        let (rifle, one, two) = (key(b"weap", "a\\rifle"), key(b"bitm", "a\\one"), key(b"bitm", "a\\two"));
        let with = |from: &str, has: &dyn Fn(&TagKey) -> bool| index.comes_with(&rifle, from, has).into_iter().cloned().collect::<Vec<_>>();
        assert_eq!(with("lockout", &|_| false), [one.clone()]);
        assert_eq!(with("zanzibar", &|_| false), [two]);
        assert!(with("lockout", &|k| *k == one).is_empty());
        // The scenario names the rifle, whose picture comes too.
        assert_eq!(index.comes_with(&key(b"scnr", "lockout"), "lockout", &|_| false).len(), 2);
        assert!(with("ascension", &|_| false).is_empty());
    }

    #[test]
    fn copies_that_name_other_tags_are_variants_and_the_rest_are_not() {
        let index = two();
        assert_eq!(index.variants(&key(b"weap", "a\\rifle")).len(), 2);
        assert_eq!(index.variants(&key(b"bitm", "a\\one")).len(), 1);
        assert_eq!(index.users_of(&key(b"bitm", "a\\one")), [key(b"weap", "a\\rifle")].into());
    }
}
